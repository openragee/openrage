//! A GTA VI mod package, a folder of new row bodies and its `mod.json`, and an ordered list of them
//! installed into a GTA VI install as patched copies of the archives they touch, each original kept.
//!
//! ⚠ Every archive an install puts in place is a patched copy ([`PATCHED_NOTE`]): a body that does
//! not fit its row refuses the whole install, as only a rebuilt archive could hold it, and the game
//! refuses a rebuilt archive.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write as _};
use std::path::{Component, Path, PathBuf};

use or_io::container::rpf::gta6_patch::{
    every_table_span, plan_patch_with, read_row_by_chunks, write_planned_copy_with, CopyRefusal,
    OPTIMAL_CAP,
};
use or_io::container::rpf::{
    open_at, BodyPatch, Gta6Entry, Gta6Mount, GtaViKeys, PatchPlan, PatchRefusal, Rpf9Header,
    RPF9_HEADER_SIZE,
};
use or_io::gta6::hash::name_hash64;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The `format` a package's manifest states.
pub const MOD_FORMAT: &str = "openrage-gta6-mod";
/// The manifest's file name inside a package folder.
pub const MOD_MANIFEST: &str = "mod.json";
/// What every verb and action over mods says of what an install puts in place.
pub const PATCHED_NOTE: &str = "Every archive a mod changes is put in place as a patched copy, \
its tables byte-identical to the original's, and no check read in the game's code rejects one; no \
run of the game was made by OpenRage with them, so whether the game loads them is not known.";

/// The `format` the install's state file states.
const STATE_FORMAT: &str = "openrage-gta6-mods";
/// The folder of the install that holds the state and the kept originals.
const STATE_DIR: &str = ".openrage";
const STATE_FILE: &str = "mods.json";
/// Every move an install or uninstall is about to make, written before the first and removed after
/// the state: one found at the start is from a run that did not end, and is undone first.
const JOURNAL_FILE: &str = "journal.json";
const ORIGINALS: &str = "originals";
/// The new copy of an archive, written beside it before it is moved into place.
const NEW_SUFFIX: &str = ".openrage-new";
/// What write_planned_copy_with writes the new copy under until it is proven.
const PARTIAL_SUFFIX: &str = ".openrage-new.partial";
/// A patched copy moved aside while its successor or its original goes in place.
const OLD_SUFFIX: &str = ".openrage-old";
/// The bytes of each file compared at a time.
const BLOCK: usize = 1 << 20;

/// A mod package: who made it, and the new body of each row it changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModPackage {
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub about: String,
    pub files: Vec<ModFile>,
}

/// One row a package changes, and the file of the package holding its new inflated body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModFile {
    /// The top archive, as a path relative to the install root with forward slashes.
    pub archive: String,
    /// The row's inner path: one element per nesting level, each a name or `hash_` and 16 hex digits.
    pub row: Vec<String>,
    /// The file holding the new body, relative to the package folder.
    pub body: String,
}

/// A row two or more packages change, by the packages in their order; the last wins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub archive: String,
    pub row: Vec<String>,
    pub packages: Vec<String>,
}

impl fmt::Display for Conflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let last = self.packages.last().map_or("", String::as_str);
        write!(
            f,
            "{} in {} is changed by {}; {last}, the last in the order, wins",
            row_text(&self.row),
            self.archive,
            self.packages.join(", ")
        )
    }
}

/// What an install holds: the packages in their order, and the archives they changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Installed {
    pub order: Vec<String>,
    pub archives: Vec<String>,
}

/// What an install did, or with [`plan_install`] would do, to each archive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstallReport {
    /// Archives put in place as a new patched copy.
    pub patched: Vec<String>,
    /// Archives no package changes any more, their originals put back.
    pub restored: Vec<String>,
    /// Archives whose rows and bodies are those already in place, left as they are.
    pub unchanged: Vec<String>,
    /// The rows put in place, each counted once however many packages change it.
    pub rows: usize,
    pub conflicts: Vec<Conflict>,
}

#[derive(Debug, thiserror::Error)]
pub enum ModError {
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{}: not a mod package: {why}", path.display())]
    NotAPackage { path: PathBuf, why: String },
    #[error("two packages of the list are named {0:?}, and the order names each package once")]
    SameName(String),
    #[error(
        "{package}: {archive} has no row {row} ({why}); a patched copy changes the rows an archive \
         holds and adds none, so nothing was moved"
    )]
    NoRow {
        package: String,
        archive: String,
        row: String,
        why: String,
    },
    #[error(
        "{package}: {row} in {archive} {}: {why}; nothing was moved, and only a rebuilt archive, \
         which the game refuses, could hold it",
        fit_text(*.over)
    )]
    Unfit {
        package: String,
        archive: String,
        row: String,
        /// The bytes the shortest stream or the body runs past its row, where that is the reason.
        over: Option<u64>,
        why: String,
    },
    #[error("{archive}: {why}")]
    Archive { archive: String, why: String },
    #[error(
        "{archive} is not the archive the installed mods were made over: its size or its table \
         changed since, as a game update changes them. Nothing was moved; its original is kept at {}",
        kept.display()
    )]
    Changed { archive: String, kept: PathBuf },
    #[error("{}: a kept original the mod state does not list, so nothing was moved", .0.display())]
    Unlisted(PathBuf),
    #[error(
        "{}: left by an install that did not end, which the next install or uninstall removes. \
         Nothing was moved",
        .0.display()
    )]
    Leftover(PathBuf),
    #[error(
        "the new copy of {archive} is not a patched copy of its original ({why}), so nothing was moved"
    )]
    NotPatched { archive: String, why: String },
    #[error("{}: the mod state does not read: {why}", path.display())]
    State { path: PathBuf, why: String },
    #[error(
        "the install was stopped before anything was moved, and every file of it is as it was"
    )]
    Stopped,
    #[error(
        "{}: an install or uninstall that did not end left its journal; installing or taking every \
         package out puts its moves back first",
        .0.display()
    )]
    Interrupted(PathBuf),
    #[error(
        "{why}; putting back what had been moved failed for {}, so the game's files need verifying",
        left.join(", ")
    )]
    Undone { why: String, left: Vec<String> },
}

