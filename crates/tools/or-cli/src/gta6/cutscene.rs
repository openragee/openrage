//! `gta6 cutscene`: the cutscenes of a GTA VI install, listed by name, and one's cast, shots and
//! clips as its scene file lays them out. Nothing is written.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use or_io::container::rpf::{GtaViKeys, NameResolver};
use or_io::gta6::cutscene::{self, Cutscene, SceneFile};
use or_io::gta6::hash::name_hash32;
use or_title::gta6_cutscenes::{self as catalogue, Row};

const USAGE: &str = "\
usage:
  openrage-cli gta6 cutscene list <install> [--filter <text>] [--json] [--keys <snapshot>] [--exe <game.exe>] [--names <dir>]
  openrage-cli gta6 cutscene info <install> <name> [--playlist <n>] [--json] [--keys <snapshot>] [--exe <game.exe>] [--names <dir>]
      (list: every scene body of the story packs' cinematic scene folders, by name; info: one's
       play lists, its cast with the model each names, its camera shots with the camera, the
       time-cycle modifiers and the lights each switches, and each cast member's clips, laid out
       on the play list it starts on or --playlist)";

#[derive(Default)]
struct Options {
    keys: Option<PathBuf>,
    exe: Option<PathBuf>,
    names: Option<PathBuf>,
    filter: Option<String>,
    playlist: Option<usize>,
    json: bool,
}

