//! `openrage-cli cutscene`: the GTA V cutscenes of an install, and what one `.cut` casts, how it is sectioned and where it cuts.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use or_anim::cutscene::{clip_key, Cutscene};
use serde_json::json;

pub fn run(args: &[String]) -> ExitCode {
    let rest = args.get(1..).unwrap_or_default();
    let result = match args.first().map(String::as_str) {
        Some("list") => list(rest),
        Some("info") => info(rest),
        Some("-h" | "--help" | "help") => {
            print_usage();
            return ExitCode::SUCCESS;
        }
        Some(other) => Err(format!("unknown cutscene command: {other}")),
        None => {
            print_usage();
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(code) => code,
        Err(message) => crate::usage_error(&message),
    }
}

fn print_usage() {
    eprintln!(
        "Usage:\n  \
         openrage-cli cutscene list --game <install> [--keys <keys.bin>] [--json]\n  \
         openrage-cli cutscene info <file.cut> [--json]\n\n\
         list names every .cut a GTA V install mounts, with the archive it is in.\n\
         info reads one .cut: its duration, where it stands in the world, the time each section of\n\
         its clips starts, its camera cuts and its cast. Where the section clip dictionaries\n\
         <name>-<n>.ycd stand beside it, it says which cast member's clip each holds.\n"
    );
}

struct Options {
    input: Option<PathBuf>,
    game: Option<PathBuf>,
    keys: Option<PathBuf>,
    json: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        input: None,
        game: None,
        keys: None,
        json: false,
    };
    let mut at = 0;
    while at < args.len() {
        let value = |at: usize| {
            args.get(at + 1)
                .map(PathBuf::from)
                .ok_or_else(|| format!("{} needs a value", args[at]))
        };
        match args[at].as_str() {
            "--json" => options.json = true,
            "--game" => {
                options.game = Some(value(at)?);
                at += 1;
            }
            "--keys" => {
                options.keys = Some(value(at)?);
                at += 1;
            }
            flag if flag.starts_with("--") => return Err(format!("unknown option: {flag}")),
            path => options.input = Some(PathBuf::from(path)),
        }
        at += 1;
    }
    Ok(options)
}

fn list(args: &[String]) -> Result<ExitCode, String> {
    let options = parse(args)?;
    let root = options
        .game
        .ok_or_else(|| "list needs --game <install>".to_string())?;
    let game = crate::keys::mount_all(&root, options.keys.as_deref())?;
    let mut found: Vec<(String, String)> = Vec::new();
    game.for_each_file(|_logical, container, leaf| {
        if leaf.to_ascii_lowercase().ends_with(".cut") {
            found.push((leaf.to_string(), container.to_string()));
        }
    });
    found.sort();
    found.dedup();
    if options.json {
        let rows: Vec<_> = (found.iter())
            .map(|(name, container)| json!({ "name": name, "archive": container }))
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?
        );
    } else {
        for (name, container) in &found {
            println!("{name}  <= {container}");
        }
        println!("{} cutscene(s)", found.len());
    }
    Ok(ExitCode::SUCCESS)
}

/// Each section's clip dictionary standing beside `path` as `<name>-<n>.ycd`, none where it does not.
fn sections_beside(path: &Path, count: usize) -> Vec<Option<or_io::gta5::CrClipDictionary>> {
    let stem = path
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let dir = path.parent().unwrap_or(Path::new("."));
    (0..count)
        .map(
            |at| match or_io::open(dir.join(format!("{stem}-{at}.ycd"))) {
                Ok(or_io::Asset::Clips(dictionary)) => Some(dictionary),
                _ => None,
            },
        )
        .collect()
}

fn info(args: &[String]) -> Result<ExitCode, String> {
    let options = parse(args)?;
    let path = options
        .input
        .ok_or_else(|| "info needs a .cut file".to_string())?;
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let document = or_io::meta::MetaDocument::parse(crate::meta::schema(), bytes)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let cut =
        Cutscene::from_meta(&document.instance).map_err(|e| format!("{}: {e}", path.display()))?;
    let sections = cut.sections();
    let clips = sections_beside(&path, sections.len());
    let staged = clips.iter().filter(|c| c.is_some()).count();
    // Per section, whether its dictionary holds the clip of the object whose base is `base`; none where it is not beside the file.
    let held = |base: Option<u32>| -> Vec<Option<bool>> {
        (clips.iter().enumerate())
            .map(|(at, dictionary)| {
                let dictionary = dictionary.as_ref()?;
                Some(base.is_some_and(|base| {
                    or_anim::clip::clip(dictionary, clip_key(base, at)).is_some()
                }))
            })
            .collect()
    };
    let cuts = cut.camera_cuts();
    let objects: Vec<_> = (cut.objects.iter())
        .filter(|o| o.kind.is_model() || o.kind == or_anim::cutscene::ObjectKind::Camera)
        .collect();

    if options.json {
        let objects: Vec<_> = (objects.iter())
            .map(|o| {
                json!({
                    "id": o.id,
                    "kind": o.kind.label(),
                    "name": o.display_name(),
                    "model": o.model.map(|h| format!("{h:08X}")),
                    "anim_base": o.anim_base.map(|h| format!("{h:08X}")),
                    "clip_in_section": held(o.anim_base),
                })
            })
            .collect();
        let out = json!({
            "duration": cut.duration,
            "offset": [cut.offset.x, cut.offset.y, cut.offset.z],
            "rotation": cut.rotation,
            "sections": sections,
            "sections_beside": staged,
            "camera_cuts": cuts.iter().map(|c| json!({ "time": c.time, "name": c.name })).collect::<Vec<_>>(),
            "objects": objects,
            "events": cut.events.len(),
            "concatenated_scenes": cut.concat.len(),
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
        return Ok(ExitCode::SUCCESS);
    }

    println!("{}", path.display());
    println!("  duration     {:.3} s", cut.duration);
    println!(
        "  offset       {:.3}, {:.3}, {:.3}  heading {:.1}",
        cut.offset.x, cut.offset.y, cut.offset.z, cut.rotation
    );
    let starts: Vec<String> = sections.iter().map(|s| format!("{s:.3}")).collect();
    println!(
        "  sections     {} starting at {} ({} beside the file)",
        sections.len(),
        starts.join(", "),
        staged
    );
    println!("  events       {}", cut.events.len());
    if cut.concat.len() > 1 {
        println!("  scenes       {} concatenated", cut.concat.len());
    }
    println!("  camera cuts  {}", cuts.len());
    for c in &cuts {
        println!("    {:>8.3}  {}", c.time, c.name);
    }
    println!("  cast");
    for o in &objects {
        let clips: String = held(o.anim_base)
            .iter()
            .map(|h| match h {
                Some(true) => '+',
                Some(false) => '-',
                None => '?',
            })
            .collect();
        let model = o
            .model
            .map_or_else(String::new, |h| format!("model {h:08X}"));
        println!(
            "    {:>4}  {:<9} {:<32} {}  clips [{}]",
            o.id,
            o.kind.label(),
            o.display_name(),
            model,
            clips
        );
    }
    println!(
        "  (clips: + in that section's dictionary, - not in it, ? no dictionary beside the file)"
    );
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_take_their_values_and_refuse_an_unknown_flag() {
        let words = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        let options = parse(&words("a.cut --json --game G")).expect("reads");
        assert_eq!(options.input, Some(PathBuf::from("a.cut")));
        assert_eq!(options.game, Some(PathBuf::from("G")));
        assert!(options.json);
        assert!(parse(&words("--game")).is_err());
        assert!(parse(&words("--nope")).is_err());
    }
}
