//! `rpf9 diff --installed`: every row of an install's archives whose inflated body differs from the
//! original the mod installer kept, with the package that changed it. It only reads.
//!
//!   `rpf9 diff --installed <install> [--keys <snapshot>] [--exe <exe>] [--names <dir>] [--archive NAME] [--rows] [<package folder>...]`
//!
//! The mod state names the packages in order and the archives they changed; which package changes a
//! row is read from the package folders given, the last in the installed order winning, or is the one
//! package where only one is installed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use or_project::gta6_mod::changes::{changes, Change, Changes};
use or_project::gta6_mod::{installed, ModPackage};

const READS_ONLY: &str = "Nothing is written: each archive in place is compared with the original \
the mod installer kept.";

const USAGE: &str = "\
usage:
  openrage-cli rpf9 diff --installed <install> [--keys <snapshot>] [--exe <game.exe>] [--names <dir>] [--archive NAME] [--rows] [<package folder>...]";

pub(crate) fn run(args: &[String]) -> ExitCode {
    let (mut install, mut keys, mut exe, mut names, mut only) = (None, None, None, None, None);
    let (mut rows, mut folders) = (false, Vec::new());
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let slot: &mut Option<String> = match arg.as_str() {
            "--rows" => {
                rows = true;
                continue;
            }
            "--installed" => &mut install,
            "--keys" => &mut keys,
            "--exe" => &mut exe,
            "--names" => &mut names,
            "--archive" => &mut only,
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            other if other.starts_with("--") => return usage(&format!("unknown option {other}")),
            other => {
                folders.push(PathBuf::from(other));
                continue;
            }
        };
        match it.next() {
            Some(value) => *slot = Some(value.clone()),
            None => return usage(&format!("{arg} needs a value")),
        }
    }
    let Some(install) = install.map(PathBuf::from) else {
        return usage("--installed needs the install folder");
    };
    match report(
        &install,
        &folders,
        (keys, exe, names),
        only.as_deref(),
        rows,
    ) {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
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

/// The snapshot, executable and names folder options.
type Sources = (Option<String>, Option<String>, Option<String>);

fn report(
    install: &Path,
    folders: &[PathBuf],
    (keys, exe, names): Sources,
    only: Option<&str>,
    rows: bool,
) -> Result<String, String> {
    // With nothing installed there is no original to compare, and no key is needed to say so.
    if installed(install)
        .map_err(|e| e.to_string())?
        .order
        .is_empty()
    {
        return Ok(render(install, &Changes::default(), only, rows));
    }
    let packages = (folders.iter())
        .map(|dir| ModPackage::read(dir).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    let (keys, exe) = (
        keys.as_deref().map(Path::new),
        exe.as_deref().map(Path::new),
    );
    let keys = crate::gta6::keys::load(keys, exe)?;
    let resolver = crate::gta6::name_sources::load(names.as_deref().map(Path::new));
    let found = changes(install, &keys, &resolver, &packages, only, &mut |_, _| true)?;
    Ok(render(install, &found, only, rows))
}

/// The plain-text report of `found` for the install at `install`, each row's line with `rows`.
pub(crate) fn render(install: &Path, found: &Changes, only: Option<&str>, rows: bool) -> String {
    if found.order.is_empty() {
        return format!(
            "{}: no mod is installed, so no archive has a kept original to compare with. {READS_ONLY}\n",
            install.display()
        );
    }
    let mut out = format!(
        "{}: installed in this order, the last winning a row two change: {}\n",
        install.display(),
        found.order.join(", ")
    );
    if found.archives.is_empty() && found.refused.is_empty() {
        out += &format!(
            "No archive the mods changed is named {}.\n",
            only.unwrap_or_default()
        );
    }
    for archive in &found.archives {
        let mine: Vec<&Change> = (found.rows.iter())
            .filter(|c| c.archive == *archive)
            .collect();
        let mut by: BTreeMap<&str, usize> = BTreeMap::new();
        for change in &mine {
            *by.entry(change.package.as_deref().unwrap_or("?"))
                .or_default() += 1;
        }
        let by: Vec<String> = by
            .iter()
            .map(|(name, n)| format!("{n} by {name}"))
            .collect();
        out += &match mine.len() {
            0 => format!("{archive}: no row differs from its kept original\n"),
            n => format!(
                "{archive}: {n} row(s) differ from its kept original: {}\n",
                by.join(", ")
            ),
        };
        for change in mine.iter().filter(|_| rows) {
            let differ = change.differ.map_or_else(
                || "bytes not counted".to_owned(),
                |(n, of)| format!("{n} of {of} bytes differ"),
            );
            let package = match &change.package {
                Some(name) => format!("by {name}"),
                None => format!("by one of {}", found.order.join(", ")),
            };
            out += &format!(
                "  {}  {}  {differ}  {package}\n",
                change.row.join("/"),
                change.kind
            );
            if let Some(what) = &change.what {
                out += &format!("      {what}\n");
            }
        }
    }
    for (archive, why) in &found.refused {
        out += &format!("{archive}: not compared: {why}\n");
    }
    if (found.rows.iter()).any(|c| c.package.is_none()) {
        out += "A row marked ? is changed by one of the packages installed: give their folders to name which.\n";
    }
    out += READS_ONLY;
    out.push('\n');
    out
}

#[cfg(test)]
#[path = "installed_tests.rs"]
mod tests;
