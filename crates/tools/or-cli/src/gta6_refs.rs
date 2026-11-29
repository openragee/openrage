//! `gta6 refs`: what a file of a GTA VI install states of other files by the hash of a name, each
//! with the files that hold it or marked as held nowhere, or with `--used-by` the files that state
//! it; `--depth` goes on from each file reached, and a file reached again is not gone on from.
//!
//! The index is read from every archive the game mounts and every loose texture pack; with
//! `--index` it is kept in that file and an archive unchanged since is not read again. It reads
//! the install and writes nothing into it or any archive.

use std::path::PathBuf;
use std::process::ExitCode;

use or_depends::gta6_refs::kept::{self, Kept};
use or_depends::gta6_refs::read::read_install;
use or_depends::gta6_refs::{Direction, Index};

const USAGE: &str = "\
usage: openrage-cli gta6 refs <install-dir> <file> [--used-by] [--depth <n>] [--index <file>] [--keys <snapshot>] [--exe <game.exe>] [--names <dir>]
      (<file> is its path under the install as the Files tree shows it, archives and nested archives as folders, or its last part where one file has it; --index keeps what was read in that file, outside the install)";

#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    install: PathBuf,
    file: String,
    used_by: bool,
    depth: usize,
    index: Option<PathBuf>,
    keys: Option<PathBuf>,
    exe: Option<PathBuf>,
    names: Option<PathBuf>,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        depth: 1,
        ..Options::default()
    };
    let mut positionals = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = |what: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{arg} needs {what}"))
        };
        match arg.as_str() {
            "--used-by" => options.used_by = true,
            "--depth" => {
                let depth = value("a count")?;
                options.depth = (depth.parse::<usize>().ok())
                    .filter(|&d| d > 0)
                    .ok_or_else(|| format!("--depth {depth:?} is not a count above 0"))?;
            }
            "--index" => options.index = Some(PathBuf::from(value("a file")?)),
            "--keys" => options.keys = Some(PathBuf::from(value("a snapshot file")?)),
            "--exe" => options.exe = Some(PathBuf::from(value("the GTA VI executable")?)),
            "--names" => options.names = Some(PathBuf::from(value("a folder")?)),
            other if other.starts_with("--") => return Err(format!("unknown option {other}")),
            other => positionals.push(other.to_string()),
        }
    }
    let [install, file] = positionals.as_slice() else {
        return Err("give the install folder and one file".to_string());
    };
    options.install = PathBuf::from(install);
    options.file = file.clone();
    if let Some(index) = &options.index {
        if crate::rpf9::export::lies_in(index, &options.install) {
            return Err(format!(
                "--index {} is in the install; the index is kept only outside it",
                index.display()
            ));
        }
    }
    Ok(options)
}

