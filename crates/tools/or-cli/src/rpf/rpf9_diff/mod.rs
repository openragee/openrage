//! `rpf9 diff`: what one GTA VI (RPF9) archive changes against another, entry by entry.
//!
//!   `rpf9 diff <a.rpf> <b.rpf> [--names <dir>] [--keys <snapshot>] [--exe <exe>] [--json]`
//!
//! Entries are paired through the decrypted tables by their name64 hash, never by position. An entry
//! only in B is added, one only in A removed, and an unpaired pair holding the same stored bytes or
//! the same decoded body is a rename. A pair whose stored bytes or row differ is changed, stored apart
//! only when the decoded bodies agree; otherwise a nested archive is compared again
//! inside, a PSO or RBF body field by field through the metadata reader, and a text or XML body line
//! by line. Both archives are only read.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use or_io::container::rpf::{GtaViKeys, NameResolver};
use or_project::gta6_mod::archive_diff::{diff_archives, Change, Size, Summary};

use crate::rpf::rpf9::load_resolver;

/// How many fields or lines of one summary the text report shows.
const SHOWN: usize = 12;

const USAGE: &str = "\
usage:
  openrage-cli rpf9 diff <a.rpf> <b.rpf> [--names <dir>] [--keys <snapshot>] [--exe <exe>] [--json]
  openrage-cli rpf9 diff --installed <install> [--keys <snapshot>] [--exe <exe>] [--names <dir>] [--archive NAME] [--rows] [<package folder>...]";

pub(crate) mod installed;

pub(crate) fn run(args: &[String]) -> ExitCode {
    if args.iter().any(|arg| arg == "--installed") {
        return installed::run(args);
    }
    let (mut names_dir, mut keys_path, mut json) = (None::<PathBuf>, None::<PathBuf>, false);
    let mut exe_path = None::<PathBuf>;
    let mut positionals: Vec<&str> = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--names" | "--keys" | "--exe" => {
                let Some(value) = it.next() else {
                    return usage(&format!("{arg} needs a value"));
                };
                let slot = match arg.as_str() {
                    "--names" => &mut names_dir,
                    "--keys" => &mut keys_path,
                    _ => &mut exe_path,
                };
                *slot = Some(PathBuf::from(value));
            }
            "--json" => json = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            other if other.starts_with("--") => return usage(&format!("unknown option {other}")),
            other => positionals.push(other),
        }
    }
    let [a, b] = positionals.as_slice() else {
        return usage("give two archives to compare");
    };
    let keys = match crate::gta6::keys::load(keys_path.as_deref(), exe_path.as_deref()) {
        Ok(keys) => keys,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let resolver = load_resolver(names_dir.as_deref());
    if resolver.is_empty() {
        eprintln!("(no recovered names found; entries show as their hash)");
    }
    match diff_files(Path::new(a), Path::new(b), &keys, &resolver) {
        Ok(changes) if json => {
            let value = serde_json::json!({ "a": a, "b": b, "changes": changes });
            match serde_json::to_string_pretty(&value) {
                Ok(text) => println!("{text}"),
                Err(e) => {
                    eprintln!("Error: {e}");
                    return ExitCode::FAILURE;
                }
            }
            ExitCode::SUCCESS
        }
        Ok(changes) => {
            print!("{}", render(a, b, &changes));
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

fn diff_files(
    a: &Path,
    b: &Path,
    keys: &GtaViKeys,
    resolver: &NameResolver,
) -> Result<Vec<Change>, String> {
    let mut fa = File::open(a).map_err(|e| format!("{}: {e}", a.display()))?;
    let mut fb = File::open(b).map_err(|e| format!("{}: {e}", b.display()))?;
    diff_archives(&mut fa, &mut fb, keys, resolver)
}

// --- the text report ----------------------------------------------------------

/// The plain-text report of `changes` between the archives labelled `a` and `b`.
pub(crate) fn render(a: &str, b: &str, changes: &[Change]) -> String {
    if changes.is_empty() {
        return format!("{a} and {b}: no entry differs\n");
    }
    let count = |want: fn(&Change) -> bool| changes.iter().filter(|&c| want(c)).count();
    let mut out = format!(
        "{a} -> {b}: {} added, {} removed, {} renamed, {} changed\n",
        count(|c: &Change| matches!(c, Change::Added { .. })),
        count(|c: &Change| matches!(c, Change::Removed { .. })),
        count(|c: &Change| matches!(c, Change::Renamed { .. })),
        count(|c: &Change| matches!(c, Change::Changed { .. })),
    );
    for change in changes {
        match change {
            Change::Added { path, size } => out += &format!("  + {path}  {}\n", sizes(size)),
            Change::Removed { path, size } => out += &format!("  - {path}  {}\n", sizes(size)),
            Change::Renamed { from, to, size } => {
                out += &format!("  > {from} -> {to}  {}\n", sizes(size));
            }
            Change::Changed {
                path,
                before,
                after,
                summary,
            } => {
                out += &format!("  ~ {path}  {} -> {}\n", sizes(before), sizes(after));
                if let Some(summary) = summary {
                    render_summary(summary, &mut out);
                }
            }
        }
    }
    out
}

fn sizes(size: &Size) -> String {
    let n = |v: Option<u64>| v.map_or_else(|| "-".to_owned(), |v| v.to_string());
    format!("stored {}, real {}", n(size.stored), n(size.real))
}

fn render_summary(summary: &Summary, out: &mut String) {
    match summary {
        Summary::Fields {
            format,
            added,
            removed,
            changed,
        } => {
            *out += &format!(
                "      {format}: {} field(s) changed, {} added, {} removed\n",
                changed.len(),
                added.len(),
                removed.len()
            );
            let lines = changed
                .iter()
                .map(|c| format!("{}: {} -> {}", c.path, c.before, c.after));
            shown(out, "", lines);
            shown(out, "+ ", added.iter().cloned());
            shown(out, "- ", removed.iter().cloned());
        }
        Summary::Lines { added, removed } => {
            *out += &format!(
                "      text: {} line(s) added, {} removed\n",
                added.len(),
                removed.len()
            );
            shown(out, "+ ", added.iter().cloned());
            shown(out, "- ", removed.iter().cloned());
        }
        Summary::Nested { changes } => {
            *out += &format!("      nested archive: {changes} change(s) inside\n");
        }
        Summary::Stored => *out += "      stored apart only: the decoded bodies are the same\n",
        Summary::Unread { why } => *out += &format!("      not compared: {why}\n"),
    }
}

/// The first [`SHOWN`] of `items`, each cut to 160 characters, and how many more there are.
fn shown(out: &mut String, mark: &str, items: impl Iterator<Item = String>) {
    let mut more = 0usize;
    for (i, item) in items.enumerate() {
        if i >= SHOWN {
            more += 1;
            continue;
        }
        let cut: String = item.chars().take(160).collect();
        *out += &format!("        {mark}{cut}\n");
    }
    if more > 0 {
        *out += &format!("        ... and {more} more\n");
    }
}
