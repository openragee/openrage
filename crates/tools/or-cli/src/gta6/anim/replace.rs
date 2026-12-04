//! `gta6 anim replace`: one animation of a GTA VI clip dictionary replaced from a glTF animation or
//! from an animation of another dictionary, its tracks matched by bone id and track, sampled at the
//! animation's own frames, and written to a new loose resource.

use std::collections::HashMap;
use std::path::Path;
use std::process::ExitCode;

use or_gta6_interchange::anim::{find_animation, open_loose, replace_gta6_animation, AnimReplace};
use or_io::container::rpf::write_rpf9_resource;
use or_io::gta6::anim::{track_label, AnimAt, AnimResource, Replaced, REPLACE_TOLERANCE};

const USAGE: &str = "usage: gta6 anim replace <dictionary> --animation NAME --from <file.gltf|file.glb|dictionary> --out <file> \
                     [--from-animation NAME] [--frames N] [--add-tracks] [--tolerance X] [--skeleton <file> <offset>]";

/// Said of a loose resource whose virtual section kept its length.
const KEPT_LENGTH: &str = "The virtual section kept its length, so it may go back as a patched \
copy: rpf9 fits says whether each chunk still fits, and rpf9 patch writes it. A patched copy keeps \
every table byte-identical to the source's, so its table signature still matches, and no check \
read in the game's code rejects a body changed chunk by chunk; no run of the game was made with \
one, so whether the game loads it is not known.";

/// What a replacement did, a line each.
fn said(
    resource: &AnimResource,
    at: AnimAt,
    done: &Replaced,
    (tolerance, resized): (f32, bool),
) -> Vec<String> {
    let animation = &resource.sets[at.set].animations[at.animation];
    let name = |d: &usize| {
        let dof = &animation.dofs[*d];
        format!("{d} hash_{:08X} {}", dof.id, track_label(dof.track))
    };
    let list = |dofs: &[usize]| dofs.iter().map(name).collect::<Vec<_>>().join(", ");
    let mut lines = vec![format!(
        "{} DOF(s) replaced, {} of them added: {}",
        done.replaced.len(),
        done.added.len(),
        list(&done.replaced)
    )];
    if !done.kept.is_empty() {
        let how = match resized {
            false => "kept as read",
            true => "sampled again at the new frames",
        };
        lines.push(format!(
            "{} DOF(s) no track named, {how}: {}",
            done.kept.len(),
            list(&done.kept)
        ));
    }
    lines.push(format!(
        "{} frames over {} s; {} clip window(s) followed the duration",
        done.frames, done.duration, done.windows
    ));
    lines.push(format!(
        "channels written: {} constant, {} quantised, {} raw, each value within {tolerance} of the one given",
        done.constant, done.quantised, done.raw
    ));
    lines
}

/// The bones of the skeleton at `offset` of `path`, by name.
fn bones_of(path: &str, offset: &str) -> Result<HashMap<String, u32>, String> {
    let skeleton = super::skeleton_at(path, offset, u64::MAX)?;
    Ok((skeleton.bones.into_iter())
        .map(|b| (b.name, b.hash))
        .collect())
}

