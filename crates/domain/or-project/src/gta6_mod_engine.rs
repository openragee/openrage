//! Shared GTA VI mod patching, row-resolution, verification, and transactional `.openrage/`
//! backup/restore engine.
//!
//! Both GTA VI mod frontends — [`crate::gta6_mod`] (`mod.json` packages) and
//! [`crate::gta6_mods`] (Lenny's Mod Loader `EasyInstall` `install.xml` folders) — lower into this
//! single engine so they share one archive patcher, one SHA-256 verification path, and one
//! journaled `.openrage/` backup store and never collide on originals.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write as _};
use std::path::{Component, Path, PathBuf};

use or_io::container::rpf::gta6_archive::NameResolver;
use or_io::container::rpf::gta6_patch::{
    every_table_span, read_row_by_chunks, write_planned_copy_with, CopyRefusal, PatchReport,
};
use or_io::container::rpf::{
    open_at, BodyPatch, Gta6Entry, Gta6Mount, GtaViKeys, PatchPlan, Rpf9Header, RPF9_HEADER_SIZE,
};
use or_io::error::{Error, Result as IoResult};
use or_io::gta6::hash::name_hash64;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::gta6_mod::{InstallReport, Installed, ModError};

/// The `format` the install's state file states.
pub(crate) const STATE_FORMAT: &str = "openrage-gta6-mods";
/// The folder of the install that holds the state and the kept originals.
pub(crate) const STATE_DIR: &str = ".openrage";
const STATE_FILE: &str = "mods.json";
/// Every move an install or uninstall is about to make, written before the first and removed after
/// the state: one found at the start is from a run that did not end, and is undone first.
const JOURNAL_FILE: &str = "journal.json";
const ORIGINALS: &str = "originals";
/// The new copy of an archive, written beside it before it is moved into place.
pub(crate) const NEW_SUFFIX: &str = ".openrage-new";
/// What `write_planned_copy_with` writes the new copy under until it is proven.
pub(crate) const PARTIAL_SUFFIX: &str = ".openrage-new.partial";
/// A patched copy moved aside while its successor or its original goes in place.
pub(crate) const OLD_SUFFIX: &str = ".openrage-old";
/// The legacy sidecar suffix earlier versions of `openrage-cli mod apply` kept originals under.
pub(crate) const LEGACY_BACKUP_SUFFIX: &str = ".orp";
/// The bytes of each file compared at a time.
const BLOCK: usize = 1 << 20;
/// The most folders a walk of a build reads, as `or-title`'s install walk holds itself to.
const MOST_FOLDERS: usize = 100_000;
/// The platform letter a PlayStation 5 header states at 0x19.
const PS5_LETTER: u8 = b'p';

pub(crate) fn io_at(path: &Path) -> impl FnOnce(std::io::Error) -> ModError + '_ {
    move |source| ModError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Whether `path` is relative, spelled with forward slashes, and has no part that leaves its root.
pub(crate) fn relative_inside(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\\')
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

pub(crate) fn archive_key(archive: &str) -> String {
    archive.to_lowercase()
}

/// A row part's name64 hash: a `hash_` and 16 hex digits as it states, else the hash of the name.
pub(crate) fn part_hash(part: &str) -> u64 {
    part.strip_prefix("hash_")
        .filter(|hex| hex.len() == 16)
        .and_then(|hex| u64::from_str_radix(hex, 16).ok())
        .unwrap_or_else(|| name_hash64(part.as_bytes()))
}

pub(crate) fn row_key(row: &[String]) -> Vec<u64> {
    row.iter().map(|part| part_hash(part)).collect()
}

pub(crate) fn row_text(row: &[String]) -> String {
    row.join("/")
}

pub(crate) fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

pub(crate) fn state_path(install: &Path) -> PathBuf {
    install.join(STATE_DIR).join(STATE_FILE)
}

pub(crate) fn journal_path(install: &Path) -> PathBuf {
    install.join(STATE_DIR).join(JOURNAL_FILE)
}

pub(crate) fn kept_path(install: &Path, archive: &str) -> PathBuf {
    install.join(STATE_DIR).join(ORIGINALS).join(archive)
}

/// Whether the archive at `path` states the PlayStation 5 platform letter at 0x19.
pub(crate) fn is_ps5_archive(path: &Path) -> bool {
    File::open(path)
        .and_then(|mut file| {
            let mut header = [0u8; 0x40];
            file.read_exact(&mut header).map(|()| header[0x19])
        })
        .is_ok_and(|letter| letter == PS5_LETTER)
}

/// The PlayStation 5 answer where a table does not open: that build's tables are enciphered and
/// the keys held do not decipher them, so a key snapshot for that build is what its rows wait on.
pub(crate) fn playstation_or(archive: &str, path: &Path, error: impl fmt::Display) -> Error {
    if is_ps5_archive(path) {
        return Error::Invalid {
            what: format!("the archive {archive} of a PlayStation 5 build"),
            why: format!(
                "its table is enciphered and the keys held do not decipher it ({error}); a key \
                 snapshot for that build is what its rows wait on"
            ),
        };
    }
    Error::Invalid {
        what: format!("the archive {archive}"),
        why: error.to_string(),
    }
}

/// The install's state: the order installed, and per archive key what was recorded of its original.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct State {
    pub format: String,
    pub order: Vec<String>,
    pub archives: BTreeMap<String, Kept>,
}

