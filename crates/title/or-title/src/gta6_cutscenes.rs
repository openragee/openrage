//! GTA VI's cutscenes in an install: the scene bodies the story packs keep in their cinematic scene
//! folders, by name, and the `cin@` clip dictionaries those scenes play.
//!
//! ⚠ Every name comes from the name resolver: an archive whose entries it does not name lists none.

use std::fs::File;
use std::path::{Path, PathBuf};

use or_io::container::rpf::{Gta6Entry, Gta6Mount, GtaViKeys, NameResolver};
use or_io::gta6::hash::name_hash32;

/// The folder of a story archive whose nested archives hold the cutscenes' scene bodies.
pub const SCENES: &str = "anim/cinematic/animscene/";
/// The folder whose nested archives hold the clip dictionaries those scenes play.
pub const CLIPS: &str = "anim/cinematic/anim/";

/// One scene body of a cinematic scene folder.
#[derive(Debug, Clone)]
pub struct Row {
    pub name: String,
    /// The hash of its name, which a reference section names it by.
    pub hash: u32,
    pub archive: PathBuf,
    /// The nested archive it is in, its path after [`SCENES`].
    pub group: String,
    nested: Gta6Entry,
    entry: Gta6Entry,
}

/// A clip dictionary's body and the bodies of the animation sets named after it (`<name>-N`).
#[derive(Debug, Clone, Default)]
pub struct ClipBodies {
    pub name: String,
    pub dictionary: Vec<u8>,
    pub sets: Vec<Vec<u8>>,
}

/// The last part of an entry's path.
fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Whether `entry` is named, by the last part of its path, by the name hash `hash`.
fn named_by(entry: &Gta6Entry, hash: u32) -> bool {
    match entry.name.as_deref() {
        Some(name) => name_hash32(leaf(name).as_bytes()) == hash,
        None => entry.name32 == Some(hash),
    }
}

/// The archives of each story pack: `pack/<pack>/<archive>.rpf`, sorted.
pub fn story_archives(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(packs) = std::fs::read_dir(root.join("pack")) else {
        return found;
    };
    for pack in packs.flatten() {
        let Ok(files) = std::fs::read_dir(pack.path()) else {
            continue;
        };
        let rpf = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("rpf"));
        found.extend(files.flatten().map(|f| f.path()).filter(|p| rpf(p)));
    }
    found.sort();
    found
}

/// The top-level archive at `path`, its entries named.
fn open_top(
    path: &Path,
    keys: &GtaViKeys,
    names: &NameResolver,
) -> Result<(File, Gta6Mount), String> {
    let mut file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut top =
        Gta6Mount::open_root(&mut file, keys).map_err(|e| format!("{}: {e}", path.display()))?;
    top.archive.resolve_names(names);
    Ok((file, top))
}

/// Every cutscene scene body of the install at `root`, sorted by name.
pub fn catalogue(root: &Path, keys: &GtaViKeys, names: &NameResolver) -> Vec<Row> {
    let mut rows = Vec::new();
    for archive in story_archives(root) {
        let (mut file, top) = match open_top(&archive, keys, names) {
            Ok(opened) => opened,
            Err(why) => {
                tracing::debug!(%why, "a story archive's table does not open");
                continue;
            }
        };
        for nested in &top.archive.entries {
            let Some(group) = nested.name.as_deref().and_then(|n| n.strip_prefix(SCENES)) else {
                continue;
            };
            let mut inner = match top.open_nested(&mut file, nested, keys) {
                Ok(inner) => inner,
                Err(why) => {
                    tracing::debug!(%why, group, "a cinematic scene archive does not open");
                    continue;
                }
            };
            inner.archive.resolve_names(names);
            for entry in &inner.archive.entries {
                let name = entry.display_name();
                rows.push(Row {
                    hash: name_hash32(leaf(&name).as_bytes()),
                    name: leaf(&name).to_string(),
                    archive: archive.clone(),
                    group: group.to_string(),
                    nested: nested.clone(),
                    entry: entry.clone(),
                });
            }
        }
    }
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    rows
}

/// The row `name` names: its name in any case, or `hash_` and its name hash.
pub fn find<'r>(rows: &'r [Row], name: &str) -> Option<&'r Row> {
    let hash = (name.get(..5).filter(|p| p.eq_ignore_ascii_case("hash_")))
        .and_then(|_| u32::from_str_radix(&name[5..], 16).ok());
    (rows.iter()).find(|r| r.name.eq_ignore_ascii_case(name) || Some(r.hash) == hash)
}

/// The scene `hash` names in the same nested archive as `row`, as a reference section names it.
pub fn sibling<'r>(rows: &'r [Row], row: &Row, hash: u32) -> Option<&'r Row> {
    (rows.iter()).find(|r| r.hash == hash && r.group == row.group && r.archive == row.archive)
}

/// The inflated body of `row`'s scene: its virtual section, for a scene with no physical block.
pub fn read_scene(row: &Row, keys: &GtaViKeys) -> Result<Vec<u8>, String> {
    let mut file =
        File::open(&row.archive).map_err(|e| format!("{}: {e}", row.archive.display()))?;
    let top = Gta6Mount::open_root(&mut file, keys).map_err(|e| e.to_string())?;
    let inner = top
        .open_nested(&mut file, &row.nested, keys)
        .map_err(|e| e.to_string())?;
    (inner.read_entry_decrypted(&mut file, &row.entry, keys)).map_err(|e| e.to_string())
}

/// The clip dictionary whose name hashes to `dictionary` and its sets, from the clip folder of the
/// archive `row` is in: the nested archive of `row`'s group first, then each other one.
pub fn read_clips(
    row: &Row,
    dictionary: u32,
    keys: &GtaViKeys,
    names: &NameResolver,
) -> Result<ClipBodies, String> {
    let (mut file, top) = open_top(&row.archive, keys, names)?;
    let own = format!("{CLIPS}{}", row.group);
    let mut folders: Vec<&Gta6Entry> = (top.archive.entries.iter())
        .filter(|e| e.name.as_deref().is_some_and(|n| n.starts_with(CLIPS)))
        .collect();
    folders.sort_by_key(|e| e.name.as_deref() != Some(own.as_str()));
    for folder in folders {
        let mut inner = match top.open_nested(&mut file, folder, keys) {
            Ok(inner) => inner,
            Err(why) => {
                tracing::debug!(%why, "a cinematic clip archive does not open");
                continue;
            }
        };
        inner.archive.resolve_names(names);
        let Some(found) = inner
            .archive
            .entries
            .iter()
            .find(|e| named_by(e, dictionary))
        else {
            continue;
        };
        let read = |entry: &Gta6Entry, file: &mut File| {
            (inner.read_entry_decrypted(file, entry, keys))
                .map_err(|e| format!("{}: {e}", entry.display_name()))
        };
        let name = leaf(&found.display_name()).to_string();
        let prefix = format!("{name}-");
        let mut sets = Vec::new();
        for entry in &inner.archive.entries {
            if entry
                .name
                .as_deref()
                .is_some_and(|n| leaf(n).starts_with(&prefix))
            {
                sets.push(read(entry, &mut file)?);
            }
        }
        return Ok(ClipBodies {
            dictionary: read(found, &mut file)?,
            name,
            sets,
        });
    }
    Err(format!(
        "no clip dictionary hash_{dictionary:08X} is in a clip folder of {}",
        row.archive.display()
    ))
}
