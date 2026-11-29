//! `gta6 mod`: a GTA VI mod package checked, the rows packages share listed, and an ordered list of
//! packages installed into an install as patched copies, listed and uninstalled.
//!
//!   `gta6 mod pack <folder>`                  checks a package and writes nothing
//!   `gta6 mod pack --from-export <dir> --against <archive|install> --out <package>`
//!                                             the rows an edited `rpf9 export --as open` folder
//!                                             changes, written as a new package
//!   `gta6 mod conflicts <folder>...`          the rows two packages change, and which wins
//!   `gta6 mod install <install> [--keys <snapshot>] [--exe <game.exe>] <folder>... [--dry-run]`
//!   `gta6 mod list <install>`                 the packages installed, in their order
//!   `gta6 mod uninstall <install>`            every kept original back in place
//!
//! An install takes the whole ordered list, the last package winning a row two change, and brings the
//! install to exactly that list; `--dry-run` plans every body against its row and writes nothing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use or_project::gta6_mod::{
    conflicts, install, installed, plan_install, uninstall_all, InstallReport, ModPackage,
    PATCHED_NOTE,
};

/// The options that take a value.
const VALUES: [&str; 10] = [
    "--keys",
    "--exe",
    "--names",
    "--from-export",
    "--against",
    "--out",
    "--name",
    "--version",
    "--author",
    "--about",
];

/// The options only `pack --from-export` takes.
const PACK_ONLY: [&str; 7] = [
    "--names",
    "--against",
    "--out",
    "--name",
    "--version",
    "--author",
    "--about",
];

const USAGE: &str = "\
usage:
  openrage-cli gta6 mod pack <folder>
  openrage-cli gta6 mod pack --from-export <dir> --against <archive|install> --out <package> [--keys <snapshot>] [--exe <game.exe>] [--names <dir>] [--name <name>] [--version <v>] [--author <who>] [--about <text>]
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
    let mut dry_run = false;
    let mut values: BTreeMap<&str, String> = BTreeMap::new();
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--dry-run" => dry_run = true,
            flag if VALUES.contains(&flag) => match it.next() {
                Some(value) => {
                    values.insert(flag, value.clone());
                }
                None => return usage(&format!("{arg} needs a value")),
            },
            other if other.starts_with("--") => return usage(&format!("unknown option {other}")),
            other => positionals.push(PathBuf::from(other)),
        }
    }
    let path = |flag: &str| values.get(flag).map(PathBuf::from);
    let (keys, exe) = (path("--keys"), path("--exe"));
    let packing = values.contains_key("--from-export");
    let keyed = verb == "install" || (verb == "pack" && packing);
    if (!keyed && (keys.is_some() || exe.is_some())) || (dry_run && verb != "install") {
        return usage(
            "--dry-run is for install, and --keys and --exe for install and pack --from-export",
        );
    }
    if !packing && PACK_ONLY.iter().any(|flag| values.contains_key(flag)) {
        return usage("--names, --against, --out, --name, --version, --author and --about are for pack --from-export");
    }
    let done = match (verb.as_str(), positionals.as_slice()) {
        ("pack", []) if packing => pack_from_export(&values, keys.as_deref(), exe.as_deref()),
        ("pack", [_, ..]) if packing => {
            return usage("pack --from-export takes no package folder: --out names the new one")
        }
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

/// `pack --from-export`: the rows whose files an export folder changes, against the archive or
/// install it was exported from, as a new package named by `--name` or the package folder.
fn pack_from_export(
    values: &BTreeMap<&str, String>,
    keys: Option<&Path>,
    exe: Option<&Path>,
) -> Result<String, String> {
    let need = |flag: &str| {
        (values.get(flag).map(PathBuf::from))
            .ok_or_else(|| format!("pack --from-export needs {flag}"))
    };
    let (dir, against, out) = (need("--from-export")?, need("--against")?, need("--out")?);
    let said = |flag: &str| values.get(flag).cloned().unwrap_or_default();
    let name = match values.get("--name") {
        Some(name) => name.clone(),
        None => {
            (out.file_name()).map_or_else(|| "mod".to_owned(), |n| n.to_string_lossy().into_owned())
        }
    };
    let package = ModPackage {
        name,
        version: said("--version"),
        author: said("--author"),
        about: said("--about"),
        files: Vec::new(),
    };
    let keys = crate::gta6_keys::load(keys, exe)?;
    // The names the export was made with, so its files are walked under the same names.
    let resolver = crate::rpf9::load_resolver(values.get("--names").map(Path::new));
    let cancel = crate::jobs::on_interrupt();
    crate::rpf9::import::pack_from_export(&dir, &against, &out, package, &keys, &resolver, &cancel)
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
    fn pack_from_an_export_takes_its_own_options_and_no_package_folder() {
        assert_eq!(run(&args(&["pack", "p", "--out", "x"])), ExitCode::from(2));
        assert_eq!(run(&args(&["pack", "p", "--keys", "k"])), ExitCode::from(2));
        let given = [
            "pack",
            "p",
            "--from-export",
            "e",
            "--against",
            "a",
            "--out",
            "x",
        ];
        assert_eq!(run(&args(&given)), ExitCode::from(2));
        let dry = ["pack", "--from-export", "e", "--dry-run"];
        assert_eq!(run(&args(&dry)), ExitCode::from(2));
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
