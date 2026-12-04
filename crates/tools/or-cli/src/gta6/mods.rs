//! `mod list|apply|revert`: the mods folder of a GTA VI build, Lenny's Mod Loader's model for a
//! game whose archives cannot be rewritten freely: each mod is a folder of an `install.xml` and
//! loose bodies, and applying them writes the archives as patched copies, in place, whose tables
//! stay byte for byte.
//!
//!   `mod list <build-root> [--mods <dir>]`
//!   `mod apply <build-root> [--mods <dir>] [--out <dir>] [--names <dir>] [--keys <snapshot>] [--exe <game.exe>]`
//!   `mod revert <build-root>`
//!
//! The mods folder is `<build-root>/mods` unless `--mods` names another. Apply writes the build's
//! own archives unless `--out` names a folder to write the copies to; in place, it runs on the
//! same transactional `.openrage/` patching, backup/restore, and verification engine in
//! `or_project` as `openrage-cli gta6 mod`, keeping each original once under
//! `.openrage/originals/` with a journal and SHA-256 verification. The build follows the mods
//! folder: a mod disabled or taken out has its rows taken out of the build again by the next
//! apply, and `mod revert` also restores any legacy `<archive>.orp` sidecars.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use or_project::gta6_mods::{apply, list_mods, revert, ApplyReport, ApplyTarget, MODS_FOLDER};

const USAGE: &str = "\
usage:
  openrage-cli mod list <build-root> [--mods <dir>]
  openrage-cli mod apply <build-root> [--mods <dir>] [--out <dir>] [--names <dir>] [--keys <snapshot>] [--exe <game.exe>]
  openrage-cli mod revert <build-root>
      (the mods folder is <build-root>/mods unless --mods names another; apply writes the build's
       own archives, keeping each original once under .openrage/originals/ with journaled
       verification shared with `gta6 mod`, unless --out names a folder to write the copies to;
       a PlayStation 5 build's tables stay enciphered, so its mods wait on a key snapshot for that
       build)";

fn usage(msg: &str) -> ExitCode {
    eprintln!("Error: {msg}");
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

pub(crate) fn run(args: &[String]) -> ExitCode {
    let Some((verb, rest)) = args.split_first() else {
        return usage("give a verb");
    };
    let mut positionals = Vec::new();
    let (mut mods, mut out) = (None, None);
    let (mut keys, mut exe, mut names) = (None, None, None);
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let slot = match arg.as_str() {
            "--mods" => &mut mods,
            "--out" => &mut out,
            "--keys" => &mut keys,
            "--exe" => &mut exe,
            "--names" => &mut names,
            other if other.starts_with("--") => return usage(&format!("unknown option {other}")),
            other => {
                positionals.push(PathBuf::from(other));
                continue;
            }
        };
        match it.next() {
            Some(value) => *slot = Some(PathBuf::from(value)),
            None => return usage(&format!("{arg} needs a value")),
        }
    }
    let Some(root) = positionals.first() else {
        return usage(&format!("{verb} takes a build root"));
    };
    let mods = mods.unwrap_or_else(|| root.join(MODS_FOLDER));
    match verb.as_str() {
        "list" => list(&mods),
        "apply" => apply_verb(root, &mods, out, names, keys, exe),
        "revert" => match revert(root) {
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
        },
        "-h" | "--help" | "help" => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        other => usage(&format!("unknown verb {other:?}")),
    }
}

/// `mod list`: every mod of the folder, its label, and what it replaces.
fn list(mods: &Path) -> ExitCode {
    match list_mods(mods) {
        Ok(listed) => {
            if listed.is_empty() {
                println!("{}: no mods", mods.display());
                return ExitCode::SUCCESS;
            }
            for module in listed {
                println!(
                    "{} {} by {} ({}) replaces {}",
                    if module.enabled { " " } else { "-" },
                    module.manifest.name,
                    module.manifest.author,
                    module.manifest.version,
                    module.manifest.replacements.len(),
                );
                for replacement in &module.manifest.replacements {
                    println!("    {}", replacement.game_path());
                }
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `mod apply`: the enabled mods planned against the build, then written.
fn apply_verb(
    root: &Path,
    mods: &Path,
    out: Option<PathBuf>,
    names: Option<PathBuf>,
    keys: Option<PathBuf>,
    exe: Option<PathBuf>,
) -> ExitCode {
    let listed = match list_mods(mods) {
        Ok(listed) => listed,
        Err(e) => {
            eprintln!("Error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let keys = match crate::gta6::keys::load(keys.as_deref(), exe.as_deref()) {
        Ok(keys) => keys,
        Err(e) => {
            eprintln!("Error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let resolver = crate::rpf::rpf9::load_resolver(names.as_deref());
    let target = match out {
        Some(dir) => ApplyTarget::Folder(dir),
        None => ApplyTarget::InPlace,
    };
    let report: ApplyReport = match apply(root, &listed, &keys, &resolver, &target) {
        Ok(report) => report,
        Err(e) => {
            eprintln!("Error: {e}");
            return ExitCode::FAILURE;
        }
    };
    for line in &report.lines {
        println!("{line}");
    }
    if report.written {
        println!("{}", crate::rpf::rpf9::patch::PATCHED);
    }
    if report.is_refused() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