fn fit_text(over: Option<u64>) -> String {
    match over {
        Some(n) => format!("does not fit in place by {n} bytes"),
        None => "cannot be put in place".to_owned(),
    }
}

fn io_at(path: &Path) -> impl FnOnce(std::io::Error) -> ModError + '_ {
    move |source| ModError::Io {
        path: path.to_path_buf(),
        source,
    }
}

impl ModPackage {
    /// The package in `dir`, read from its `mod.json` and refused by name where a row or body is not one.
    pub fn read(dir: &Path) -> Result<Self, ModError> {
        let refused = |why: String| ModError::NotAPackage {
            path: dir.to_path_buf(),
            why,
        };
        let at = dir.join(MOD_MANIFEST);
        let bytes = std::fs::read(&at).map_err(io_at(&at))?;
        let value: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|e| refused(format!("{MOD_MANIFEST} is not JSON ({e})")))?;
        if value.get("format").and_then(serde_json::Value::as_str) != Some(MOD_FORMAT) {
            return Err(refused(format!(
                "{MOD_MANIFEST} does not state the format {MOD_FORMAT:?}"
            )));
        }
        let package: Self =
            serde_json::from_value(value).map_err(|e| refused(format!("{MOD_MANIFEST}: {e}")))?;
        package.check(dir).map_err(refused)?;
        Ok(package)
    }

    /// Write the package's `mod.json` into `dir`, made if it does not exist; the bodies are the caller's.
    pub fn write(&self, dir: &Path) -> Result<(), ModError> {
        let refused = |why: String| ModError::NotAPackage {
            path: dir.to_path_buf(),
            why,
        };
        std::fs::create_dir_all(dir).map_err(io_at(dir))?;
        let mut value = serde_json::to_value(self).map_err(|e| refused(e.to_string()))?;
        if let serde_json::Value::Object(map) = &mut value {
            map.insert("format".to_owned(), serde_json::Value::from(MOD_FORMAT));
        }
        let mut text = serde_json::to_string_pretty(&value).map_err(|e| refused(e.to_string()))?;
        text.push('\n');
        let at = dir.join(MOD_MANIFEST);
        std::fs::write(&at, text).map_err(io_at(&at))
    }

    fn check(&self, dir: &Path) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("it has no name".into());
        }
        if self.files.is_empty() {
            return Err("it changes no row".into());
        }
        let mut seen = BTreeSet::new();
        for file in &self.files {
            let first = file.archive.split('/').next();
            if !relative_inside(&file.archive)
                || first.is_some_and(|f| f.eq_ignore_ascii_case(STATE_DIR))
            {
                return Err(format!(
                    "{:?}: an archive is named by its path relative to the install, with forward \
                     slashes, inside it",
                    file.archive
                ));
            }
            if file.row.is_empty() || file.row.iter().any(String::is_empty) {
                return Err(format!(
                    "{}: a row names one part per nesting level, none of them empty",
                    file.archive
                ));
            }
            if !relative_inside(&file.body) {
                return Err(format!(
                    "{:?}: a body is named by its path relative to the package, with forward \
                     slashes, inside it",
                    file.body
                ));
            }
            if !dir.join(&file.body).is_file() {
                return Err(format!("{}: no such file in the package", file.body));
            }
            if !seen.insert((archive_key(&file.archive), row_key(&file.row))) {
                return Err(format!(
                    "{} in {} is listed twice",
                    row_text(&file.row),
                    file.archive
                ));
            }
        }
        Ok(())
    }
}

/// Whether `path` is relative, spelled with forward slashes, and has no part that leaves its root.
fn relative_inside(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\\')
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

fn archive_key(archive: &str) -> String {
    archive.to_lowercase()
}

/// A row part's name64 hash: a `hash_` and 16 hex digits as it states, else the hash of the name.
fn part_hash(part: &str) -> u64 {
    part.strip_prefix("hash_")
        .filter(|hex| hex.len() == 16)
        .and_then(|hex| u64::from_str_radix(hex, 16).ok())
        .unwrap_or_else(|| name_hash64(part.as_bytes()))
}

fn row_key(row: &[String]) -> Vec<u64> {
    row.iter().map(|part| part_hash(part)).collect()
}

fn row_text(row: &[String]) -> String {
    row.join("/")
}

/// Every row two or more of `packages` change, in the order first met, with the packages that change it.
pub fn conflicts(packages: &[ModPackage]) -> Vec<Conflict> {
    let mut index: BTreeMap<(String, Vec<u64>), usize> = BTreeMap::new();
    let mut found: Vec<Conflict> = Vec::new();
    for package in packages {
        for file in &package.files {
            let key = (archive_key(&file.archive), row_key(&file.row));
            let at = *index.entry(key).or_insert_with(|| {
                found.push(Conflict {
                    archive: file.archive.clone(),
                    row: file.row.clone(),
                    packages: Vec::new(),
                });
                found.len() - 1
            });
            let names = &mut found[at].packages;
            if names.last() != Some(&package.name) {
                names.push(package.name.clone());
            }
        }
    }
    found.retain(|c| c.packages.len() > 1);
    found
}

/// The install's state: the order installed, and per archive key what was recorded of its original.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct State {
    format: String,
    order: Vec<String>,
    archives: BTreeMap<String, Kept>,
}