/// An archive the mods changed: its path, its original's size and table digest, and what is applied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Kept {
    pub path: String,
    pub size: u64,
    /// The SHA-256 of the original's header and top table, which a patched copy keeps.
    pub table: String,
    /// The SHA-256 of the rows and bodies the patched copy in place holds.
    pub applied: String,
    /// Where the patched rows lie in the copy put in place, as `[start, end)` file offsets.
    #[serde(default)]
    pub placed: Vec<(u64, u64)>,
    /// The SHA-256 of the copy's bytes over `placed`, which its original does not share.
    #[serde(default)]
    pub placed_digest: String,
}

/// The moves of a run in their order, and the state to put back if they are undone.
#[derive(Debug, Serialize, Deserialize)]
struct Journal {
    moves: Vec<(PathBuf, PathBuf)>,
    state: State,
}

/// Where an archive's pristine original comes from during an install or apply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OriginalSource {
    /// First time patching this archive: the original sits at `install/<path>`.
    InPlace,
    /// Already tracked in `.openrage/originals/<path>`.
    Kept,
    /// A legacy `<archive>.orp` sidecar beside `install/<path>`, migrated into
    /// `.openrage/originals/<path>` atomically as part of the journaled commit.
    LegacySidecar(PathBuf),
}

/// A patched copy to write: its archive, where its pristine original lives, its plans and bodies.
pub(crate) struct PlannedWrite {
    pub path: String,
    pub source: OriginalSource,
    pub plans: Vec<PatchPlan>,
    pub patches: Vec<(BodyPatch, String)>,
    pub size: u64,
}

/// A legacy `<archive>.orp` sidecar no enabled mod names any more, restored transactionally.
pub(crate) struct LegacyRestore {
    pub archive: String,
    pub backup: PathBuf,
}

/// Everything a transactional commit does, planned before anything is written or moved.
pub(crate) struct PreparedCommit {
    pub writes: Vec<PlannedWrite>,
    pub restores: Vec<Kept>,
    pub legacy_restores: Vec<LegacyRestore>,
    /// The state as the install found it, which the journal puts back if the moves are undone.
    pub old: State,
    pub state: State,
    pub report: InstallReport,
    pub total: u64,
    pub done: u64,
}

/// The outcome of [`commit`]: the install report and per-archive patch statistics.
pub(crate) struct CommitOutcome {
    pub report: InstallReport,
    pub patch_reports: Vec<(String, PatchReport)>,
}

