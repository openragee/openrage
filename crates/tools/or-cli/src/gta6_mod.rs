//! `gta6 mod`: a GTA VI mod package checked, the rows packages share listed, and an ordered list of
//! packages installed into an install as patched copies, listed and uninstalled.
//!
//!   `gta6 mod pack <folder>`                  checks a package and writes nothing
//!   `gta6 mod conflicts <folder>...`          the rows two packages change, and which wins
//!   `gta6 mod install <install> [--keys <snapshot>] [--exe <game.exe>] <folder>... [--dry-run]`
//!   `gta6 mod list <install>`                 the packages installed, in their order
//!   `gta6 mod uninstall <install>`            every kept original back in place
//!
//! An install takes the whole ordered list, the last package winning a row two change, and brings the
//! install to exactly that list; `--dry-run` plans every body against its row and writes nothing.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use or_project::gta6_mod::{
    conflicts, install, installed, plan_install, uninstall_all, InstallReport, ModPackage,
    PATCHED_NOTE,
};

const USAGE: &str = "\
usage:
  openrage-cli gta6 mod pack <folder>
  openrage-cli gta6 mod conflicts <folder>...
  openrage-cli gta6 mod install <install> [--keys <snapshot>] [--exe <game.exe>] <folder>... [--dry-run]
  openrage-cli gta6 mod list <install>
  openrage-cli gta6 mod uninstall <install>";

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
    let (mut keys, mut exe, mut dry_run) = (None, None, false);
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let slot = match arg.as_str() {
            "--dry-run" => {
                dry_run = true;
                continue;
            }
            "--keys" => &mut keys,
            "--exe" => &mut exe,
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
    if verb != "install" && (dry_run || keys.is_some() || exe.is_some()) {
        return usage("--dry-run, --keys and --exe are for install");
    }
    let done = match (verb.as_str(), positionals.as_slice()) {
        ("pack", [folder]) => pack(folder),
        ("conflicts", folders) if !folders.is_empty() => list_conflicts(folders),
        ("install", [target, folders @ ..]) => {
            run_install(target, folders, keys.as_deref(), exe.as_deref(), dry_run)
        }
        ("list", [target]) => list(target),
        ("uninstall", [target]) => uninstall_all(target)
            .map(|()| {
                format!(
                    "{}: every kept original is back in place and the mod state is removed. \
                     {PATCHED_NOTE}",
                    target.display()
                )
            })
            .map_err(|e| e.to_string()),
        ("pack" | "list" | "uninstall", _) => return usage(&format!("{verb} takes one folder")),
        ("conflicts", _) => return usage("conflicts takes one or more package folders"),
        ("install", _) => return usage("install takes the install, then the package folders"),
        _ => return usage(&format!("unknown verb {verb}")),
    };
    match done {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn read_all(folders: &[PathBuf]) -> Result<Vec<(PathBuf, ModPackage)>, String> {
    folders
        .iter()
        .map(|dir| {
            ModPackage::read(dir)
                .map(|package| (dir.clone(), package))
                .map_err(|e| e.to_string())
        })
        .collect()
}

fn pack(folder: &Path) -> Result<String, String> {
    let package = ModPackage::read(folder).map_err(|e| e.to_string())?;
    let mut lines: Vec<String> = (package.files.iter())
        .map(|file| format!("{} in {}: {}", file.row.join("/"), file.archive, file.body))
        .collect();
    let archives: std::collections::BTreeSet<String> = (package.files.iter())
        .map(|file| file.archive.to_lowercase())
        .collect();
    lines.push(format!(
        "{}: the package {} {} by {} reads, {} row(s) in {} archive(s). Whether each body fits its \
         row is planned against an install by gta6 mod install --dry-run. {PATCHED_NOTE}",
        folder.display(),
        package.name,
        package.version,
        package.author,
        package.files.len(),
        archives.len()
    ));
    Ok(lines.join("\n"))
}

fn list_conflicts(folders: &[PathBuf]) -> Result<String, String> {
    let packages: Vec<ModPackage> = read_all(folders)?.into_iter().map(|(_, p)| p).collect();
    let found = conflicts(&packages);
    let mut lines: Vec<String> = found.iter().map(ToString::to_string).collect();
    lines.push(match found.len() {
        0 => format!("No row is changed by two packages. {PATCHED_NOTE}"),
        n => format!(
            "{n} row(s) changed by more than one package; in an install the last in the order \
             wins each. {PATCHED_NOTE}"
        ),
    });
    Ok(lines.join("\n"))
}

fn run_install(
    target: &Path,
    folders: &[PathBuf],
    keys: Option<&Path>,
    exe: Option<&Path>,
    dry_run: bool,
) -> Result<String, String> {
    let packages = read_all(folders)?;
    let keys = crate::gta6_keys::load(keys, exe)?;
    let mut shown = 0u64;
    let mut tick = |done: u64, total: u64| {
        let tenth = done.saturating_mul(10).checked_div(total).unwrap_or(10);
        if tenth > shown {
            shown = tenth;
            eprintln!("{}0%", tenth.min(10));
        }
        true
    };
    let report = match dry_run {
        true => plan_install(target, &keys, &packages, &mut tick),
        false => install(target, &keys, &packages, &mut tick),
    }
    .map_err(|e| e.to_string())?;
    Ok(said(&report, packages.len(), dry_run))
}

fn said(report: &InstallReport, packages: usize, dry_run: bool) -> String {
    let mut lines = Vec::new();
    let (patched, restored) = match dry_run {
        true => ("would be patched", "would be restored"),
        false => ("patched", "restored"),
    };
    for (word, archives) in [
        (patched, &report.patched),
        (restored, &report.restored),
        ("unchanged", &report.unchanged),
    ] {
        lines.extend(archives.iter().map(|archive| format!("{word}: {archive}")));
    }
    lines.extend(report.conflicts.iter().map(ToString::to_string));
    lines.push(match dry_run {
        true => format!(
            "Nothing was written: every one of the {} row(s) of {packages} package(s) fits in \
             place. {PATCHED_NOTE}",
            report.rows
        ),
        false => format!(
            "{} row(s) of {packages} package(s) are in place, each archive's original kept to \
             restore. {PATCHED_NOTE}",
            report.rows
        ),
    });
    lines.join("\n")
}

fn list(target: &Path) -> Result<String, String> {
    let now = installed(target).map_err(|e| e.to_string())?;
    if now.order.is_empty() {
        return Ok(format!("{}: no mod is installed.", target.display()));
    }
    Ok(format!(
        "{}: installed in this order, the last winning a row two change: {}\nArchives changed: \
         {}\n{PATCHED_NOTE}",
        target.display(),
        now.order.join(", "),
        now.archives.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_verb_given_the_wrong_arguments_is_a_usage_error() {
        assert_eq!(run(&args(&[])), ExitCode::from(2));
        assert_eq!(run(&args(&["pack"])), ExitCode::from(2));
        assert_eq!(run(&args(&["list", "a", "b"])), ExitCode::from(2));
        assert_eq!(run(&args(&["install"])), ExitCode::from(2));
        assert_eq!(run(&args(&["list", "a", "--dry-run"])), ExitCode::from(2));
        assert_eq!(run(&args(&["uninstall", "a", "--keys"])), ExitCode::from(2));
        assert_eq!(run(&args(&["remove", "a"])), ExitCode::from(2));
    }

    #[test]
    fn a_report_says_what_it_wrote_and_what_a_patched_copy_is() {
        let report = InstallReport {
            patched: vec!["a.rpf".into()],
            restored: vec!["b.rpf".into()],
            rows: 3,
            ..InstallReport::default()
        };
        let written = said(&report, 2, false);
        assert!(written.contains("patched: a.rpf"), "{written}");
        assert!(written.contains("restored: b.rpf"), "{written}");
        assert!(written.contains("3 row(s) of 2 package(s)"), "{written}");
        assert!(written.ends_with(PATCHED_NOTE), "{written}");
        let planned = said(&report, 2, true);
        assert!(planned.contains("would be patched: a.rpf"), "{planned}");
        assert!(planned.contains("Nothing was written"), "{planned}");
    }
}