/// An archive the mods changed: its path, its original's size and table digest, and what is applied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    path: String,
    size: u64,
    /// The SHA-256 of the original's header and top table, which a patched copy keeps.
    table: String,
    /// The SHA-256 of the rows and bodies the patched copy in place holds.
    applied: String,
    /// Where the patched rows lie in the copy put in place, as `[start, end)` file offsets.
    #[serde(default)]
    placed: Vec<(u64, u64)>,
    /// The SHA-256 of the copy's bytes over `placed`, which its original does not share.
    #[serde(default)]
    placed_digest: String,
}

/// The moves of a run in their order, and the state to put back if they are undone.
#[derive(Debug, Serialize, Deserialize)]
struct Journal {
    moves: Vec<(PathBuf, PathBuf)>,
    state: State,
}

fn state_path(install: &Path) -> PathBuf {
    install.join(STATE_DIR).join(STATE_FILE)
}

fn journal_path(install: &Path) -> PathBuf {
    install.join(STATE_DIR).join(JOURNAL_FILE)
}

/// Refused while a run that did not end has left its journal.
fn not_interrupted(install: &Path) -> Result<(), ModError> {
    let at = journal_path(install);
    match at.exists() {
        true => Err(ModError::Interrupted(at)),
        false => Ok(()),
    }
}

/// The journal written and synced through a file beside it, before the first move it lists.
fn write_journal(
    install: &Path,
    moves: &[(PathBuf, PathBuf)],
    state: &State,
) -> Result<(), ModError> {
    let at = journal_path(install);
    let dir = install.join(STATE_DIR);
    std::fs::create_dir_all(&dir).map_err(io_at(&dir))?;
    let journal = Journal {
        moves: moves.to_vec(),
        state: state.clone(),
    };
    let text = serde_json::to_vec_pretty(&journal).map_err(|e| ModError::State {
        path: at.clone(),
        why: e.to_string(),
    })?;
    let partial = beside(&at, ".partial");
    let mut file = File::create(&partial).map_err(io_at(&partial))?;
    file.write_all(&text)
        .and_then(|()| file.sync_all())
        .map_err(io_at(&partial))?;
    drop(file);
    std::fs::rename(&partial, &at).map_err(io_at(&at))
}

/// A journal left by a run that did not end undone: its moves put back, last first, the new copies
/// it moved removed and the state it held written again, so the folder is as it was before that run.
fn recover(install: &Path) -> Result<(), ModError> {
    let at = journal_path(install);
    let bytes = match std::fs::read(&at) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io_at(&at)(e)),
    };
    let journal: Journal = serde_json::from_slice(&bytes).map_err(|e| ModError::State {
        path: at.clone(),
        why: e.to_string(),
    })?;
    let left = undo(&journal.moves);
    if !left.is_empty() {
        return Err(ModError::Undone {
            why: "an install or uninstall that did not end is being put back".to_owned(),
            left,
        });
    }
    for (from, _) in &journal.moves {
        if from.as_os_str().to_string_lossy().ends_with(NEW_SUFFIX) {
            let _ = std::fs::remove_file(from);
        }
    }
    write_state(install, &journal.state)?;
    std::fs::remove_file(&at).map_err(io_at(&at))?;
    prune(&install.join(STATE_DIR));
    Ok(())
}

/// Refused where the kept folder holds a file the state does not list.
fn no_unlisted(install: &Path, state: &State) -> Result<(), ModError> {
    let root = install.join(STATE_DIR).join(ORIGINALS);
    let mut folders = vec![root.clone()];
    while let Some(folder) = folders.pop() {
        let list = match std::fs::read_dir(&folder) {
            Ok(list) => list,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(io_at(&folder)(e)),
        };
        for item in list {
            let item = item.map_err(io_at(&folder))?;
            let path = item.path();
            if item.file_type().map_err(io_at(&path))?.is_dir() {
                folders.push(path);
                continue;
            }
            let relative = path.strip_prefix(&root).map(|p| {
                (p.components())
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/")
            });
            if !relative.is_ok_and(|r| state.archives.contains_key(&archive_key(&r))) {
                return Err(ModError::Unlisted(path));
            }
        }
    }
    Ok(())
}

fn kept_path(install: &Path, archive: &str) -> PathBuf {
    install.join(STATE_DIR).join(ORIGINALS).join(archive)
}

fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn read_state(install: &Path) -> Result<State, ModError> {
    let at = state_path(install);
    let bytes = match std::fs::read(&at) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(State::default()),
        Err(e) => return Err(io_at(&at)(e)),
    };
    let refused = |why: String| ModError::State {
        path: at.clone(),
        why,
    };
    let state: State = serde_json::from_slice(&bytes).map_err(|e| refused(e.to_string()))?;
    if state.format != STATE_FORMAT {
        return Err(refused(format!(
            "it does not state the format {STATE_FORMAT:?}"
        )));
    }
    Ok(state)
}

/// The packages installed in `install`, in their order, and the archives they changed.
pub fn installed(install: &Path) -> Result<Installed, ModError> {
    not_interrupted(install)?;
    let state = read_state(install)?;
    Ok(Installed {
        order: state.order,
        archives: state.archives.into_values().map(|kept| kept.path).collect(),
    })
}

/// An archive's size and the SHA-256 of its header and top table.
fn fingerprint(path: &Path, archive: &str) -> Result<(u64, String), ModError> {
    let failed = |why: String| ModError::Archive {
        archive: archive.to_owned(),
        why,
    };
    let mut file = File::open(path).map_err(io_at(path))?;
    let size = file.metadata().map_err(io_at(path))?.len();
    let mut head = [0u8; RPF9_HEADER_SIZE];
    file.read_exact(&mut head).map_err(io_at(path))?;
    let header = Rpf9Header::parse(&head).map_err(|e| failed(e.to_string()))?;
    let end = u64::from(header.toc_end);
    if !(RPF9_HEADER_SIZE as u64..=size).contains(&end) {
        return Err(failed(format!(
            "its header states a table ending at {end:#x}, outside its {size} bytes"
        )));
    }
    let mut table = vec![0u8; end as usize];
    file.seek(SeekFrom::Start(0)).map_err(io_at(path))?;
    file.read_exact(&mut table).map_err(io_at(path))?;
    Ok((size, format!("{:x}", Sha256::digest(table))))
}

