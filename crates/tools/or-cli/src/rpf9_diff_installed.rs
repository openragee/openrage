//! `rpf9 diff --installed`: every row of an install's archives whose inflated body differs from the
//! original the mod installer kept, with the package that changed it. It only reads.
//!
//!   `rpf9 diff --installed <install> [--keys <snapshot>] [--exe <exe>] [--names <dir>] [--archive NAME] [--rows] [<package folder>...]`
//!
//! The mod state names the packages in order and the archives they changed; which package changes a
//! row is read from the package folders given, the last in the installed order winning, or is the one
//! package where only one is installed.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use or_io::container::rpf::gta6_kinds::entry_kinds;
use or_io::container::rpf::{Gta6Entry, Gta6Mount, GtaViKeys, NameResolver};
use or_io::gta6::hash::name_hash64;
use or_project::gta6_mod::{installed, ModPackage};

use super::{body_capped, extent, same_stored, summarize, Ctx, Summary, MAX_DEPTH};

/// Where the installer keeps each archive's original, under the install, at the archive's own path.
const ORIGINALS: [&str; 2] = [".openrage", "originals"];
/// A body past this many bytes, inflated, is not read: its row is listed with its bytes uncounted.
const BODY_CAP: u64 = 256 << 20;
/// The characters of one line of what changed.
const LINE: usize = 160;
/// What a comparison stopped by its caller ends with.
pub const STOPPED: &str = "stopped before every archive was compared";
const NOT_PATCHED: &str = "its table is not its kept original's, so it is no patched copy of it; \
compare the two with rpf9-diff";
const READS_ONLY: &str = "Nothing is written: each archive in place is compared with the original \
the mod installer kept.";

const USAGE: &str = "\
usage:
  openrage-cli rpf9 diff --installed <install> [--keys <snapshot>] [--exe <game.exe>] [--names <dir>] [--archive NAME] [--rows] [<package folder>...]";

/// One row an installed mod changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The top archive, as the mod state names it under the install.
    pub archive: String,
    /// The row's name at each nesting level: its recovered name, or `hash_` and 16 hex digits.
    pub row: Vec<String>,
    /// The row's name64 hash at each nesting level.
    pub hashes: Vec<u64>,
    /// The path the Files tree shows the row under in its top archive.
    pub tree_path: String,
    pub kind: String,
    /// The bytes of the two inflated bodies that differ, and the bytes of the longer; `None` where one was not read.
    pub differ: Option<(u64, u64)>,
    /// The installed package that changes the row, where it is known.
    pub package: Option<String>,
    /// One line of what changed, where a reader takes the body, or why a body was not read.
    pub what: Option<String>,
}

/// What an install's mods changed: the packages in order, the archives compared, their rows, and why any was not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    pub order: Vec<String>,
    pub archives: Vec<String>,
    pub rows: Vec<Change>,
    pub refused: Vec<(String, String)>,
}

/// Every row the mods installed in `install` changed in each archive (named `only` where given), against its kept original; `tick` is told the bytes of the archives done and stops it with `false`.
pub fn changes(
    install: &Path,
    keys: &GtaViKeys,
    resolver: &NameResolver,
    packages: &[ModPackage],
    only: Option<&str>,
    tick: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<Changes, String> {
    let now = installed(install).map_err(|e| e.to_string())?;
    let archives: Vec<String> = (now.archives.into_iter())
        .filter(|archive| only.is_none_or(|name| named(archive, name)))
        .collect();
    let owners = owners(&now.order, packages);
    let sizes: Vec<u64> = (archives.iter())
        .map(|a| std::fs::metadata(install.join(a)).map_or(0, |m| m.len()))
        .collect();
    let total = sizes.iter().sum::<u64>();
    let mut found = Changes {
        order: now.order,
        ..Changes::default()
    };
    let mut done = 0u64;
    for (archive, size) in archives.into_iter().zip(sizes) {
        if !tick(done, total) {
            return Err(STOPPED.to_owned());
        }
        match compare(install, &archive, keys, resolver) {
            Ok(rows) => {
                found.rows.extend(rows);
                found.archives.push(archive);
            }
            Err(why) => found.refused.push((archive, why)),
        }
        done += size;
    }
    let alone = (found.order.len() == 1).then(|| found.order[0].clone());
    for change in &mut found.rows {
        let key = (change.archive.to_lowercase(), change.hashes.clone());
        change.package = owners.get(&key).cloned().or_else(|| alone.clone());
    }
    tick(total, total);
    Ok(found)
}

/// Whether the archive path `archive` is `name`, or its file name is, in any case.
fn named(archive: &str, name: &str) -> bool {
    let file = archive.rsplit('/').next().unwrap_or(archive);
    archive.eq_ignore_ascii_case(name) || file.eq_ignore_ascii_case(name)
}

/// A row part's name64 hash as the installer reads it: a `hash_` and 16 hex digits as it states, else the hash of the name.
fn part_hash(part: &str) -> u64 {
    part.strip_prefix("hash_")
        .filter(|hex| hex.len() == 16)
        .and_then(|hex| u64::from_str_radix(hex, 16).ok())
        .unwrap_or_else(|| name_hash64(part.as_bytes()))
}

/// The installed package that wins each row, by its archive lower-cased and its parts' hashes: of
/// `packages`, those `order` names, the later in it winning.
fn owners(order: &[String], packages: &[ModPackage]) -> HashMap<(String, Vec<u64>), String> {
    let mut listed: Vec<(usize, &ModPackage)> = (packages.iter())
        .filter_map(|p| Some((order.iter().position(|n| *n == p.name)?, p)))
        .collect();
    listed.sort_by_key(|(at, _)| *at);
    let mut owner = HashMap::new();
    for (_, package) in listed {
        for file in &package.files {
            let hashes = file.row.iter().map(|part| part_hash(part)).collect();
            owner.insert((file.archive.to_lowercase(), hashes), package.name.clone());
        }
    }
    owner
}

/// Where a walk is: the top archive, and the names, hashes and tree path of the rows above.
#[derive(Clone)]
struct At<'s> {
    archive: &'s str,
    row: Vec<String>,
    hashes: Vec<u64>,
    tree: Vec<String>,
}