fn replace(args: &[String]) -> Result<(), String> {
    let (out, args) = crate::rpf::split_value(args, "--out")?;
    let (name, args) = crate::rpf::split_value(&args, "--animation")?;
    let (from, args) = crate::rpf::split_value(&args, "--from")?;
    let (source, args) = crate::rpf::split_value(&args, "--from-animation")?;
    let (frames, args) = crate::rpf::split_value(&args, "--frames")?;
    let (tolerance, args) = crate::rpf::split_value(&args, "--tolerance")?;
    let mut how = AnimReplace {
        source,
        add_tracks: args.iter().any(|a| a == "--add-tracks"),
        ..AnimReplace::default()
    };
    how.frames = (frames.map(|w| w.parse::<u16>()).transpose())
        .map_err(|_| "--frames takes a count of frames from 1 to 65,535")?;
    how.tolerance = (tolerance.map(|w| w.parse::<f32>()).transpose())
        .map_err(|_| "--tolerance takes a number")?;
    let mut rest = Vec::new();
    let mut it = args.iter().filter(|a| *a != "--add-tracks");
    while let Some(arg) = it.next() {
        if arg == "--skeleton" {
            let (Some(path), Some(offset)) = (it.next(), it.next()) else {
                return Err("--skeleton takes a file and the offset of its body".into());
            };
            how.bones = bones_of(path, offset)?;
        } else {
            rest.push(arg.clone());
        }
    }
    let ([input], Some(name), Some(from), Some(out)) = (rest.as_slice(), name, from, out) else {
        return Err(USAGE.into());
    };
    if crate::navmesh_edit::same_file(input, &out) {
        return Err(format!(
            "{out} is the dictionary being read, which is never written; give --out a new file"
        ));
    }
    let bytes = std::fs::read(input).map_err(|e| format!("read({input}): {e}"))?;
    let resource = open_loose(&bytes)?;
    let at = find_animation(&resource, &name)?;
    let (edited, done, notes) = replace_gta6_animation(&resource, at, Path::new(&from), &how)?;
    let animation = &resource.sets[at.set].animations[at.animation];
    let tolerance = how.tolerance.unwrap_or(REPLACE_TOLERANCE);
    let resized = done.frames != animation.frames;
    let mut lines = said(&edited, at, &done, (tolerance, resized));
    lines.extend(notes);
    let sections = edited
        .sections
        .as_deref()
        .ok_or("the replacement holds no sections")?;
    let written = write_rpf9_resource(sections).map_err(|e| e.to_string())?;
    // The file is written only once it reads back as an animation resource.
    open_loose(&written).map_err(|e| format!("the written resource does not read back: {e}"))?;
    std::fs::write(&out, &written).map_err(|e| format!("write({out}): {e}"))?;
    println!(
        "{input}: animation {name} replaced from {from}; wrote {out} ({} bytes)",
        written.len()
    );
    for line in lines {
        println!("  {line}");
    }
    let was = resource
        .sections
        .as_deref()
        .map_or(0, |s| s.virtual_section.len());
    if was == sections.virtual_section.len() {
        println!("{KEPT_LENGTH}");
    } else {
        println!(
            "The virtual section grew from {was} to {} bytes, so only a rebuilt archive holds it, which the game refuses at mount because only its maker can sign the table.",
            sections.virtual_section.len()
        );
    }
    Ok(())
}

fn print_usage() {
    eprintln!("{USAGE}");
    eprintln!();
    eprintln!(
        "Replace one animation of a GTA VI clip dictionary, a loose resource as rpf9 extract"
    );
    eprintln!("writes it, from a glTF animation or from an animation of another dictionary.");
    eprintln!("A curve's node is a bone: its id is the skeleton's for that name with --skeleton,");
    eprintln!("hash_XXXXXXXX as written, else the hash of the name; its translation, rotation and");
    eprintln!("scale drive boneTranslation, boneRotation and boneScale. A dictionary's tracks are");
    eprintln!(
        "matched by id and track. Each is sampled at the animation's own frames and rate, or"
    );
    eprintln!("at --frames N of them, and written per block in the cheapest channel that holds it");
    eprintln!("within --tolerance (1e-4 unless given): a constant, quantised steps or raw floats.");
    eprintln!(
        "A DOF no track names is kept as read; a track the animation lacks is refused, unless"
    );
    eprintln!(
        "--add-tracks, which grows the animation. The duration, every clip window that plays"
    );
    eprintln!("the animation and the signatures follow. Nothing is written past the tolerance.");
}

/// `gta6 anim <verb>`.
pub(crate) fn run(args: &[String]) -> ExitCode {
    match args.split_first() {
        Some((verb, rest))
            if verb == "replace" && !rest.iter().any(|a| a == "-h" || a == "--help") =>
        {
            match replace(rest) {
                Ok(()) => ExitCode::SUCCESS,
                Err(message) => {
                    eprintln!("Error: {message}");
                    ExitCode::from(1)
                }
            }
        }
        Some((verb, _)) if verb == "replace" => {
            print_usage();
            ExitCode::SUCCESS
        }
        _ => {
            print_usage();
            ExitCode::from(2)
        }
    }
}
