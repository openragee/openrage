//! `rpf9 find`: every entry of every archive under an install folder, nested archives included,
//! whose name holds a substring, whose hash is given, or whose kind matches; one line per entry.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use or_io::container::rpf::gta6_kinds::entry_kinds;
pub(super) use or_io::container::rpf::gta6_query::{matches, parse_kind, Kind, Query};
use or_io::container::rpf::{Gta6Mount, GtaViKeys, NameResolver};

use super::{
    build_archives, load_keys, load_resolver, take_common, usage, Common, CENSUS_MAX_DEPTH,
};

/// One matching entry: the archive file, the nested archives walked to reach it, the entry's name
/// and its real size where the row states one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Hit {
    pub(super) archive: PathBuf,
    pub(super) inner: Vec<String>,
    pub(super) entry: String,
    pub(super) size: Option<u64>,
    pub(super) kind: String,
}

/// The matches of a search and how many archives or nested tables could not be opened.
#[derive(Debug, Default)]
pub(super) struct Found {
    pub(super) hits: Vec<Hit>,
    pub(super) archives: usize,
    pub(super) refused: usize,
}

pub(super) fn run(args: &[String]) -> ExitCode {
    let mut common = Common::default();
    let mut root: Option<&str> = None;
    let mut query = Query::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match take_common(&mut common, arg, &mut it) {
            Ok(true) => continue,
            Err(code) => return code,
            Ok(false) => {}
        }
        match arg.as_str() {
            "--name" => match it.next() {
                Some(v) => query.name = Some(v.to_ascii_lowercase()),
                None => return usage("--name needs a substring"),
            },
            "--hash" => match it.next().map(|v| parse_hash(v)) {
                Some(Ok(hash)) => query.hash = Some(hash),
                Some(Err(e)) => return usage(&e),
                None => return usage("--hash needs a hex value"),
            },
            "--kind" => match it.next().map(|v| parse_kind(v)) {
                Some(Ok(kind)) => query.kind = Some(kind),
                Some(Err(e)) => return usage(&e),
                None => return usage("--kind needs archive, a kind label or a class byte"),
            },
            other if other.starts_with("--") => return usage(&format!("unknown option {other}")),
            other => {
                if root.replace(other).is_some() {
                    return usage("give one install folder");
                }
            }
        }
    }
    let Some(root) = root else {
        return usage("give an install folder to search");
    };
    if query == Query::default() {
        return usage("give --name, --hash or --kind");
    }

    let keys = match load_keys(common.keys_path.as_deref(), common.exe_path.as_deref()) {
        Ok(keys) => keys,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let resolver = load_resolver(common.names_dir.as_deref());
    match cmd_find(Path::new(root), &query, &keys, &resolver) {
        Ok(found) => {
            for hit in &found.hits {
                let size = hit.size.map_or_else(|| "-".to_string(), |s| s.to_string());
                println!(
                    "{}\t{}\t{}\t{size}\t{}",
                    hit.archive.display(),
                    hit.inner.join("/"),
                    hit.entry,
                    hit.kind
                );
            }
            eprintln!(
                "{} match(es) in {} archive(s); {} table(s) could not be opened",
                found.hits.len(),
                found.archives,
                found.refused
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// A hash as `--hash` takes it: hexadecimal, with an optional `0x` or `hash_` prefix.
pub(super) fn parse_hash(text: &str) -> Result<u64, String> {
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .or_else(|| text.strip_prefix("hash_"))
        .unwrap_or(text);
    u64::from_str_radix(digits, 16).map_err(|e| format!("--hash {text:?} is not hexadecimal: {e}"))
}

/// Search `root` (one archive, or every archive of an install folder) for the entries `query`
/// matches, walking into every nested archive.
pub(super) fn cmd_find(
    root: &Path,
    query: &Query,
    keys: &GtaViKeys,
    resolver: &NameResolver,
) -> Result<Found, String> {
    let archives = if root.is_file() {
        vec![root.to_path_buf()]
    } else {
        build_archives(root)
    };
    if archives.is_empty() {
        return Err(format!("no .rpf under {}", root.display()));
    }
    let mut found = Found {
        archives: archives.len(),
        ..Found::default()
    };
    for path in &archives {
        let mut file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        match Gta6Mount::open_root(&mut file, keys) {
            Ok(mut mount) => {
                mount.archive.resolve_names(resolver);
                let mut walk = Walk {
                    file: &mut file,
                    query,
                    keys,
                    resolver,
                    archive: path,
                    found: &mut found,
                };
                walk.mount(&mount, &mut Vec::new());
            }
            Err(e) => {
                eprintln!("  {}: {e}", path.display());
                found.refused += 1;
            }
        }
    }
    Ok(found)
}

/// One archive file's search, recursing through its nested archives.
struct Walk<'a> {
    file: &'a mut File,
    query: &'a Query,
    keys: &'a GtaViKeys,
    resolver: &'a NameResolver,
    archive: &'a Path,
    found: &'a mut Found,
}

impl Walk<'_> {
    fn mount(&mut self, mount: &Gta6Mount, inner: &mut Vec<String>) {
        let kinds = entry_kinds(&mount.archive);
        for (entry, kind) in mount.archive.entries.iter().zip(kinds) {
            let is_archive = match mount.entry_begins_archive(&mut *self.file, entry) {
                Ok(is_archive) => is_archive,
                Err(_) => {
                    self.found.refused += 1;
                    false
                }
            };
            if matches(self.query, entry, &kind, is_archive) {
                self.found.hits.push(Hit {
                    archive: self.archive.to_path_buf(),
                    inner: inner.clone(),
                    entry: entry.display_name(),
                    size: entry.real,
                    kind: kind.into_owned(),
                });
            }
            if !is_archive {
                continue;
            }
            if inner.len() >= CENSUS_MAX_DEPTH {
                self.found.refused += 1;
                continue;
            }
            match mount.open_nested(&mut *self.file, entry, self.keys) {
                Ok(mut child) => {
                    child.archive.resolve_names(self.resolver);
                    inner.push(entry.display_name());
                    self.mount(&child, inner);
                    inner.pop();
                }
                Err(_) => self.found.refused += 1,
            }
        }
    }
}