/// Refused unless the archive in place and its kept original are both the one `kept` recorded.
fn check_installed(install: &Path, kept: &Kept) -> Result<(), ModError> {
    let original = kept_path(install, &kept.path);
    if !original.is_file() {
        return Err(ModError::Archive {
            archive: kept.path.clone(),
            why: format!(
                "its kept original {} is missing, so it cannot be restored; nothing was moved",
                original.display()
            ),
        });
    }
    let recorded = (kept.size, kept.table.clone());
    if fingerprint(&original, &kept.path)? != recorded {
        return Err(ModError::Archive {
            archive: kept.path.clone(),
            why: format!(
                "its kept original {} is not the one the mod state recorded; nothing was moved",
                original.display()
            ),
        });
    }
    match fingerprint(&install.join(&kept.path), &kept.path) {
        Ok(now) if now == recorded => Ok(()),
        Ok(_) => Err(ModError::Changed {
            archive: kept.path.clone(),
            kept: original,
        }),
        Err(e) => Err(e),
    }
}

/// The SHA-256 of `path`'s bytes over `extents`, read a block at a time.
fn extents_digest(path: &Path, extents: &[(u64, u64)]) -> Result<String, ModError> {
    let mut file = File::open(path).map_err(io_at(path))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; BLOCK];
    for &(a, b) in extents {
        file.seek(SeekFrom::Start(a)).map_err(io_at(path))?;
        let mut left = b.saturating_sub(a);
        while left > 0 {
            let n = left.min(BLOCK as u64) as usize;
            file.read_exact(&mut buf[..n]).map_err(io_at(path))?;
            hasher.update(&buf[..n]);
            left -= n as u64;
        }
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Whether the archive in place is still the patched copy `kept` recorded, not its original put back.
fn copy_in_place(install: &Path, kept: &Kept) -> bool {
    !kept.placed_digest.is_empty()
        && extents_digest(&install.join(&kept.path), &kept.placed)
            .is_ok_and(|digest| digest == kept.placed_digest)
}

/// Every new, partial or moved-aside copy under `install` removed, `.openrage` left out; called only
/// once no journal is left, when nothing names such a copy: a run moves one into place only after its
/// journal is written, and removes the moved-aside ones once its journal is gone.
fn clear_leftovers(install: &Path) {
    let _ = std::fs::remove_file(beside(&journal_path(install), ".partial"));
    let state_dir = install.join(STATE_DIR);
    let mut folders = vec![install.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(list) = std::fs::read_dir(&folder) else {
            continue;
        };
        for item in list.flatten() {
            let path = item.path();
            if item.file_type().is_ok_and(|t| t.is_dir()) {
                if path != state_dir {
                    folders.push(path);
                }
                continue;
            }
            let name = item.file_name().to_string_lossy().into_owned();
            if [NEW_SUFFIX, PARTIAL_SUFFIX, OLD_SUFFIX]
                .iter()
                .any(|suffix| name.ends_with(suffix))
            {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

/// Refused where a file an earlier install that did not end may have left lies beside `in_place`.
fn no_leftovers(in_place: &Path) -> Result<(), ModError> {
    for suffix in [NEW_SUFFIX, PARTIAL_SUFFIX, OLD_SUFFIX] {
        let left = beside(in_place, suffix);
        if left.exists() {
            return Err(ModError::Leftover(left));
        }
    }
    Ok(())
}

/// A row as the ordered list leaves it: the package that wins it, its parts and its new body.
struct Row {
    package: String,
    row: Vec<String>,
    body: Vec<u8>,
}

/// A patched copy to write: its archive, whether its original is the kept one, its plans and bodies.
struct Write {
    path: String,
    from_kept: bool,
    plans: Vec<PatchPlan>,
    patches: Vec<(BodyPatch, String)>,
    size: u64,
}

/// Everything an install does, planned before anything is written.
struct Prepared {
    writes: Vec<Write>,
    restores: Vec<Kept>,
    /// The state as the install found it, which the journal puts back if the moves are undone.
    old: State,
    state: State,
    report: InstallReport,
    total: u64,
    done: u64,
}

/// What [`install`] would do with `packages`, every body planned against its row and nothing written.
pub fn plan_install(
    install: &Path,
    keys: &GtaViKeys,
    packages: &[(PathBuf, ModPackage)],
    tick: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<InstallReport, ModError> {
    prepare(install, keys, packages, tick).map(|prepared| prepared.report)
}

/// Bring `install` to exactly the ordered list `packages`, the last winning a conflict; a stop or a refusal moves nothing.
pub fn install(
    install: &Path,
    keys: &GtaViKeys,
    packages: &[(PathBuf, ModPackage)],
    tick: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<InstallReport, ModError> {
    recover(install)?;
    clear_leftovers(install);
    let prepared = prepare(install, keys, packages, tick)?;
    commit(install, keys, prepared, tick)
}

/// Move every kept original back into place and remove the mod state.
pub fn uninstall_all(install: &Path) -> Result<(), ModError> {
    recover(install)?;
    clear_leftovers(install);
    let state = read_state(install)?;
    no_unlisted(install, &state)?;
    for kept in state.archives.values() {
        check_installed(install, kept)?;
        no_leftovers(&install.join(&kept.path))?;
    }
    let restores: Vec<Kept> = state.archives.values().cloned().collect();
    let moves = moves_of(install, &[], &restores);
    apply(install, &moves, &state, &State::default(), &[])
}

fn prepare(
    install: &Path,
    keys: &GtaViKeys,
    packages: &[(PathBuf, ModPackage)],
    tick: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<Prepared, ModError> {
    let mut names = BTreeSet::new();
    for (dir, package) in packages {
        if !names.insert(package.name.as_str()) {
            return Err(ModError::SameName(package.name.clone()));
        }
        package.check(dir).map_err(|why| ModError::NotAPackage {
            path: dir.clone(),
            why,
        })?;
    }
    not_interrupted(install)?;
    let old = read_state(install)?;
    no_unlisted(install, &old)?;
    for kept in old.archives.values() {
        check_installed(install, kept)?;
    }

    // The last package to change a row wins it.
    let mut targets: BTreeMap<String, (String, BTreeMap<Vec<u64>, Row>)> = BTreeMap::new();
    for (dir, package) in packages {
        for file in &package.files {
            let at = dir.join(&file.body);
            let body = std::fs::read(&at).map_err(io_at(&at))?;
            let (_, rows) = targets
                .entry(archive_key(&file.archive))
                .or_insert_with(|| (file.archive.clone(), BTreeMap::new()));
            let row = Row {
                package: package.name.clone(),
                row: file.row.clone(),
                body,
            };
            rows.insert(row_key(&file.row), row);
        }
    }

    let list: Vec<ModPackage> = packages.iter().map(|(_, p)| p.clone()).collect();
    let mut report = InstallReport {
        conflicts: conflicts(&list),
        ..InstallReport::default()
    };
    let mut state = State {
        format: STATE_FORMAT.to_owned(),
        order: packages.iter().map(|(_, p)| p.name.clone()).collect(),
        archives: BTreeMap::new(),
    };
    let mut todo = Vec::new();
    for (key, (path, rows)) in targets {
        report.rows += rows.len();
        let applied = applied_digest(&rows);
        let previous = old.archives.get(&key);
        let unchanged =
            previous.filter(|prev| prev.applied == applied && copy_in_place(install, prev));
        if let Some(prev) = unchanged {
            report.unchanged.push(prev.path.clone());
            state.archives.insert(key, prev.clone());
            continue;
        }
        // An archive installed before keeps the spelling its kept original is stored under.
        let path = previous.map_or(path, |prev| prev.path.clone());
        let in_place = install.join(&path);
        no_leftovers(&in_place)?;
        let kept = match previous {
            Some(prev) => Kept {
                applied,
                ..prev.clone()
            },
            None => {
                let at = kept_path(install, &path);
                if at.exists() {
                    return Err(ModError::Unlisted(at));
                }
                let (size, table) = fingerprint(&in_place, &path)?;
                Kept {
                    path: path.clone(),
                    size,
                    table,
                    applied,
                    placed: Vec::new(),
                    placed_digest: String::new(),
                }
            }
        };
        todo.push((previous.is_some(), kept.size, path.clone(), rows));
        report.patched.push(path);
        state.archives.insert(key, kept);
    }
    let mut restores = Vec::new();
    for (key, prev) in &old.archives {
        if !state.archives.contains_key(key) {
            no_leftovers(&install.join(&prev.path))?;
            report.restored.push(prev.path.clone());
            restores.push(prev.clone());
        }
    }

    let bodies: u64 = (todo.iter())
        .flat_map(|(_, _, _, rows)| rows.values())
        .map(|row| row.body.len() as u64)
        .sum();
    let total = bodies + 2 * todo.iter().map(|(_, size, _, _)| size).sum::<u64>();
    let mut done = 0u64;
    let mut writes = Vec::with_capacity(todo.len());
    for (from_kept, size, path, rows) in todo {
        let original = match from_kept {
            true => kept_path(install, &path),
            false => install.join(&path),
        };
        let mut file = File::open(&original).map_err(io_at(&original))?;
        let (mut plans, mut patches) = (Vec::new(), Vec::new());
        for row in rows.into_values() {
            let text = row_text(&row.row);
            let (base, entry) =
                locate(&mut file, keys, &row.row).map_err(|why| ModError::NoRow {
                    package: row.package.clone(),
                    archive: path.clone(),
                    row: text.clone(),
                    why,
                })?;
            let patch = BodyPatch {
                base,
                entry,
                body: row.body,
            };
            let at = done;
            let planned = plan_patch_with(&mut file, keys, &patch, OPTIMAL_CAP, &mut |d, _| {
                tick(at + d, total)
            });
            match planned {
                Ok(plan) => plans.push(plan),
                Err(PatchRefusal::Stopped { .. }) => return Err(ModError::Stopped),
                Err(refusal) => {
                    return Err(ModError::Unfit {
                        package: row.package,
                        archive: path,
                        row: text,
                        over: over(&refusal),
                        why: refusal.to_string(),
                    })
                }
            }
            done += patch.body.len() as u64;
            patches.push((patch, text));
        }
        writes.push(Write {
            path,
            from_kept,
            plans,
            patches,
            size,
        });
    }
    Ok(Prepared {
        writes,
        restores,
        old,
        state,
        report,
        total,
        done,
    })
}

/// The bytes the shortest stream, or the body itself, runs past its row, where that is the refusal.
fn over(refusal: &PatchRefusal) -> Option<u64> {
    match refusal {
        PatchRefusal::ChunkDoesNotFit {
            deflated,
            optimal,
            ceiling,
            ..
        } => Some((*deflated).min(*optimal).saturating_sub(*ceiling as usize) as u64),
        PatchRefusal::Length { got, want, .. } if got > want => Some(got - want),
        _ => None,
    }
}

/// The SHA-256 of every row's parts and its body's digest, in row order.
fn applied_digest(rows: &BTreeMap<Vec<u64>, Row>) -> String {
    let mut hasher = Sha256::new();
    for (key, row) in rows {
        hasher.update((key.len() as u64).to_le_bytes());
        for part in key {
            hasher.update(part.to_le_bytes());
        }
        hasher.update(Sha256::digest(&row.body));
    }
    format!("{:x}", hasher.finalize())
}

/// The base of the archive holding `row`'s leaf and the leaf's entry, each part matched by its hash.
fn locate(file: &mut File, keys: &GtaViKeys, row: &[String]) -> Result<(u64, u32), String> {
    let Some((leaf, nesting)) = row.split_last() else {
        return Err("an empty row".into());
    };
    let mut mount = Gta6Mount::open_root(file, keys).map_err(|e| e.to_string())?;
    for part in nesting {
        let entry = find(&mount, part)?;
        if !mount
            .entry_begins_archive(file, &entry)
            .map_err(|e| e.to_string())?
        {
            return Err(format!("{part} is a row, not a nested archive"));
        }
        mount = mount
            .open_nested(file, &entry, keys)
            .map_err(|e| e.to_string())?;
    }
    let entry = find(&mount, leaf)?;
    Ok((mount.base, entry.index))
}

fn find(mount: &Gta6Mount, part: &str) -> Result<Gta6Entry, String> {
    let hash = part_hash(part);
    (mount.archive.entries.iter())
        .find(|e| e.name64 == hash)
        .cloned()
        .ok_or_else(|| format!("no entry {part}"))
}

/// Write and prove every copy, then move each into place, the original kept, then the state.
fn commit(
    install: &Path,
    keys: &GtaViKeys,
    prepared: Prepared,
    tick: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<InstallReport, ModError> {
    let Prepared {
        writes,
        restores,
        old,
        mut state,
        report,
        total,
        mut done,
    } = prepared;
    let mut temps = Vec::new();
    let mut placed = Vec::new();
    for write in writes {
        let in_place = install.join(&write.path);
        let original = match write.from_kept {
            true => kept_path(install, &write.path),
            false => in_place.clone(),
        };
        let temp = beside(&in_place, NEW_SUFFIX);
        let at = done;
        let written = write_planned_copy_with(&original, &temp, keys, write.plans, &mut |d, _| {
            tick(at + d, total)
        })
        .map_err(|refusal| match refusal {
            CopyRefusal::Stopped { .. } => ModError::Stopped,
            CopyRefusal::Io(e) => ModError::Archive {
                archive: write.path.clone(),
                why: e.to_string(),
            },
        });
        if temp.exists() {
            temps.push(temp.clone());
        }
        let at = done + write.size;
        let proven = written
            .and_then(|_| {
                verify_copy(
                    &original,
                    &temp,
                    keys,
                    &write.patches,
                    &write.path,
                    &mut |d| tick(at + d, total),
                )
            })
            .and_then(|extents| extents_digest(&temp, &extents).map(|digest| (extents, digest)));
        let (extents, digest) = match proven {
            Ok(proven) => proven,
            Err(e) => {
                remove_all(&temps);
                return Err(e);
            }
        };
        if let Some(kept) = state.archives.get_mut(&archive_key(&write.path)) {
            kept.placed = extents;
            kept.placed_digest = digest;
        }
        done += 2 * write.size;
        placed.push((write.path, write.from_kept));
    }

    let moves = moves_of(install, &placed, &restores);
    apply(install, &moves, &old, &state, &temps).map(|()| report)
}

/// Every move of a run, in order: each new copy into place, its original to the kept folder the first
/// time or the copy before it aside, then each kept original back, the copy in place aside.
fn moves_of(
    install: &Path,
    placed: &[(String, bool)],
    restores: &[Kept],
) -> Vec<(PathBuf, PathBuf)> {
    let mut moves = Vec::new();
    for (path, from_kept) in placed {
        let in_place = install.join(path);
        let aside = match from_kept {
            true => beside(&in_place, OLD_SUFFIX),
            false => kept_path(install, path),
        };
        moves.push((in_place.clone(), aside));
        moves.push((beside(&in_place, NEW_SUFFIX), in_place));
    }
    for kept in restores {
        let in_place = install.join(&kept.path);
        moves.push((in_place.clone(), beside(&in_place, OLD_SUFFIX)));
        moves.push((kept_path(install, &kept.path), in_place));
    }
    moves
}

/// The journal of `moves` written, the moves made, `state` written and the journal removed, so a
/// run that dies at any point is undone by the next; a failure here undoes the moves made.
fn apply(
    install: &Path,
    moves: &[(PathBuf, PathBuf)],
    old: &State,
    state: &State,
    temps: &[PathBuf],
) -> Result<(), ModError> {
    if let Err(e) = write_journal(install, moves, old) {
        remove_all(temps);
        let _ = std::fs::remove_file(journal_path(install));
        prune(&install.join(STATE_DIR));
        return Err(e);
    }
    let mut made = Vec::new();
    let moved = (moves.iter())
        .try_for_each(|(from, to)| rename(from, to, &mut made))
        .and_then(|()| write_state(install, state));
    let olds: Vec<PathBuf> = (moves.iter())
        .map(|(_, to)| to.clone())
        .filter(|to| to.as_os_str().to_string_lossy().ends_with(OLD_SUFFIX))
        .collect();
    finish(install, moved, &made, &olds, temps)
}

/// On success the journal and then the moved-aside copies are removed; on failure every move is
/// undone, the new copies removed, and the journal kept only while a move could not be put back.
fn finish(
    install: &Path,
    moved: Result<(), ModError>,
    made: &[(PathBuf, PathBuf)],
    olds: &[PathBuf],
    temps: &[PathBuf],
) -> Result<(), ModError> {
    let journal = journal_path(install);
    let result = match moved {
        // The journal goes before the copies moved aside: undoing it after they are gone would
        // leave an archive missing.
        Ok(()) => std::fs::remove_file(&journal)
            .map_err(io_at(&journal))
            .map(|()| remove_all(olds)),
        Err(e) => {
            let left = undo(made);
            remove_all(temps);
            match left.is_empty() {
                true => {
                    let _ = std::fs::remove_file(&journal);
                    Err(e)
                }
                false => Err(ModError::Undone {
                    why: e.to_string(),
                    left,
                }),
            }
        }
    };
    prune(&install.join(STATE_DIR));
    result
}

fn remove_all(paths: &[PathBuf]) {
    for path in paths {
        let _ = std::fs::remove_file(path);
    }
}

fn rename(from: &Path, to: &Path, made: &mut Vec<(PathBuf, PathBuf)>) -> Result<(), ModError> {
    if to.exists() {
        return Err(ModError::Leftover(to.to_path_buf()));
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(io_at(parent))?;
    }
    std::fs::rename(from, to).map_err(io_at(from))?;
    made.push((from.to_path_buf(), to.to_path_buf()));
    Ok(())
}

/// Every move of `moves` reversed, last first, where it shows as made: its target there and its
/// source gone. A move whose source is there was not made, or cannot be put back without writing
/// over a file, so it is left. The paths a rename back failed for.
fn undo(moves: &[(PathBuf, PathBuf)]) -> Vec<String> {
    let mut left = Vec::new();
    for (from, to) in moves.iter().rev() {
        if to.exists() && !from.exists() && std::fs::rename(to, from).is_err() {
            left.push(from.display().to_string());
        }
    }
    left
}

/// The state written through a file beside it, or removed when no archive is changed any more.
fn write_state(install: &Path, state: &State) -> Result<(), ModError> {
    let at = state_path(install);
    if state.archives.is_empty() {
        return match std::fs::remove_file(&at) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io_at(&at)(e)),
            _ => Ok(()),
        };
    }
    let dir = install.join(STATE_DIR);
    std::fs::create_dir_all(&dir).map_err(io_at(&dir))?;
    let mut text = serde_json::to_string_pretty(state).map_err(|e| ModError::State {
        path: at.clone(),
        why: e.to_string(),
    })?;
    text.push('\n');
    let partial = beside(&at, ".partial");
    std::fs::write(&partial, text).map_err(io_at(&partial))?;
    std::fs::rename(&partial, &at).map_err(io_at(&at))
}

/// Every empty folder under `dir`, and `dir` itself once empty, removed; a folder holding a file stays.
fn prune(dir: &Path) {
    if let Ok(list) = std::fs::read_dir(dir) {
        for item in list.flatten() {
            if item.file_type().is_ok_and(|t| t.is_dir()) {
                prune(&item.path());
            }
        }
    }
    let _ = std::fs::remove_dir(dir);
}

/// Refused unless `copy` is a patched copy of `original` by the rule `rpf9 verify-patch` applies: the
/// same length, every table span of every archive byte-identical, every differing byte inside a row
/// put in place, and each such row reading back through its table as the body put in it. The extents
/// of those rows in the file.
fn verify_copy(
    original: &Path,
    copy: &Path,
    keys: &GtaViKeys,
    patches: &[(BodyPatch, String)],
    archive: &str,
    tick: &mut dyn FnMut(u64) -> bool,
) -> Result<Vec<(u64, u64)>, ModError> {
    let not = |why: String| ModError::NotPatched {
        archive: archive.to_owned(),
        why,
    };
    let mut src = File::open(original).map_err(io_at(original))?;
    let mut cpy = File::open(copy).map_err(io_at(copy))?;
    let len = src.metadata().map_err(io_at(original))?.len();
    let copy_len = cpy.metadata().map_err(io_at(copy))?.len();
    if copy_len != len {
        return Err(not(format!(
            "it is {copy_len} bytes and the original {len}"
        )));
    }
    let spans = every_table_span(&mut src, keys).map_err(|e| not(e.to_string()))?;
    for &(a, b) in &spans {
        if read_at(&mut src, original, a, b - a)? != read_at(&mut cpy, copy, a, b - a)? {
            return Err(not(format!("the table span {a:#x}..{b:#x} differs")));
        }
    }
    let mut extents = Vec::with_capacity(patches.len());
    for (patch, row) in patches {
        let source = Gta6Mount {
            base: patch.base,
            archive: open_at(&mut src, patch.base, keys).map_err(|e| not(e.to_string()))?,
        };
        let entry = (source.archive.entries.get(patch.entry as usize))
            .ok_or_else(|| not(format!("{row} has no row in the original")))?;
        extents.push(extent(&source, entry).ok_or_else(|| not(format!("{row} states no extent")))?);
        let copied = Gta6Mount {
            base: patch.base,
            archive: open_at(&mut cpy, patch.base, keys).map_err(|e| not(e.to_string()))?,
        };
        let read = read_row_by_chunks(&copied, &mut cpy, keys, patch.entry)
            .map_err(|e| not(format!("{row} does not read through its table ({e})")))?;
        if read != patch.body {
            return Err(not(format!(
                "{row} does not read back as the body put in it"
            )));
        }
    }

    src.seek(SeekFrom::Start(0)).map_err(io_at(original))?;
    cpy.seek(SeekFrom::Start(0)).map_err(io_at(copy))?;
    let (mut x, mut y) = (vec![0u8; BLOCK], vec![0u8; BLOCK]);
    let mut pos = 0u64;
    while pos < len {
        let n = (len - pos).min(BLOCK as u64) as usize;
        src.read_exact(&mut x[..n]).map_err(io_at(original))?;
        cpy.read_exact(&mut y[..n]).map_err(io_at(copy))?;
        if x[..n] != y[..n] {
            for (i, (p, q)) in x[..n].iter().zip(&y[..n]).enumerate() {
                let at = pos + i as u64;
                if p != q && !extents.iter().any(|&(a, b)| (a..b).contains(&at)) {
                    return Err(not(format!(
                        "a byte at {at:#x} differs outside every row put in place"
                    )));
                }
            }
        }
        pos += n as u64;
        if !tick(pos) {
            return Err(ModError::Stopped);
        }
    }
    Ok(extents)
}

/// Where `entry`'s stored bytes lie in the file, as `[start, end)`; a 20-byte row's past its zero slot.
fn extent(mount: &Gta6Mount, entry: &Gta6Entry) -> Option<(u64, u64)> {
    let start = mount.absolute_start(entry)?;
    if let Some(n) = entry.stored {
        return Some((start, start + n));
    }
    let row = mount.archive.entry_extra(entry.index as usize)?.nested?;
    let (at, n) = row.ciphered_body_extent(start);
    Some((at, at + n))
}

fn read_at(file: &mut File, path: &Path, at: u64, len: u64) -> Result<Vec<u8>, ModError> {
    file.seek(SeekFrom::Start(at)).map_err(io_at(path))?;
    let mut buf = vec![0u8; len as usize];
    file.read_exact(&mut buf).map_err(io_at(path))?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_part_is_matched_by_its_name_or_its_hash() {
        let hash = name_hash64(b"data/body.bin");
        assert_eq!(part_hash("data/body.bin"), hash);
        assert_eq!(part_hash(&format!("hash_{hash:016x}")), hash);
        assert_eq!(part_hash("DATA/Body.bin"), hash, "the name hash folds case");
        assert_ne!(part_hash("hash_12"), 0x12, "a short hash is a name");
    }

    #[test]
    fn an_archive_or_body_outside_its_root_is_not_relative_inside() {
        assert!(relative_inside("x64/a.rpf"));
        for bad in ["", "../a.rpf", "/a.rpf", "x64\\a.rpf", "x64/../../a.rpf"] {
            assert!(!relative_inside(bad), "{bad}");
        }
    }

    #[test]
    fn a_conflict_names_every_package_in_order_and_the_last_wins() {
        let package = |name: &str, row: &str| ModPackage {
            name: name.into(),
            version: String::new(),
            author: String::new(),
            about: String::new(),
            files: vec![ModFile {
                archive: "a.rpf".into(),
                row: vec![row.into()],
                body: "b".into(),
            }],
        };
        let hashed = format!("hash_{:016x}", name_hash64(b"x.bin"));
        let found = conflicts(&[
            package("one", "x.bin"),
            package("two", "y.bin"),
            package("three", &hashed),
        ]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].packages, ["one", "three"]);
        assert_eq!(
            found[0].to_string(),
            "x.bin in a.rpf is changed by one, three; three, the last in the order, wins"
        );
    }

    #[test]
    fn a_copy_left_with_no_journal_is_removed_by_the_next_uninstall() {
        for suffix in [NEW_SUFFIX, PARTIAL_SUFFIX, OLD_SUFFIX] {
            let root = tempfile::tempdir().unwrap();
            let install = root.path();
            let a = install.join("x64/a.rpf");
            std::fs::create_dir_all(a.parent().unwrap()).unwrap();
            std::fs::write(&a, b"original").unwrap();
            let left = beside(&a, suffix);
            std::fs::write(&left, b"half a copy").unwrap();
            assert!(matches!(no_leftovers(&a), Err(ModError::Leftover(_))));
            uninstall_all(install).expect("nothing is installed");
            assert!(!left.exists(), "{suffix}");
            assert_eq!(std::fs::read(&a).unwrap(), b"original");
            no_leftovers(&a).expect("the next install is not refused");
            assert!(!install.join(STATE_DIR).exists(), "{suffix}");
        }
    }

    #[test]
    fn a_run_that_died_at_any_move_is_put_back_by_the_next() {
        let placed = [("x64/a.rpf".to_owned(), false)];
        for died_after in 0..=2 {
            let root = tempfile::tempdir().unwrap();
            let install = root.path();
            let a = install.join("x64/a.rpf");
            std::fs::create_dir_all(a.parent().unwrap()).unwrap();
            std::fs::write(&a, b"original").unwrap();
            std::fs::write(beside(&a, NEW_SUFFIX), b"patched").unwrap();
            let moves = moves_of(install, &placed, &[]);
            write_journal(install, &moves, &State::default()).unwrap();
            let mut made = Vec::new();
            for (from, to) in &moves[..died_after] {
                rename(from, to, &mut made).unwrap();
            }
            assert!(matches!(installed(install), Err(ModError::Interrupted(_))));
            recover(install).expect("the journal is undone");
            assert_eq!(
                std::fs::read(&a).unwrap(),
                b"original",
                "died after {died_after}"
            );
            assert!(!beside(&a, NEW_SUFFIX).exists());
            assert!(!install.join(STATE_DIR).exists(), "died after {died_after}");
        }
    }

    #[test]
    fn an_undo_never_writes_over_a_file() {
        let root = tempfile::tempdir().unwrap();
        let (a, old) = (root.path().join("a"), root.path().join("a.old"));
        std::fs::write(&a, b"original").unwrap();
        std::fs::write(&old, b"patched").unwrap();
        assert!(undo(&[(a.clone(), old.clone())]).is_empty());
        assert_eq!(std::fs::read(&a).unwrap(), b"original");
        assert_eq!(std::fs::read(&old).unwrap(), b"patched");
    }

    #[test]
    fn the_state_folder_is_refused_as_an_archive_whatever_its_case() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("b"), b"x").unwrap();
        let package = ModPackage {
            name: "p".into(),
            version: String::new(),
            author: String::new(),
            about: String::new(),
            files: vec![ModFile {
                archive: ".OpenRage/originals/x64/a.rpf".into(),
                row: vec!["x".into()],
                body: "b".into(),
            }],
        };
        assert!(package.check(root.path()).is_err());
    }
}