/// Refused while a run that did not end has left its journal.
pub(crate) fn not_interrupted(install: &Path) -> Result<(), ModError> {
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
pub(crate) fn recover(install: &Path) -> Result<(), ModError> {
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
pub(crate) fn no_unlisted(install: &Path, state: &State) -> Result<(), ModError> {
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

pub(crate) fn read_state(install: &Path) -> Result<State, ModError> {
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

/// The packages or mods installed in `install`, in their order, and the archives they changed.
pub(crate) fn installed(install: &Path) -> Result<Installed, ModError> {
    not_interrupted(install)?;
    let state = read_state(install)?;
    Ok(Installed {
        order: state.order,
        archives: state.archives.into_values().map(|kept| kept.path).collect(),
    })
}

/// An archive's size and the SHA-256 of its header and top table.
pub(crate) fn fingerprint(path: &Path, archive: &str) -> Result<(u64, String), ModError> {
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
pub(crate) fn check_installed(install: &Path, kept: &Kept) -> Result<(), ModError> {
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

/// The SHA-256 of every row's key parts and its body's digest, in the order yielded.
pub(crate) fn applied_digest<'a>(rows: impl Iterator<Item = (&'a [u64], &'a [u8])>) -> String {
    let mut hasher = Sha256::new();
    for (key, body) in rows {
        hasher.update((key.len() as u64).to_le_bytes());
        for part in key {
            hasher.update(part.to_le_bytes());
        }
        hasher.update(Sha256::digest(body));
    }
    format!("{:x}", hasher.finalize())
}

/// The SHA-256 of `path`'s bytes over `extents`, read a block at a time.
pub(crate) fn extents_digest(path: &Path, extents: &[(u64, u64)]) -> Result<String, ModError> {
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
pub(crate) fn copy_in_place(install: &Path, kept: &Kept) -> bool {
    !kept.placed_digest.is_empty()
        && extents_digest(&install.join(&kept.path), &kept.placed)
            .is_ok_and(|digest| digest == kept.placed_digest)
}

/// Every new, partial or moved-aside copy under `install` removed, `.openrage` left out; called only
/// once no journal is left, when nothing names such a copy: a run moves one into place only after its
/// journal is written, and removes the moved-aside ones once its journal is gone.
pub(crate) fn clear_leftovers(install: &Path) {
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
pub(crate) fn no_leftovers(in_place: &Path) -> Result<(), ModError> {
    for suffix in [NEW_SUFFIX, PARTIAL_SUFFIX, OLD_SUFFIX] {
        let left = beside(in_place, suffix);
        if left.exists() {
            return Err(ModError::Leftover(left));
        }
    }
    Ok(())
}

/// Every legacy original an older in-place apply kept under [`LEGACY_BACKUP_SUFFIX`], under `root`
/// at any depth, skipping `.openrage`.
pub(crate) fn kept_legacy_originals(root: &Path) -> IoResult<Vec<PathBuf>> {
    let mut found = Vec::new();
    let state_dir = root.join(STATE_DIR);
    let mut folders = vec![root.to_path_buf()];
    let mut walked = 0usize;
    while let Some(folder) = folders.pop() {
        walked += 1;
        if walked > MOST_FOLDERS {
            return Err(Error::Invalid {
                what: format!("the build at {}", root.display()),
                why: format!("it holds more than {MOST_FOLDERS} folders"),
            });
        }
        let listed = std::fs::read_dir(&folder).map_err(|source| Error::FileReadFailed {
            path: folder.clone(),
            source,
        })?;
        for item in listed {
            let path = item
                .map_err(|source| Error::FileReadFailed {
                    path: folder.clone(),
                    source,
                })?
                .path();
            if path.is_dir() {
                if path != state_dir {
                    folders.push(path);
                }
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.ends_with(LEGACY_BACKUP_SUFFIX)
                && name
                    .strip_suffix(LEGACY_BACKUP_SUFFIX)
                    .is_some_and(|stripped| stripped.ends_with(".rpf"))
            {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// The archive a legacy kept original belongs to.
pub(crate) fn strip_legacy_backup(backup: &Path) -> PathBuf {
    let name = backup
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    backup.with_file_name(name.strip_suffix(LEGACY_BACKUP_SUFFIX).unwrap_or(name))
}

/// The base of the archive holding `row`'s leaf and the leaf's entry, each part matched by its hash.
pub(crate) fn locate_parts(
    file: &mut File,
    keys: &GtaViKeys,
    row: &[String],
) -> Result<(u64, u32), String> {
    let Some((leaf, nesting)) = row.split_last() else {
        return Err("an empty row".into());
    };
    let mut mount = Gta6Mount::open_root(file, keys).map_err(|e| e.to_string())?;
    for part in nesting {
        let entry = find_by_hash(&mount, part)?;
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
    let entry = find_by_hash(&mount, leaf)?;
    Ok((mount.base, entry.index))
}

fn find_by_hash(mount: &Gta6Mount, part: &str) -> Result<Gta6Entry, String> {
    let hash = part_hash(part);
    (mount.archive.entries.iter())
        .find(|e| e.name64 == hash)
        .cloned()
        .ok_or_else(|| format!("no entry {part}"))
}

/// The row `path` names, the mount holding it, and the `name64` hash chain along its nesting path:
/// while the rest of the path names no entry, the longest leading part of it that names a nested
/// archive is walked into, as `rpf9 patch --entry` resolves its rows. A row that is itself a nested
/// archive is refused: a patch changes the rows an archive holds, and a nested archive changed
/// whole does not fit in place.
pub(crate) fn locate_path<R: Read + Seek>(
    file: &mut R,
    path: &str,
    keys: &GtaViKeys,
    resolver: &NameResolver,
) -> IoResult<(Gta6Mount, Gta6Entry, Vec<u64>)> {
    let mut mount = Gta6Mount::open_root(file, keys)?;
    mount.archive.resolve_names(resolver);
    let mut rest = path.trim_matches(['/', '\\']);
    let mut key = Vec::new();
    loop {
        if let Some(entry) = entry_named(&mount, rest) {
            if mount.entry_begins_archive(file, &entry)? {
                return Err(Error::Invalid {
                    what: format!("the row {rest:?}"),
                    why: "it is a nested archive: give the rows it holds".into(),
                });
            }
            key.push(entry.name64);
            return Ok((mount, entry, key));
        }
        let mut step = None;
        for (at, _) in rest.rmatch_indices(['/', '\\']) {
            if let Some(entry) = entry_named(&mount, &rest[..at]) {
                if mount.entry_begins_archive(file, &entry)? {
                    step = Some((at, entry));
                    break;
                }
            }
        }
        let Some((at, nested)) = step else {
            return Err(Error::Invalid {
                what: "a mod's row".into(),
                why: format!("no entry {rest:?} in the archive"),
            });
        };
        key.push(nested.name64);
        mount = mount.open_nested(file, &nested, keys)?;
        mount.archive.resolve_names(resolver);
        rest = &rest[at + 1..];
    }
}

/// The entry `selector` names: by recovered name, by its `0x{hash}` or `hash_{hash}` form, or by
/// its decimal index, names first so a real path wins over a numeric name.
fn entry_named(mount: &Gta6Mount, selector: &str) -> Option<Gta6Entry> {
    mount
        .archive
        .entries
        .iter()
        .find(|entry| {
            entry.name.as_deref() == Some(selector)
                || selector.eq_ignore_ascii_case(&format!("0x{:016x}", entry.name64))
                || selector.eq_ignore_ascii_case(&format!("hash_{:016x}", entry.name64))
                || selector.parse::<u32>().ok() == Some(entry.index)
        })
        .cloned()
}

/// The verified result of writing a patched archive copy.
pub(crate) struct VerifiedCopy {
    pub report: PatchReport,
    pub extents: Vec<(u64, u64)>,
    pub digest: String,
}

/// Write a planned copy of `original` to `out`, verify that it is a patched copy by the rule
/// `rpf9 verify-patch` applies, and return its patch report, patched row extents, and their
/// SHA-256 digest. Removes `out` if verification fails.
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_and_verify_copy(
    original: &Path,
    out: &Path,
    keys: &GtaViKeys,
    plans: Vec<PatchPlan>,
    patches: &[(BodyPatch, String)],
    archive: &str,
    progress: (u64, u64, u64),
    tick: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<VerifiedCopy, ModError> {
    let (done, size, total) = progress;
    let report = write_planned_copy_with(original, out, keys, plans, &mut |d, _| {
        tick(done + d, total)
    })
    .map_err(|refusal| match refusal {
        CopyRefusal::Stopped { .. } => ModError::Stopped,
        CopyRefusal::Io(e) => ModError::Archive {
            archive: archive.to_owned(),
            why: e.to_string(),
        },
    })?;
    let verified = verify_copy(original, out, keys, patches, archive, &mut |d| {
        tick(done + size + d, total)
    })
    .and_then(|extents| extents_digest(out, &extents).map(|digest| (extents, digest)));
    match verified {
        Ok((extents, digest)) => Ok(VerifiedCopy {
            report,
            extents,
            digest,
        }),
        Err(e) => {
            let _ = std::fs::remove_file(out);
            Err(e)
        }
    }
}

/// Write and prove every copy, then move each into place, keeping each original under
/// `.openrage/originals/`, then commit the state through the journal.
pub(crate) fn commit(
    install: &Path,
    keys: &GtaViKeys,
    prepared: PreparedCommit,
    tick: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<CommitOutcome, ModError> {
    let PreparedCommit {
        writes,
        restores,
        legacy_restores,
        old,
        mut state,
        report,
        total,
        mut done,
    } = prepared;
    let mut temps = Vec::new();
    let mut placed = Vec::new();
    let mut patch_reports = Vec::with_capacity(writes.len());
    for write in writes {
        let in_place = install.join(&write.path);
        let original = match &write.source {
            OriginalSource::Kept => kept_path(install, &write.path),
            OriginalSource::InPlace => in_place.clone(),
            OriginalSource::LegacySidecar(backup) => backup.clone(),
        };
        let temp = beside(&in_place, NEW_SUFFIX);
        let proven = write_and_verify_copy(
            &original,
            &temp,
            keys,
            write.plans,
            &write.patches,
            &write.path,
            (done, write.size, total),
            tick,
        );
        let verified = match proven {
            Ok(verified) => {
                temps.push(temp);
                verified
            }
            Err(e) => {
                remove_all(&temps);
                return Err(e);
            }
        };
        if let Some(kept) = state.archives.get_mut(&archive_key(&write.path)) {
            kept.placed = verified.extents;
            kept.placed_digest = verified.digest;
        }
        done += 2 * write.size;
        patch_reports.push((write.path.clone(), verified.report));
        placed.push((write.path, write.source));
    }

    let moves = moves_of(install, &placed, &restores, &legacy_restores);
    apply_moves(install, &moves, &old, &state, &temps).map(|()| CommitOutcome {
        report,
        patch_reports,
    })
}

/// Move every kept original back into place and remove the mod state, returning the archive paths
/// that were restored.
pub(crate) fn uninstall_all_reporting(install: &Path) -> Result<Vec<String>, ModError> {
    recover(install)?;
    clear_leftovers(install);
    let state = read_state(install)?;
    no_unlisted(install, &state)?;
    for kept in state.archives.values() {
        check_installed(install, kept)?;
        no_leftovers(&install.join(&kept.path))?;
    }
    let restores: Vec<Kept> = state.archives.values().cloned().collect();
    if restores.is_empty() {
        prune(&install.join(STATE_DIR));
        return Ok(Vec::new());
    }
    let restored: Vec<String> = restores.iter().map(|k| k.path.clone()).collect();
    let moves = moves_of(install, &[], &restores, &[]);
    apply_moves(install, &moves, &state, &State::default(), &[])?;
    Ok(restored)
}

/// Every move of a run, in order: each new copy into place, its original to the kept folder the
/// first time (migrating a legacy `.orp` sidecar if present) or the copy before it aside, then
/// each kept original and any retired legacy `.orp` sidecar back, the copy in place aside.
fn moves_of(
    install: &Path,
    placed: &[(String, OriginalSource)],
    restores: &[Kept],
    legacy_restores: &[LegacyRestore],
) -> Vec<(PathBuf, PathBuf)> {
    let mut moves = Vec::new();
    for (path, source) in placed {
        let in_place = install.join(path);
        match source {
            OriginalSource::InPlace => {
                moves.push((in_place.clone(), kept_path(install, path)));
            }
            OriginalSource::Kept => {
                moves.push((in_place.clone(), beside(&in_place, OLD_SUFFIX)));
            }
            OriginalSource::LegacySidecar(backup) => {
                if in_place.exists() {
                    moves.push((in_place.clone(), beside(&in_place, OLD_SUFFIX)));
                }
                moves.push((backup.clone(), kept_path(install, path)));
            }
        }
        moves.push((beside(&in_place, NEW_SUFFIX), in_place));
    }
    for kept in restores {
        let in_place = install.join(&kept.path);
        moves.push((in_place.clone(), beside(&in_place, OLD_SUFFIX)));
        moves.push((kept_path(install, &kept.path), in_place));
    }
    for legacy in legacy_restores {
        let in_place = install.join(&legacy.archive);
        if in_place.exists() {
            moves.push((in_place.clone(), beside(&in_place, OLD_SUFFIX)));
        }
        moves.push((legacy.backup.clone(), in_place));
    }
    moves
}

/// The journal of `moves` written, the moves made, `state` written and the journal removed, so a
/// run that dies at any point is undone by the next; a failure here undoes the moves made.
fn apply_moves(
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
pub(crate) fn verify_copy(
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

/// Relative forward-slash path of `path` under `root`, when `path` lies inside `root`.
pub(crate) fn relative_slash(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Collect legacy `.orp` sidecars under `install` whose archives are not in `active_keys`,
/// verifying no leftover files sit beside them.
pub(crate) fn legacy_restores_for(
    install: &Path,
    active_keys: &HashSet<String>,
) -> IoResult<Vec<LegacyRestore>> {
    let mut out = Vec::new();
    for backup in kept_legacy_originals(install)? {
        let original = strip_legacy_backup(&backup);
        let Some(archive) = relative_slash(install, &original) else {
            continue;
        };
        if active_keys.contains(&archive_key(&archive)) {
            continue;
        }
        no_leftovers(&original).map_err(|e| Error::Invalid {
            what: format!("the archive {archive}"),
            why: e.to_string(),
        })?;
        out.push(LegacyRestore { archive, backup });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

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
            uninstall_all_reporting(install).expect("nothing is installed");
            assert!(!left.exists(), "{suffix}");
            assert_eq!(std::fs::read(&a).unwrap(), b"original");
            no_leftovers(&a).expect("the next install is not refused");
            assert!(!install.join(STATE_DIR).exists(), "{suffix}");
        }
    }

    #[test]
    fn a_run_that_died_at_any_move_is_put_back_by_the_next() {
        let placed = [("x64/a.rpf".to_owned(), OriginalSource::InPlace)];
        for died_after in 0..=2 {
            let root = tempfile::tempdir().unwrap();
            let install = root.path();
            let a = install.join("x64/a.rpf");
            std::fs::create_dir_all(a.parent().unwrap()).unwrap();
            std::fs::write(&a, b"original").unwrap();
            std::fs::write(beside(&a, NEW_SUFFIX), b"patched").unwrap();
            let moves = moves_of(install, &placed, &[], &[]);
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
    fn a_legacy_orp_migration_that_died_at_any_move_is_put_back_by_the_next() {
        for died_after in 0..=3 {
            let root = tempfile::tempdir().unwrap();
            let install = root.path();
            let a = install.join("x64/a.rpf");
            std::fs::create_dir_all(a.parent().unwrap()).unwrap();
            std::fs::write(&a, b"old-modded").unwrap();
            let legacy = beside(&a, LEGACY_BACKUP_SUFFIX);
            std::fs::write(&legacy, b"pristine").unwrap();
            std::fs::write(beside(&a, NEW_SUFFIX), b"new-patched").unwrap();
            let placed = [(
                "x64/a.rpf".to_owned(),
                OriginalSource::LegacySidecar(legacy.clone()),
            )];
            let moves = moves_of(install, &placed, &[], &[]);
            assert_eq!(moves.len(), 3);
            write_journal(install, &moves, &State::default()).unwrap();
            let mut made = Vec::new();
            for (from, to) in &moves[..died_after] {
                rename(from, to, &mut made).unwrap();
            }
            recover(install).expect("the journal is undone");
            assert_eq!(
                std::fs::read(&a).unwrap(),
                b"old-modded",
                "died after {died_after}"
            );
            assert_eq!(
                std::fs::read(&legacy).unwrap(),
                b"pristine",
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
}
