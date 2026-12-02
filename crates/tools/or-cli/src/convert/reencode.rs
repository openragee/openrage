use std::fs;
use std::path::Path;

use or_io::codec::anim::AnimationSource as _;
use or_io::container::resource::ResourceType;
use or_io::gta5::{CrAnimation, CrClipAny, CrClipDictionary, File};

use super::Subject;

pub(super) fn cmd_reencode(args: &[String]) -> Result<(), String> {
    let input = Path::new(&args[0]);
    let mut output: Option<&Path> = None;
    let mut policy = or_io::codec::anim::EncodePolicy::Lossless;

    let mut index = 1;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--policy" {
            let value = args
                .get(index + 1)
                .ok_or_else(|| "--policy needs a value: raw or quantize[:bits]".to_string())?;
            policy = match value.split_once(':') {
                Some(("quantize", bits)) => or_io::codec::anim::EncodePolicy::Quantize {
                    bits: bits
                        .parse()
                        .map_err(|_| format!("'{bits}' is not a bit count"))?,
                },
                _ => match value.as_str() {
                    "raw" | "lossless" => or_io::codec::anim::EncodePolicy::Lossless,
                    "quantize" => or_io::codec::anim::EncodePolicy::Quantize { bits: 16 },
                    other => return Err(format!("Unknown policy '{other}'")),
                },
            };
            index += 2;
        } else if arg.starts_with("--") {
            return Err(format!("Unknown option {arg}"));
        } else {
            output = Some(Path::new(arg));
            index += 1;
        }
    }

    if !matches!(
        Subject::from_extension(input),
        Some(Subject::Resource(ResourceType::Ycd))
    ) {
        return Err("reencode only applies to .ycd files".to_string());
    }

    let data = fs::read(input).map_err(|e| format!("Failed to read {}: {e}", input.display()))?;
    let dict = CrClipDictionary::from_bytes(&data).map_err(|e| format!("Parse failed: {e}"))?;

    println!("\n=== RE-ENCODE {} ===\n", input.display());
    println!(
        "Policy:      {}",
        match policy {
            or_io::codec::anim::EncodePolicy::Lossless => "raw (lossless)".to_string(),
            or_io::codec::anim::EncodePolicy::Quantize { bits } => format!("quantize {bits} bits"),
        }
    );

    let mut rebuilt = dict.clone();
    let mut animations = 0usize;
    let mut skipped = 0usize;
    let mut worst = 0.0f32;
    let mut before_bytes = 0usize;
    let mut after_bytes = 0usize;

    let block_bytes = |a: &CrAnimation| {
        a.blocks
            .iter()
            .flatten()
            .map(|b| b.data.len())
            .sum::<usize>()
    };
    for (key, clip) in or_anim::clip::clips(&dict) {
        let Some(animation) = or_anim::clip::primary(&dict, clip) else {
            continue;
        };
        before_bytes += block_bytes(animation);

        if or_anim::clip::is_compact(animation) {
            skipped += 1;
            after_bytes += block_bytes(animation);
            continue;
        }

        let mut samples: Vec<Option<Vec<[f32; 4]>>> = Vec::with_capacity(animation.dofs.len());
        for dof in 0..animation.dofs.len() {
            let mut frames = Vec::with_capacity(usize::from(animation.num_frames));
            let mut ok = true;
            for frame in 0..animation.num_frames {
                let time = animation.internal_frame_to_time(frame as f32);
                match or_io::codec::anim::decode_dof(animation, dof, time) {
                    Ok(Some(s)) => frames.push(s.components),
                    Ok(None) => frames.push([0.0; 4]),
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            samples.push(if ok { Some(frames) } else { None });
        }
        let undecodable = samples.iter().filter(|s| s.is_none()).count();

        let mut animation_copy = animation.clone();
        let sample_ref = samples.clone();
        or_io::codec::anim::reencode_animation(&mut animation_copy, policy, |dof, frame| {
            sample_ref
                .get(dof)
                .and_then(|frames| frames.as_ref())
                .and_then(|frames| frames.get(frame))
                .copied()
                .unwrap_or([0.0; 4])
        })
        .map_err(|e| format!("Re-encode failed: {e}"))?;

        after_bytes += block_bytes(&animation_copy);

        for (dof, before) in samples.iter().enumerate() {
            let Some(before) = before else { continue };
            let components =
                or_io::codec::anim::format_type::component_count(animation.dofs[dof].r#type).min(4);
            for (frame, expected) in before.iter().enumerate() {
                let time = animation_copy.internal_frame_to_time(frame as f32);
                let Ok(Some(got)) = or_io::codec::anim::decode_dof(&animation_copy, dof, time)
                else {
                    return Err(format!(
                        "clip {key:#010X} DOF {dof} was re-encoded into a block that does not decode"
                    ));
                };
                for (a, b) in expected.iter().zip(got.components.iter()).take(components) {
                    worst = worst.max((a - b).abs());
                }
            }
        }

        // ⚠ Only a clip that plays one animation takes the re-encoded blocks.
        if let CrClipAny::CrClipAnimation(c) = clip {
            if let Some(slot) = c
                .animation
                .key
                .and_then(|k| or_anim::clip::animation_mut(&mut rebuilt, k))
            {
                *slot = animation_copy;
            }
        }
        animations += 1;
        if undecodable > 0 {
            println!("  {key:#010X}: {undecodable} DOF(s) could not be decoded and were zeroed");
        }
    }

    println!("Animations:  {animations} re-encoded, {skipped} compact (skipped)");
    println!(
        "Block bytes: {before_bytes} -> {after_bytes} ({:+.1}%)",
        if before_bytes > 0 {
            (after_bytes as f64 - before_bytes as f64) / before_bytes as f64 * 100.0
        } else {
            0.0
        }
    );
    println!("Worst drift: {worst}");

    if let Some(output) = output {
        let bytes = rebuilt
            .to_bytes()
            .map_err(|e| format!("Save failed: {e}"))?;
        fs::write(output, &bytes)
            .map_err(|e| format!("Failed to write {}: {e}", output.display()))?;
        let reloaded =
            CrClipDictionary::from_bytes(&bytes).map_err(|e| format!("Reload failed: {e}"))?;
        println!(
            "Wrote {} ({} bytes, {} clips reloaded)",
            output.display(),
            bytes.len(),
            or_anim::clip::clips(&reloaded).count()
        );
    } else {
        println!("(no output path given; nothing written)");
    }
    println!();
    Ok(())
}