impl<'s> At<'s> {
    fn enter(&self, entry: &Gta6Entry, nested: bool) -> At<'s> {
        let mut at = self.clone();
        at.row.push(entry.display_name());
        at.hashes.push(entry.name64);
        at.tree.extend(tree_parts(entry, nested));
        at
    }
}

/// The folders and file name the Files tree shows `entry` under: its recovered path's parts where
/// that is a plain relative path, else its hash; a nested archive's name ends in `.rpf`.
fn tree_parts(entry: &Gta6Entry, nested: bool) -> Vec<String> {
    let named: Vec<String> = (entry.name.as_deref())
        .map(|name| {
            (name.split(['/', '\\']).map(str::trim))
                .filter(|p| !p.is_empty() && *p != ".")
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let plain = !named.is_empty()
        && !(named.iter()).any(|p| p == ".." || p.chars().any(|c| c == ':' || c.is_control()));
    let mut parts = match (plain, entry.name64) {
        (true, _) => named,
        (false, 0) => vec![format!("entry_{}", entry.index)],
        (false, hash) => vec![format!("hash_{hash:016x}")],
    };
    if let Some(last) = parts.last_mut().filter(|_| nested) {
        if !last.to_ascii_lowercase().ends_with(".rpf") {
            last.push_str(".rpf");
        }
    }
    parts
}

/// The rows of `archive` in `install` whose body differs from its kept original's.
fn compare(
    install: &Path,
    archive: &str,
    keys: &GtaViKeys,
    resolver: &NameResolver,
) -> Result<Vec<Change>, String> {
    let kept = (ORIGINALS.iter())
        .fold(install.to_path_buf(), |path, part| path.join(part))
        .join(archive);
    let open = |path: &Path| File::open(path).map_err(|e| format!("{}: {e}", path.display()));
    let (mut fa, mut fb) = (open(&kept)?, open(&install.join(archive))?);
    let mut ma =
        Gta6Mount::open_root(&mut fa, keys).map_err(|e| format!("its kept original: {e}"))?;
    let mut mb = Gta6Mount::open_root(&mut fb, keys).map_err(|e| format!("in place: {e}"))?;
    ma.archive.resolve_names(resolver);
    mb.archive.resolve_names(resolver);
    let mut ctx = Ctx {
        a: &mut fa,
        b: &mut fb,
        keys,
        resolver,
    };
    let top = At {
        archive,
        row: Vec::new(),
        hashes: Vec::new(),
        tree: Vec::new(),
    };
    let mut out = Vec::new();
    walk(&mut ctx, (&ma, &mb), &top, 0, &mut out)?;
    Ok(out)
}

/// Every row of `mb` whose body differs from the same row of `ma`, a nested archive's rows within it.
fn walk(
    ctx: &mut Ctx<'_, File, File>,
    (ma, mb): (&Gta6Mount, &Gta6Mount),
    at: &At<'_>,
    depth: usize,
    out: &mut Vec<Change>,
) -> Result<(), String> {
    let (ea, eb) = (&ma.archive.entries, &mb.archive.entries);
    let same_table = ea.len() == eb.len()
        && (ea.iter().zip(eb)).all(|(a, b)| a.name64 == b.name64 && a.index == b.index);
    if !same_table {
        return Err(NOT_PATCHED.to_owned());
    }
    let (xa, xb) = (ma.archive.entry_extras(), mb.archive.entry_extras());
    let kinds = entry_kinds(&mb.archive);
    for (i, (a, b)) in ea.iter().zip(eb).enumerate() {
        let stored = (extent(ma, a, &xa), extent(mb, b, &xb));
        if same_stored(ctx, stored)? {
            continue;
        }
        let nested = ma.entry_begins_archive(&mut *ctx.a, a).unwrap_or(false)
            && mb.entry_begins_archive(&mut *ctx.b, b).unwrap_or(false);
        let here = at.enter(b, nested);
        if nested {
            let path = here.row.join("/");
            if depth >= MAX_DEPTH {
                return Err(format!("{path} nests deeper than {MAX_DEPTH} levels"));
            }
            let opened = (
                ma.open_nested(&mut *ctx.a, a, ctx.keys),
                mb.open_nested(&mut *ctx.b, b, ctx.keys),
            );
            let (mut ca, mut cb) = match opened {
                (Ok(ca), Ok(cb)) => (ca, cb),
                (Err(e), _) | (_, Err(e)) => return Err(format!("{path}: {e}")),
            };
            ca.archive.resolve_names(ctx.resolver);
            cb.archive.resolve_names(ctx.resolver);
            walk(ctx, (&ca, &cb), &here, depth + 1, out)?;
            continue;
        }
        let read = (
            body_capped(&mut *ctx.a, ma, a, stored.0, ctx.keys, BODY_CAP),
            body_capped(&mut *ctx.b, mb, b, stored.1, ctx.keys, BODY_CAP),
        );
        let (differ, what) = match read {
            (Ok(x), Ok(y)) => match differing(&x, &y) {
                // Stored apart only: the inflated bodies are the same.
                0 => continue,
                n => (Some((n, x.len().max(y.len()) as u64)), what_changed(&x, &y)),
            },
            (Err(why), _) | (_, Err(why)) => (None, Some(format!("not read: {why}"))),
        };
        out.push(Change {
            archive: at.archive.to_owned(),
            row: here.row,
            hashes: here.hashes,
            tree_path: here.tree.join("/"),
            kind: kinds.get(i).map_or_else(String::new, |k| k.to_string()),
            differ,
            package: None,
            what,
        });
    }
    Ok(())
}

/// The bytes at which `a` and `b` differ, a byte only one of them has counted as differing.
fn differing(a: &[u8], b: &[u8]) -> u64 {
    let apart = a.iter().zip(b).filter(|(x, y)| x != y).count();
    (apart + a.len().abs_diff(b.len())) as u64
}

/// One line of what differs between two bodies a reader takes: the first metadata member changed,
/// the lines of a text, or the labels of a text table; `None` for a body no reader takes.
fn what_changed(a: &[u8], b: &[u8]) -> Option<String> {
    let line = match summarize(a, b) {
        Some(Summary::Fields {
            format,
            added,
            removed,
            changed,
        }) => {
            let first = (changed.first())
                .map(|c| format!("{}: {} -> {}", c.path, c.before, c.after))
                .or_else(|| added.first().map(|f| format!("+ {f}")))
                .or_else(|| removed.first().map(|f| format!("- {f}")))?;
            match changed.len() + added.len() + removed.len() - 1 {
                0 => format!("{format} {first}"),
                more => format!("{format} {first} (and {more} more)"),
            }
        }
        Some(Summary::Lines { added, removed }) => format!(
            "text: {} line(s) added, {} removed",
            added.len(),
            removed.len()
        ),
        _ => text_labels(a, b)?,
    };
    Some(line.chars().take(LINE).collect())
}

/// The labels of two text tables whose text differs, or that only one holds.
fn text_labels(a: &[u8], b: &[u8]) -> Option<String> {
    let (before, _) = or_io::gta6::text::read(a).ok()?;
    let (after, _) = or_io::gta6::text::read(b).ok()?;
    let held: BTreeMap<u32, _> = (before.entries.iter()).map(|e| (e.key, &e.item)).collect();
    let now: HashSet<u32> = after.entries.iter().map(|e| e.key).collect();
    let mut keys: Vec<u32> = (after.entries.iter())
        .filter(|e| held.get(&e.key).is_none_or(|item| **item != e.item))
        .map(|e| e.key)
        .collect();
    keys.extend(held.keys().filter(|k| !now.contains(*k)));
    let shown: Vec<String> = keys.iter().take(4).map(|k| format!("{k:08X}")).collect();
    let more = keys.len().saturating_sub(shown.len());
    Some(match more {
        0 => format!("text table: label(s) {}", shown.join(", ")),
        n => format!("text table: label(s) {} and {n} more", shown.join(", ")),
    })
}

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
    let keys = crate::gta6_keys::load(keys, exe)?;
    let resolver = crate::gta6_name_sources::load(names.as_deref().map(Path::new));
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
#[path = "rpf9_diff_installed_tests.rs"]
mod tests;