pub(crate) fn run(args: &[String]) -> ExitCode {
    let Some((verb, rest)) = args.split_first() else {
        return usage("say list or info");
    };
    let mut options = Options::default();
    let mut words: Vec<&str> = Vec::new();
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{arg} needs a value"));
        let taken = match arg.as_str() {
            "--json" => {
                options.json = true;
                Ok(())
            }
            "--keys" => value().map(|v| options.keys = Some(PathBuf::from(v))),
            "--exe" => value().map(|v| options.exe = Some(PathBuf::from(v))),
            "--names" => value().map(|v| options.names = Some(PathBuf::from(v))),
            "--filter" => value().map(|v| options.filter = Some(v)),
            "--playlist" => value().and_then(|v| {
                let n = v
                    .parse()
                    .map_err(|_| format!("--playlist takes a number, not {v}"))?;
                options.playlist = Some(n);
                Ok(())
            }),
            other if other.starts_with("--") => Err(format!("unknown option {other}")),
            other => {
                words.push(other);
                Ok(())
            }
        };
        if let Err(why) = taken {
            return usage(&why);
        }
    }
    let done = match (verb.as_str(), words.as_slice()) {
        ("list", [root]) => list(Path::new(root), &options),
        ("info", [root, name]) => info(Path::new(root), name, &options),
        _ => return usage(&format!("`gta6 cutscene {verb}` takes other arguments")),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn usage(msg: &str) -> ExitCode {
    eprintln!("Error: {msg}");
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

/// The keys, the names and the cutscenes of the install at `root`.
fn open(root: &Path, options: &Options) -> Result<(GtaViKeys, NameResolver, Vec<Row>), String> {
    let keys = super::keys::load(options.keys.as_deref(), options.exe.as_deref())?;
    let names = super::name_sources::load(options.names.as_deref());
    let rows = catalogue::catalogue(root, &keys, &names);
    if rows.is_empty() {
        return Err(format!(
            "no cutscene scene body was found under {}: it names the folder GTA VI is installed in, \
             and its story packs' cinematic folders are named by the name resolver",
            root.display()
        ));
    }
    Ok((keys, names, rows))
}

fn list(root: &Path, options: &Options) -> Result<(), String> {
    let (_, _, rows) = open(root, options)?;
    let wanted = options.filter.as_deref().map(str::to_ascii_lowercase);
    let shown: Vec<&Row> = (rows.iter())
        .filter(|r| (wanted.as_deref()).is_none_or(|w| r.name.to_ascii_lowercase().contains(w)))
        .collect();
    if options.json {
        let rows: Vec<serde_json::Value> = (shown.iter())
            .map(|r| serde_json::json!({ "name": r.name, "group": r.group, "archive": r.archive }))
            .collect();
        println!("{}", serde_json::Value::Array(rows));
        return Ok(());
    }
    for r in &shown {
        let archive = r
            .archive
            .file_name()
            .map_or_else(String::new, |f| f.to_string_lossy().into_owned());
        println!("{:<56} {:<28} {archive}", r.name, r.group);
    }
    println!("{} of {} cutscene scenes", shown.len(), rows.len());
    Ok(())
}

/// The scene `row` holds, read and typed.
fn scene(row: &Row, keys: &GtaViKeys) -> Result<SceneFile, String> {
    let bytes = catalogue::read_scene(row, keys)?;
    cutscene::read(&bytes).map_err(|e| format!("{}: {e}", row.name))
}

/// `hash_XXXXXXXX`, or the name it is the hash of among `known`.
fn spelled(hash: u32, known: &[String]) -> String {
    (known.iter())
        .find(|k| name_hash32(k.as_bytes()) == hash)
        .cloned()
        .unwrap_or_else(|| format!("hash_{hash:08X}"))
}

fn info(root: &Path, name: &str, options: &Options) -> Result<(), String> {
    let (keys, names, rows) = open(root, options)?;
    let row = catalogue::find(&rows, name).ok_or_else(|| format!("no cutscene named {name}"))?;
    let file = scene(row, &keys)?;
    let resolve = |hash: u32| {
        let other = catalogue::sibling(&rows, row, hash)?;
        scene(other, &keys).ok().map(Arc::new)
    };
    let playlist = match options.playlist {
        Some(n) if n < file.playlists.len() => n,
        Some(n) => {
            return Err(format!(
                "{} has {} play lists, so no play list {n}",
                row.name,
                file.playlists.len()
            ))
        }
        None => file.default_playlist(Some(row.hash)).unwrap_or(0),
    };
    let laid = cutscene::lay_out(&file, playlist, &resolve);
    // Names a scene's hashes may be: its cast's keys, its own and its siblings' clip dictionaries.
    let mut known: Vec<String> = file.entities.iter().map(|e| e.label.clone()).collect();
    known.extend(
        (rows.iter())
            .filter(|r| r.group == row.group)
            .map(|r| format!("cin@{}", r.name)),
    );
    let model = |m: Option<u64>| {
        m.map(|m| {
            names
                .lookup(m)
                .map_or_else(|| format!("0x{m:016X}"), str::to_owned)
        })
    };
    if options.json {
        println!("{}", json(row, &file, playlist, &laid, &known, &model));
        return Ok(());
    }
    println!("{} ({}, {})", row.name, row.group, row.archive.display());
    println!(
        "  {} play lists; playing {} of {:.3} s: {} shots, {} clips",
        file.playlists.len(),
        playlist,
        laid.duration,
        laid.shots.len(),
        laid.tracks.len()
    );
    if !laid.unresolved.is_empty() {
        let missing: Vec<String> = laid
            .unresolved
            .iter()
            .map(|h| format!("hash_{h:08X}"))
            .collect();
        println!(
            "  scenes its reference sections name and were not found: {}",
            missing.join(", ")
        );
    }
    println!("  cast");
    for e in file.entities.iter().filter(|e| e.kind.is_cast()) {
        let clips = laid.tracks.iter().filter(|t| t.entity == e.id).count();
        let mut line = format!("    {:<32} {:?}, {clips} clips", e.label, e.kind);
        if let Some(m) = model(e.model) {
            line.push_str(&format!(", model {m}"));
        }
        if let Some(p) = e.preset {
            line.push_str(&format!(", preset hash_{p:08X}"));
        }
        if let Some(t) = e.tint {
            line.push_str(&format!(", tint {t}"));
        }
        println!("{line}");
    }
    println!("  shots");
    for (k, s) in laid.shots.iter().enumerate() {
        let camera = s
            .camera
            .map_or_else(|| "no camera".to_string(), |c| spelled(c, &known));
        let clip = (s.play).map_or_else(String::new, |p| {
            format!(
                ", clip {} {}",
                spelled(p.clip.dictionary, &known),
                spelled(p.clip.clip, &known)
            )
        });
        let modifiers: Vec<String> = s
            .modifiers
            .iter()
            .map(|m| format!("hash_{m:08X}"))
            .collect();
        println!(
            "    {k:>3} {:>8.3} .. {:>8.3} s  {camera}{clip}; {} lights; modifiers [{}]",
            s.start,
            s.end,
            s.lights.len(),
            modifiers.join(", ")
        );
    }
    println!("  clips");
    for t in &laid.tracks {
        println!(
            "    {:>8.3} .. {:>8.3} s  {:<32} {} {}",
            t.play.start,
            t.play.end,
            spelled(t.entity, &known),
            spelled(t.play.clip.dictionary, &known),
            spelled(t.play.clip.clip, &known)
        );
    }
    Ok(())
}

fn json(
    row: &Row,
    file: &SceneFile,
    playlist: usize,
    laid: &Cutscene,
    known: &[String],
    model: &dyn Fn(Option<u64>) -> Option<String>,
) -> serde_json::Value {
    let cast: Vec<serde_json::Value> = (file.entities.iter())
        .filter(|e| e.kind.is_cast())
        .map(|e| {
            serde_json::json!({
                "id": e.label,
                "kind": format!("{:?}", e.kind),
                "model": model(e.model),
                "preset": e.preset.map(|p| format!("hash_{p:08X}")),
                "tint": e.tint,
            })
        })
        .collect();
    let shots: Vec<serde_json::Value> = (laid.shots.iter())
        .map(|s| {
            serde_json::json!({
                "start": s.start,
                "end": s.end,
                "camera": s.camera.map(|c| spelled(c, known)),
                "clip": s.play.map(|p| spelled(p.clip.clip, known)),
                "dictionary": s.play.map(|p| spelled(p.clip.dictionary, known)),
                "modifiers": s.modifiers.iter().map(|m| format!("hash_{m:08X}")).collect::<Vec<_>>(),
                "lights": s.lights.iter().map(|l| spelled(*l, known)).collect::<Vec<_>>(),
            })
        })
        .collect();
    let clips: Vec<serde_json::Value> = (laid.tracks.iter())
        .map(|t| {
            serde_json::json!({
                "entity": spelled(t.entity, known),
                "start": t.play.start,
                "end": t.play.end,
                "dictionary": spelled(t.play.clip.dictionary, known),
                "clip": spelled(t.play.clip.clip, known),
                "rate": t.play.rate,
                "offset": t.play.offset,
            })
        })
        .collect();
    serde_json::json!({
        "name": row.name,
        "group": row.group,
        "archive": row.archive,
        "playlists": file.playlists.len(),
        "playlist": playlist,
        "duration": laid.duration,
        "unresolved": laid.unresolved.iter().map(|h| format!("hash_{h:08X}")).collect::<Vec<_>>(),
        "cast": cast,
        "shots": shots,
        "clips": clips,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The build's cutscenes list, and the first that lays out has shots and a cast. Install-gated.
    #[test]
    fn the_build_s_cutscenes_list_and_one_lays_out_with_shots_and_a_cast() {
        let what = "the cutscenes of a GTA VI build";
        let present = |var: &str| {
            std::env::var_os(var)
                .map(PathBuf::from)
                .filter(|p| p.exists())
        };
        let (Some(snapshot), Some(build)) = (
            present(or_io::container::rpf::GTA6_SNAPSHOT_ENV),
            present("OPENRAGE_GTA6_BUILD"),
        ) else {
            or_test_support::skip_install(
                what,
                format_args!(
                    "set {} and OPENRAGE_GTA6_BUILD",
                    or_io::container::rpf::GTA6_SNAPSHOT_ENV
                ),
            );
            return;
        };
        let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
        let names = super::super::name_sources::load(None);
        let rows = catalogue::catalogue(&build, &keys, &names);
        if rows.is_empty() {
            or_test_support::skip_install(
                what,
                format_args!("no story pack's scene folder is named"),
            );
            return;
        }
        // A take, `_p<n>_t<n>`, holds its own events; a master scene holds references to takes.
        let take = (rows.iter())
            .filter(|r| r.name.contains("_t0"))
            .find_map(|r| Some((r, scene(r, &keys).ok()?)))
            .expect("a take's scene reads");
        let (row, file) = take;
        let playlist = file
            .default_playlist(Some(row.hash))
            .expect("a take has a play list");
        let laid = cutscene::lay_out(&file, playlist, &|_| None);
        assert!(laid.duration > 0.0, "{} lasts no time", row.name);
        assert!(!laid.shots.is_empty(), "{} has no shot", row.name);
        assert!(
            file.entities.iter().any(|e| e.kind.is_cast()),
            "{} has no cast",
            row.name
        );
    }
}
