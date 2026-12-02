use std::fs;
use std::path::Path;
use std::process::ExitCode;

use or_interchange::doctor::place::Frame;
use tracing::error;

/// Parse twelve comma-separated floats (`ox,oy,oz,r00..r22`): origin, then the rotation by rows.
pub(super) fn parse_frame(text: &str) -> Option<Frame> {
    let n: Vec<f32> = text
        .split(',')
        .filter_map(|v| v.trim().parse().ok())
        .collect();
    (n.len() == 12).then(|| Frame {
        origin: [n[0], n[1], n[2]],
        axes: [[n[3], n[4], n[5]], [n[6], n[7], n[8]], [n[9], n[10], n[11]]],
    })
}

// as-prop <component.ydd> <out.ydd> <opaque stock prop.ydd> <alpha stock prop.ydd> <12 numbers: origin, then the rotation by rows>
pub(super) fn run_as_prop(program: &str, args: &[String]) -> ExitCode {
    if args.len() != 6 {
        eprintln!(
            "Usage: {} as-prop <component.ydd> <out.ydd> <opaque stock prop.ydd> <alpha stock prop.ydd> <ox,oy,oz,r00..r22>",
            program
        );
        return ExitCode::from(2);
    }
    let Some(frame) = parse_frame(&args[5]) else {
        eprintln!("Error: the frame takes 12 numbers: origin, then the rotation by rows");
        return ExitCode::from(2);
    };
    let read = |p: &String| fs::read(p).map_err(|e| format!("{p}: {e}"));
    let made = (|| {
        let (data, opaque, alpha) = (read(&args[1])?, read(&args[3])?, read(&args[4])?);
        let (said, bytes) = crate::fixups::convert_to_prop_bytes(&data, &opaque, &alpha, frame)?;
        fs::write(&args[2], &bytes).map_err(|e| format!("{}: {e}", args[2]))?;
        println!(
            "{said}\nWrote {} ({} bytes, was {})",
            args[2],
            bytes.len(),
            data.len()
        );
        Ok::<(), String>(())
    })();
    match made {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("Error: {why}");
            ExitCode::FAILURE
        }
    }
}

pub(super) fn run_repair(program: &str, args: &[String]) -> ExitCode {
    let drop_copies = args[1..].iter().any(|a| a == "--drop-copies");
    let fix_counts = args[1..].iter().any(|a| a == "--fix-counts");
    let fix_palettes = args[1..].iter().any(|a| a == "--fix-palettes");
    // --place ox,oy,oz,r00,r01,r02,r10,r11,r12,r20,r21,r22: the frame (origin, then the rotation by rows) the mesh is carried into
    let place_at = args[1..].iter().position(|a| a == "--place");
    let place = place_at
        .and_then(|i| args.get(i + 2).map(String::as_str))
        .map(parse_frame);
    if matches!(place, Some(None)) {
        eprintln!("Error: --place takes 12 numbers: origin, then the rotation by rows");
        return ExitCode::from(2);
    }
    let place = place.flatten();
    let rest: Vec<&String> = args[1..]
        .iter()
        .enumerate()
        .filter(|(i, a)| {
            *a != "--drop-copies"
                && *a != "--fix-counts"
                && *a != "--fix-palettes"
                && *a != "--place"
                && !place_at.is_some_and(|p| *i == p + 1)
        })
        .map(|(_, a)| a)
        .collect();
    if rest.len() < 2 {
        eprintln!("Error: Missing arguments");
        eprintln!(
            "Usage: {} repair <input> <output> [--drop-copies] [--fix-counts] [--fix-palettes]",
            program
        );
        return ExitCode::from(2);
    }
    match cmd_repair(
        Path::new(rest[0]),
        Path::new(rest[1]),
        drop_copies,
        fix_counts,
        fix_palettes,
        place,
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            error!("{}", e);
            eprintln!("Error: {}", e);
            ExitCode::from(1)
        }
    }
}

fn cmd_repair(
    input: &Path,
    output: &Path,
    drop_copies: bool,
    fix_counts: bool,
    fix_palettes: bool,
    place: Option<Frame>,
) -> Result<(), String> {
    let data = fs::read(input).map_err(|e| format!("Failed to read file: {}", e))?;

    // ⚠ The scan reads the file as the game would, and refuses a model whose counts contradict their runs: with --fix-counts that is what is being mended.
    let before = match crate::fixups::scan_bytes(input, &data) {
        Ok(report) => report,
        Err(why) if fix_counts => {
            println!("  not scanned before the repair: {why}");
            crate::fixups::FixupReport::default()
        }
        Err(why) => return Err(why),
    };
    println!("Repairing: {}", input.display());
    if before.aliased_blocks.is_empty() {
        println!("  no aliased geometry buffers");
    } else {
        println!("  {} aliased block(s) found", before.aliased_blocks.len());
        for block in &before.aliased_blocks {
            println!("    {block}");
        }
    }
    for page in &before.oversized_pages {
        println!("  {page}");
    }
    if !before.oversized_pages.is_empty() && !drop_copies {
        println!("  a level that copies the high one is the usual cause: --drop-copies removes it");
    }

    let (outcome, bytes) =
        crate::fixups::repair_bytes(input, &data, drop_copies, fix_counts, fix_palettes, place)?;
    fs::write(output, &bytes).map_err(|e| format!("Failed to write output: {}", e))?;

    println!("  {}", outcome.describe());
    if let Ok(after) = crate::fixups::scan_bytes(output, &bytes) {
        for page in &after.oversized_pages {
            println!(
                "  still {page}: no level copies the high one, so the model itself is too large"
            );
        }
        if !before.oversized_pages.is_empty() && after.oversized_pages.is_empty() {
            println!("  the page now fits the game's limit");
        }
    }
    println!(
        "Wrote {} ({} bytes, was {})",
        output.display(),
        bytes.len(),
        data.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parse_frame;

    #[test]
    fn parse_frame_reads_origin_and_row_axes() {
        let frame = parse_frame("1, 2, 3, 1,0,0, 0,1,0, 0,0,1").expect("twelve floats");
        assert_eq!(frame.origin, [1.0, 2.0, 3.0]);
        assert_eq!(
            frame.axes,
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        );
        assert!(parse_frame("1,2,3").is_none());
    }
}