pub(crate) fn run(args: &[String]) -> ExitCode {
    let options = match parse(args) {
        Ok(options) => options,
        Err(e) => {
            eprintln!("Error: {e}");
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match refs(&options) {
        Ok(lines) => {
            for line in lines {
                println!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn refs(options: &Options) -> Result<Vec<String>, String> {
    let keys = crate::gta6_keys::load(options.keys.as_deref(), options.exe.as_deref())?;
    let names = crate::gta6_name_sources::load(options.names.as_deref());
    let kept = match &options.index {
        Some(path) => kept::load(path).unwrap_or_else(|e| {
            eprintln!("{}: {e}; the index is read again", path.display());
            Kept::default()
        }),
        None => Kept::default(),
    };
    let mut progress = |line: &str| eprintln!("  {line}");
    let (read, report) = read_install(
        &options.install,
        &keys,
        &names,
        &kept,
        &|| false,
        &mut progress,
    )
    .map_err(|e| e.to_string())?;
    eprintln!(
        "{} archive(s) and pack(s), {} unchanged since they were kept; {} refused; {} bodies not read",
        report.archives,
        report.kept,
        report.refused.len(),
        report.unread
    );
    for refused in &report.refused {
        eprintln!("  refused: {refused}");
    }
    if let Some(path) = &options.index {
        match kept::save(path, &read) {
            Ok(()) => eprintln!("The index is kept in {}", path.display()),
            Err(e) => eprintln!("The index could not be kept in {}: {e}", path.display()),
        }
    }
    let index = Index::new(read.facts());
    lines(&index, &options.file, options.used_by, options.depth)
}

/// The lines `gta6 refs` prints of `file`: the file, then one line a step of the walk, indented by its depth.
fn lines(index: &Index, file: &str, used_by: bool, depth: usize) -> Result<Vec<String>, String> {
    let id = index.find(file).ok_or_else(|| {
        format!(
            "{file} states and holds no name the index read, or more than one file ends in it: \
             give its path under the install"
        )
    })?;
    let shown = |id: usize| {
        index
            .file(id)
            .map_or_else(String::new, |f| format!("{} ({})", f.place.path(), f.kind))
    };
    let mut out = vec![shown(id)];
    let direction = if used_by {
        Direction::UsedBy
    } else {
        Direction::Uses
    };
    let steps = index.walk(id, depth, direction);
    if steps.is_empty() {
        out.push(match direction {
            Direction::Uses => "  it states no name of another file".to_string(),
            Direction::UsedBy => "  no file the index read states a name it holds".to_string(),
        });
    }
    for step in steps {
        let indent = "  ".repeat(step.depth);
        let reached = match step.to {
            Some(to) if step.again => format!("{}, reached before", shown(to)),
            Some(to) => shown(to),
            None => "not in the install: no file the index read holds it".to_string(),
        };
        out.push(match step.stated {
            Some(stated) => format!("{indent}{stated} -> {reached}"),
            None => format!("{indent}used by {reached}"),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use or_depends::gta6_refs::{Expect, Facts, Key, Place, Stated};

    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn the_install_and_the_file_are_needed_and_a_depth_is_a_count_above_zero() {
        let line = "root a/b.#dr --used-by --depth 3 --index k.refs";
        let options = parse(&args(line)).expect("it parses");
        assert_eq!(options.file, "a/b.#dr");
        assert!(options.used_by);
        assert_eq!(options.depth, 3);
        assert_eq!(options.index, Some(PathBuf::from("k.refs")));
        assert_eq!(parse(&args("root a")).expect("it parses").depth, 1);
        assert!(parse(&args("root")).is_err());
        assert!(parse(&args("root a --depth 0")).is_err());
        assert!(parse(&args("root a --depth")).is_err());
        assert!(parse(&args("root a --what")).is_err());
    }

    #[test]
    fn a_texture_held_nowhere_is_printed_as_not_in_the_install() {
        let place = |inner: &str| Place {
            file: "levels.rpf".into(),
            inner: vec![inner.into()],
        };
        let index = Index::new(vec![
            Facts {
                place: place("a.#dr"),
                kind: "drawable".into(),
                provides: Vec::new(),
                states: vec![
                    Stated {
                        expect: Expect::Texture,
                        key: Key::H64(1),
                    },
                    Stated {
                        expect: Expect::Texture,
                        key: Key::H64(2),
                    },
                ],
            },
            Facts {
                place: place("a.#td"),
                kind: "texture dictionary".into(),
                provides: vec![(Expect::Texture, Key::H64(1))],
                states: Vec::new(),
            },
        ]);
        let uses = lines(&index, "a.#dr", false, 1).expect("it is found");
        assert_eq!(uses[0], "levels.rpf/a.#dr (drawable)");
        assert!(
            uses[1].ends_with("-> levels.rpf/a.#td (texture dictionary)"),
            "{uses:?}"
        );
        assert!(uses[2].contains("not in the install"), "{uses:?}");
        let users = lines(&index, "levels.rpf/a.#td", true, 2).expect("it is found");
        assert_eq!(users[1], "  used by levels.rpf/a.#dr (drawable)");
        assert!(lines(&index, "none", false, 1).is_err());
    }

    #[test]
    fn a_filter_prints_the_skeleton_holding_its_bones_and_the_skeleton_prints_it_as_a_user() {
        let place = |inner: &[&str]| Place {
            file: "anim.rpf".into(),
            inner: inner.iter().map(|s| s.to_string()).collect(),
        };
        let bone = |hash| (Expect::Bone, Key::H32(hash));
        let index = Index::new(vec![
            Facts {
                place: place(&["ped.#ft"]),
                kind: "fragment".into(),
                provides: vec![bone(1), bone(2), bone(3)],
                states: Vec::new(),
            },
            Facts {
                place: place(&["filters.#fd", "arm.iff"]),
                kind: or_depends::gta6_refs::FRAME_FILTER.into(),
                provides: Vec::new(),
                states: [1, 2]
                    .map(|h| Stated {
                        expect: Expect::Bone,
                        key: Key::H32(h),
                    })
                    .to_vec(),
            },
        ]);
        let uses = lines(&index, "arm.iff", false, 1).expect("it is found");
        assert_eq!(
            uses[1],
            "  skeleton holding the 2 bones it names -> anim.rpf/ped.#ft (fragment)"
        );
        let users = lines(&index, "ped.#ft", true, 1).expect("it is found");
        assert_eq!(
            users[1],
            "  used by anim.rpf/filters.#fd/arm.iff (frame filter)"
        );
    }
}
