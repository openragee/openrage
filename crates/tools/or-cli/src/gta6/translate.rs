//! `rpf scan-shaders`: how every program of a GTA VI effect container translates through the
//! front end its payload takes, counted by outcome and by refusal.

use std::collections::BTreeMap;
use std::fs;

use or_gta6_shaders::program::{translate_gta6_program, Gta6Program};
use or_io::container::rpf::{read_rpf9_body, Rpf9BodyKind};
use or_io::gta5::shaders::sgd5::Sgd5File;

/// How the programs of a container came out: translated, refused by name, or not read.
#[derive(Debug, Default, PartialEq, Eq)]
struct Census {
    translated: usize,
    refused: BTreeMap<String, usize>,
    unread: usize,
}

fn census(file: &Sgd5File, bytes: &[u8]) -> Census {
    let mut census = Census::default();
    for program in &file.programs {
        let read = bytes
            .get(program.stream.clone())
            .map(|s| translate_gta6_program(program, s, None));
        match read {
            Some(Ok(Gta6Program {
                translated: Ok(_), ..
            })) => census.translated += 1,
            Some(Ok(Gta6Program {
                translated: Err(refusal),
                ..
            })) => *census.refused.entry(refusal.name()).or_default() += 1,
            Some(Err(_)) | None => census.unread += 1,
        }
    }
    census
}

/// `rpf scan-shaders`: every program of the `SGD5` container at an offset through the DXIL front
/// end, printed as counts by outcome and by refusal and never as program text or bytes.
pub(crate) fn cmd_scan_shaders(args: &[String]) -> Result<(), String> {
    let (limit, args) = crate::rpf::split_limit(args)?;
    let [path, offset] = args.as_slice() else {
        return Err("usage: rpf scan-shaders <archive.rpf> <offset> [--limit <bytes>]".to_string());
    };
    let offset = crate::rpf::parse_offset(offset)?;
    let file = fs::File::open(path).map_err(|e| format!("open({path}): {e}"))?;
    let (find, bytes) = read_rpf9_body(&file, offset, limit).map_err(|e| e.to_string())?;
    if !matches!(find.kind, Rpf9BodyKind::Sgd5 { .. }) {
        return Err(format!(
            "the body at {offset:#X} is not an SGD5 effect container"
        ));
    }
    let platform = or_io::container::rpf::rpf9_platform_of(std::path::Path::new(path))
        .unwrap_or(or_io::Platform::XboxSeries);
    let container = Sgd5File::open(&bytes, platform)
        .map_err(|e| format!("the SGD5 container at {offset:#X} does not read: {e}"))?;
    let census = census(&container, &bytes);
    let refused: usize = census.refused.values().sum();
    println!(
        "  programs      {}: {} translated, {refused} refused, {} not read",
        container.programs.len(),
        census.translated,
        census.unread
    );
    for (reason, count) in &census.refused {
        println!("    refused {reason}: {count}");
    }
    Ok(())
}
