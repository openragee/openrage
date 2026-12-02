//! GTA VI mods: a folder of mods, each an `install.xml` manifest of file replacements and the loose
//! bodies it ships, applied to a build's archives as patched copies whose tables stay byte for byte,
//! the only form of changed archive the game is known to accept. The shape follows Lenny's Mod
//! Loader's `EasyInstall`, the standard the Red Dead Redemption 2 community distributes mods in,
//! with the game path split into the archive and the row, because a GTA VI build is a folder of
//! archives and no device tree.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use or_io::container::rpf::gta6_archive::{Gta6Entry, NameResolver};
use or_io::container::rpf::gta6_mount::Gta6Mount;
use or_io::container::rpf::gta6_patch::{
    plan_patch, write_planned_copy, BodyPatch, PatchPlan, PatchRefusal, PatchReport,
};
use or_io::container::rpf::rpf9_toc::GtaViKeys;
use or_io::error::{Error, Result};
use quick_xml::escape::{partial_escape, resolve_predefined_entity};
use quick_xml::events::{BytesRef, Event};
use quick_xml::Reader;

/// The folder under a build root that a build's mods live in, as Lenny's Mod Loader's `lml` does.
pub const MODS_FOLDER: &str = "mods";
/// The manifest every mod folder holds.
pub const MANIFEST_FILE: &str = "install.xml";
/// The folder-name suffix that keeps a mod from applying.
pub const DISABLED_SUFFIX: &str = ".disabled";
/// The suffix an in-place apply keeps the archive it read from under, once: the pristine restore
/// point, never overwritten, and the source of every later apply. It is OpenRage's own, so a
/// `.bak` a person made by hand is never taken for it.
pub const BACKUP_SUFFIX: &str = ".orp";
/// The suffix of the copy an in-place apply writes beside the archive before it takes its name.
const IN_PLACE_TMP_SUFFIX: &str = ".mod-tmp";
/// The most folders a walk of a build reads, as `or-title`'s install walk holds itself to.
const MOST_FOLDERS: usize = 100_000;
/// The platform letter a PlayStation 5 header states at 0x19.
const PS5_LETTER: u8 = b'p';

/// One `FileReplacement` of a manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replacement {
    /// The archive replaced in, by its path from the build root, `/`-separated, ending `.rpf`.
    pub archive: String,
    /// The row replaced, by its path in the archive as `rpf9 patch --entry` takes it: a recovered
    /// name, a `0x…`/`hash_…` hash or a decimal index, a nested archive a part of the path.
    pub row: String,
    /// The file holding the row's new inflated body, by its path in the mod folder.
    pub file: String,
}

impl Replacement {
    /// The manifest's `GamePath`: the archive from the build root, `/`, then the row.
    pub fn game_path(&self) -> String {
        format!("{}/{}", self.archive, self.row)
    }
}

/// A mod's manifest, parsed from its `install.xml`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModManifest {
    pub name: String,
    pub author: String,
    pub version: String,
    pub replacements: Vec<Replacement>,
}

/// A mod folder under the mods folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModFolder {
    /// The folder's name as on disk, the mod's identity; the manifest's `Name` is its label.
    pub name: String,
    /// Whether the mod applies: a folder whose name ends in `.disabled` does not.
    pub enabled: bool,
    /// The folder itself, against which each replacement's `file` is read.
    pub dir: PathBuf,
    pub manifest: ModManifest,
}

/// Where applying mods writes each patched archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyTarget {
    /// A folder the patched copies are written to, each under its path from the build root.
    Folder(PathBuf),
    /// Over the build's own archives, keeping what each replaced as `<archive>.orp` once.
    InPlace,
}

/// What applying the mods of a folder did: one line per archive, and whether anything was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyReport {
    pub lines: Vec<String>,
    pub written: bool,
}

/// The mods of `dir`, one folder each holding an `install.xml`, by folder name. A folder whose name
/// ends in `.disabled` is listed and does not apply; a manifest that does not parse refuses the
/// listing by its folder, enabled or not, so a broken mod is never passed over in silence. A mods
/// folder that does not exist is no error: a build with no mods is the state every build starts in.
///
/// # Errors
///
/// Refused, naming the folder, when a manifest does not parse.
pub fn list_mods(dir: &Path) -> Result<Vec<ModFolder>> {
    let Ok(listed) = std::fs::read_dir(dir) else {
        return Ok(Vec::new());
    };
    let mut folders = Vec::new();
    for item in listed {
        let item = item.map_err(|source| Error::FileReadFailed {
            path: dir.to_path_buf(),
            source,
        })?;
        let path = item.path();
        if !path.is_dir() {
            continue;
        }
        let name = item.file_name().to_string_lossy().into_owned();
        let manifest_path = path.join(MANIFEST_FILE);
        let bytes = std::fs::read(&manifest_path).map_err(|source| Error::FileReadFailed {
            path: manifest_path.clone(),
            source,
        })?;
        let manifest = parse_manifest(&bytes).map_err(|error| Error::Invalid {
            what: format!("the mod folder {name}"),
            why: error.to_string(),
        })?;
        folders.push(ModFolder {
            enabled: !name.ends_with(DISABLED_SUFFIX),
            name,
            dir: path,
            manifest,
        });
    }
    folders.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(folders)
}

/// Parse a mod's `install.xml`: `EasyInstall`, its `Name`, `Author` and `Version`, and its
/// `Resources` of `Resource`s of `FileReplacement`s of a `GamePath` and a `FilePath`. An element
/// the shape does not name is skipped with what it holds, so a manifest of another dialect still
/// reads; a `GamePath` naming no `.rpf` archive or no row, a `FilePath` that leaves its mod
/// folder, and a manifest with no file replacement are refused.
///
/// # Errors
///
/// Refused, naming what is wrong, when the bytes are no manifest of this shape.
pub fn parse_manifest(bytes: &[u8]) -> Result<ModManifest> {
    // A Windows editor writes a byte-order mark before the XML; quick-xml does not skip one.
    let bytes = bytes
        .strip_prefix([0xEF, 0xBB, 0xBF].as_slice())
        .unwrap_or(bytes);
    let mut reader = Reader::from_reader(bytes);
    let cfg = reader.config_mut();
    // Text is trimmed when an element closes, not per event: an entity reference splits the text
    // of `Tom & Jerry` into events, and trimming each would eat the spaces around the `&`.
    cfg.trim_text(false);
    // An empty element opens and closes in one event, so one loop sees every shape.
    cfg.expand_empty_elements = true;

    let mut manifest = ModManifest::default();
    // The open elements of the shape this parser names, outermost first.
    let mut open: Vec<&'static str> = Vec::new();
    // The depth still inside an element the shape does not name, skipped whole.
    let mut unknown = 0usize;
    let (mut game_path, mut file_path) = (String::new(), String::new());
    let mut saw_root = false;
    let mut buf = Vec::new();
    loop {
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|e| manifest_bad(format!("the XML does not read: {e}")))?;
        match event {
            Event::Start(start) => {
                if unknown > 0 {
                    unknown += 1;
                } else if let Some(name) = named_slot(&open, &tag_of(&start)) {
                    saw_root |= name == "EasyInstall";
                    open.push(name);
                } else {
                    unknown = 1;
                }
            }
            Event::End(_) => {
                if unknown > 0 {
                    unknown -= 1;
                    continue;
                }
                if let Some(closed) = open.pop() {
                    match closed {
                        "FileReplacement" => {
                            manifest
                                .replacements
                                .push(replacement_of(game_path.trim(), file_path.trim())?);
                            game_path.clear();
                            file_path.clear();
                        }
                        "Name" => manifest.name = manifest.name.trim().to_owned(),
                        "Author" => manifest.author = manifest.author.trim().to_owned(),
                        "Version" => manifest.version = manifest.version.trim().to_owned(),
                        _ => {}
                    }
                }
            }
            Event::Text(text) => {
                if unknown == 0 {
                    text_into(
                        &mut manifest,
                        &mut game_path,
                        &mut file_path,
                        &open,
                        text.as_ref(),
                    );
                }
            }
            // quick-xml 0.38 splits an entity reference out of `Text` into its own event, so a
            // name holding `&` reaches the fields only if it is read here too.
            Event::GeneralRef(entity) => {
                if unknown == 0 {
                    let resolved = resolve_entity(&entity);
                    text_into(
                        &mut manifest,
                        &mut game_path,
                        &mut file_path,
                        &open,
                        resolved.as_bytes(),
                    );
                }
            }
            Event::CData(text) => {
                if unknown == 0 {
                    text_into(
                        &mut manifest,
                        &mut game_path,
                        &mut file_path,
                        &open,
                        text.as_ref(),
                    );
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !saw_root {
        return Err(manifest_bad("no EasyInstall element: not a mod manifest"));
    }
    if manifest.replacements.is_empty() {
        return Err(manifest_bad(
            "no FileReplacement: a mod replaces at least one file",
        ));
    }
    Ok(manifest)
}

/// Write a manifest in the shape [`parse_manifest`] reads.
pub fn write_manifest(manifest: &ModManifest) -> Vec<u8> {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<EasyInstall>\n");
    let field = |out: &mut String, tag: &str, value: &str| {
        if !value.is_empty() {
            let escaped = partial_escape(value);
            out.push_str(&format!("    <{tag}>{escaped}</{tag}>\n"));
        }
    };
    field(&mut out, "Name", &manifest.name);
    field(&mut out, "Author", &manifest.author);
    field(&mut out, "Version", &manifest.version);
    out.push_str("    <Resources>\n        <Resource>\n");
    for replacement in &manifest.replacements {
        let game_path = replacement.game_path();
        let file = replacement.file.clone();
        let (game_path, file) = (partial_escape(&game_path), partial_escape(&file));
        out.push_str(&format!(
            "            <FileReplacement>\n                <GamePath>{game_path}</GamePath>\n                <FilePath>{file}</FilePath>\n            </FileReplacement>\n"
        ));
    }
    out.push_str("        </Resource>\n    </Resources>\n</EasyInstall>\n");
    out.into_bytes()
}

/// Apply the enabled mods of `mods` to the build at `build_root`: every row of every mod is planned
/// against its archive before any archive is written, a row two mods name is taken by the later
/// mod, and an archive with a `.orp` beside it is read from the backup, so the copy is
/// pristine-plus-mods whatever the file itself holds. The mods folder is the state: a mod taken
/// out of it and re-applied takes its rows out of the build again.
///
/// # Errors
///
/// Refused, naming the archive, when one does not open or its copy does not write, or when an
/// in-place apply finds mod-package state under `.openrage`.
pub fn apply(
    build_root: &Path,
    mods: &[ModFolder],
    keys: &GtaViKeys,
    resolver: &NameResolver,
    target: &ApplyTarget,
) -> Result<ApplyReport> {
    if matches!(target, ApplyTarget::InPlace) && crate::gta6_mod::has_state(build_root) {
        return Err(Error::Invalid {
            what: format!("the build at {}", build_root.display()),
            why: "it holds mod-package state under .openrage; uninstall those packages before \
                  applying a mods folder in place so neither installer overwrites the other's \
                  originals"
                .into(),
        });
    }

    let enabled: Vec<&ModFolder> = mods.iter().filter(|m| m.enabled).collect();
    let mut lines = Vec::new();
    if enabled.is_empty() {
        // No early return: an in-place apply still takes out the mods no longer enabled.
        lines.push("no enabled mods".into());
    } else {
        lines.push(format!(
            "{} mod(s): {}",
            enabled.len(),
            enabled
                .iter()
                .map(|m| m.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }

    // The replacements of every mod, grouped by archive, in mod order so a later mod wins a row.
    let mut by_archive: BTreeMap<&str, Vec<(&ModFolder, &Replacement)>> = BTreeMap::new();
    for module in &enabled {
        for replacement in &module.manifest.replacements {
            by_archive
                .entry(replacement.archive.as_str())
                .or_default()
                .push((module, replacement));
        }
    }

    // Every row planned before anything is written; a refusal anywhere writes nothing.
    struct Planned {
        label: String,
        game_path: String,
        patch: BodyPatch,
        plan: std::result::Result<PatchPlan, PatchRefusal>,
    }
    let mut conflicts = Vec::new();
    let mut archives: Vec<(&str, PathBuf, PathBuf, Vec<Planned>)> = Vec::new();
    for (archive, rows) in by_archive {
        let path = build_root.join(archive);
        let backup = with_suffix(&path, BACKUP_SUFFIX);
        let source = if backup.exists() {
            backup
        } else {
            path.clone()
        };
        let mut file = File::open(&source).map_err(|why| archive_error(archive, &path, why))?;
        if let Err(error) = Gta6Mount::open_root(&mut file, keys) {
            return Err(playstation_or(archive, &path, error));
        }
        let mut planned: Vec<Planned> = Vec::new();
        for (module, replacement) in rows {
            let (mount, entry) =
                locate_row(&mut file, &replacement.row, keys, resolver).map_err(|error| {
                    Error::Invalid {
                        what: format!("the mod {}", module.name),
                        why: format!("{}: {error}", replacement.game_path()),
                    }
                })?;
            let body_path = module.dir.join(&replacement.file);
            let body = std::fs::read(&body_path).map_err(|source| Error::FileReadFailed {
                path: body_path,
                source,
            })?;
            let patch = BodyPatch {
                base: mount.base,
                entry: entry.index,
                body,
            };
            let plan = plan_patch(&mut file, keys, &patch);
            match planned
                .iter()
                .position(|row| row.patch.base == patch.base && row.patch.entry == patch.entry)
            {
                Some(at) => {
                    conflicts.push(format!(
                        "{} and {} name one row; the later mod wins",
                        planned[at].label, module.name
                    ));
                    planned[at].label = module.name.clone();
                    planned[at].game_path = replacement.game_path();
                    planned[at].patch = patch;
                    planned[at].plan = plan;
                }
                None => planned.push(Planned {
                    label: module.name.clone(),
                    game_path: replacement.game_path(),
                    patch,
                    plan,
                }),
            }
        }
        archives.push((archive, path, source, planned));
    }

    lines.extend(conflicts);
    let failures: Vec<String> = archives
        .iter()
        .flat_map(|(_, _, _, planned)| planned.iter())
        .filter_map(|row| {
            row.plan.as_ref().err().map(|refusal| {
                format!(
                    "{}: {} does not fit in place: {refusal}",
                    row.label, row.game_path
                )
            })
        })
        .collect();
    if !failures.is_empty() {
        lines.extend(failures);
        lines.push(
            "nothing was written: a row that does not fit needs a rebuilt archive, which the game \
             refuses"
                .into(),
        );
        return Ok(ApplyReport {
            lines,
            written: false,
        });
    }

    let kept: std::collections::HashSet<PathBuf> = archives
        .iter()
        .map(|(_, path, _, _)| path.clone())
        .collect();
    let mut written = false;
    for (archive, path, source, planned) in archives {
        let plans: Vec<PatchPlan> = planned
            .iter()
            .map(|row| match &row.plan {
                Ok(plan) => plan.clone(),
                // Every refusal was answered above, so this arm is the one the loop reached only
                // after; a row that planned cannot refuse here.
                Err(refusal) => unreachable!("a refused row was answered: {refusal}"),
            })
            .collect();
        let changed = plans
            .iter()
            .any(|plan| plan.chunks.iter().any(|chunk| chunk.changed));
        // A build with no backup is already in this state when nothing changes; with one, the file
        // may hold mods no longer enabled, so the pristine copy is written over it all the same.
        if !changed && source == path {
            lines.push(format!("{}: unchanged, left as it is", path.display()));
            continue;
        }
        let touched = |report: &PatchReport, path: &Path| {
            format!(
                "{}: {} row(s), {} chunk(s) changed, {} bytes written",
                path.display(),
                report.plans.len(),
                report.chunks_changed,
                report.bytes_written
            )
        };
        match target {
            ApplyTarget::Folder(dir) => {
                let out = dir.join(archive);
                if let Some(parent) = out.parent() {
                    std::fs::create_dir_all(parent).map_err(|source| Error::FileWriteFailed {
                        path: parent.to_path_buf(),
                        source,
                    })?;
                }
                let report = write_planned_copy(&source, &out, keys, plans)?;
                lines.push(touched(&report, &out));
                written = true;
            }
            ApplyTarget::InPlace => {
                let tmp = with_suffix(&path, IN_PLACE_TMP_SUFFIX);
                // A run that ended before its rename leaves the copy behind; it is written over.
                let _ = std::fs::remove_file(&tmp);
                let report = write_planned_copy(&source, &tmp, keys, plans)?;
                let backup = with_suffix(&path, BACKUP_SUFFIX);
                if backup.exists() {
                    if path.exists() {
                        std::fs::remove_file(&path).map_err(|source| Error::FileWriteFailed {
                            path: path.clone(),
                            source,
                        })?;
                    }
                } else if path.exists() {
                    std::fs::rename(&path, &backup).map_err(|source| Error::FileWriteFailed {
                        path: path.clone(),
                        source,
                    })?;
                }
                std::fs::rename(&tmp, &path).map_err(|source| Error::FileWriteFailed {
                    path: path.clone(),
                    source,
                })?;
                lines.push(format!(
                    "{}, the original kept as {}",
                    touched(&report, &path),
                    backup.display()
                ));
                written = true;
            }
        }
    }
    // An archive an in-place apply once kept an original of, whose rows no enabled mod names any
    // more, goes back to that original: the mods folder is the state, and the build follows it.
    if matches!(target, ApplyTarget::InPlace) {
        for backup in kept_originals(build_root)? {
            let original = strip_backup(&backup);
            if kept.contains(&original) {
                continue;
            }
            if original.exists() {
                std::fs::remove_file(&original).map_err(|source| Error::FileWriteFailed {
                    path: original.clone(),
                    source,
                })?;
            }
            std::fs::rename(&backup, &original).map_err(|source| Error::FileWriteFailed {
                path: original.clone(),
                source,
            })?;
            lines.push(format!(
                "{}: no mod names a row of it, restored to its original",
                original.display()
            ));
            written = true;
        }
    }
    Ok(ApplyReport { lines, written })
}

/// Every original an in-place apply kept under [`BACKUP_SUFFIX`], under `root` at any depth.
fn kept_originals(root: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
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
                folders.push(path);
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.ends_with(BACKUP_SUFFIX)
                && name
                    .strip_suffix(BACKUP_SUFFIX)
                    .is_some_and(|stripped| stripped.ends_with(".rpf"))
            {
                found.push(path);
            }
        }
    }
    Ok(found)
}

/// The archive a kept original belongs to.
fn strip_backup(backup: &Path) -> PathBuf {
    let name = backup
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    backup.with_file_name(name.strip_suffix(BACKUP_SUFFIX).unwrap_or(name))
}

/// Restore every archive an in-place apply kept an original of, taking the modded copy away.
///
/// # Errors
///
/// Refused, naming the original, when one does not restore, or when `.orp` backups exist alongside
/// mod-package state under `.openrage`.
pub fn revert(build_root: &Path) -> Result<Vec<String>> {
    let backups = kept_originals(build_root)?;
    if !backups.is_empty() && crate::gta6_mod::has_state(build_root) {
        return Err(Error::Invalid {
            what: format!("the build at {}", build_root.display()),
            why: "it holds mod-package state under .openrage; uninstall those packages before \
                  reverting .orp originals so neither installer overwrites the other's originals"
                .into(),
        });
    }
    let mut lines = Vec::new();
    for backup in backups {
        let original = strip_backup(&backup);
        if original.exists() {
            std::fs::remove_file(&original).map_err(|source| Error::FileWriteFailed {
                path: original.clone(),
                source,
            })?;
        }
        std::fs::rename(&backup, &original).map_err(|source| Error::FileWriteFailed {
            path: original.clone(),
            source,
        })?;
        lines.push(format!("{} restored", original.display()));
    }
    if lines.is_empty() {
        lines.push(format!(
            "no {} original to restore: the build at {} was never applied in place",
            BACKUP_SUFFIX,
            build_root.display()
        ));
    }
    Ok(lines)
}

/// The row `path` names and the mount holding it: while the rest of the path names no entry, the
/// longest leading part of it that names a nested archive is walked into, as `rpf9 patch --entry`
/// resolves its rows. A row that is itself a nested archive is refused: a patch changes the rows
/// an archive holds, and a nested archive changed whole does not fit in place.
fn locate_row<R: Read + Seek>(
    file: &mut R,
    path: &str,
    keys: &GtaViKeys,
    resolver: &NameResolver,
) -> Result<(Gta6Mount, Gta6Entry)> {
    let mut mount = Gta6Mount::open_root(file, keys)?;
    mount.archive.resolve_names(resolver);
    let mut rest = path.trim_matches(['/', '\\']);
    loop {
        if let Some(entry) = entry_named(&mount, rest) {
            if mount.entry_begins_archive(file, &entry)? {
                return Err(Error::Invalid {
                    what: format!("the row {rest:?}"),
                    why: "it is a nested archive: give the rows it holds".into(),
                });
            }
            return Ok((mount, entry));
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

/// The static element name `tag` takes under the elements in `open`, or `None` when the shape
/// does not name it there and it is skipped whole with what it holds.
fn named_slot(open: &[&'static str], tag: &str) -> Option<&'static str> {
    match (open.last().copied(), tag) {
        (None, "EasyInstall") => Some("EasyInstall"),
        (Some("EasyInstall"), "Name") => Some("Name"),
        (Some("EasyInstall"), "Author") => Some("Author"),
        (Some("EasyInstall"), "Version") => Some("Version"),
        (Some("EasyInstall"), "Resources") => Some("Resources"),
        (Some("Resources"), "Resource") => Some("Resource"),
        (Some("Resource"), "FileReplacement") => Some("FileReplacement"),
        (Some("FileReplacement"), "GamePath") => Some("GamePath"),
        (Some("FileReplacement"), "FilePath") => Some("FilePath"),
        _ => None,
    }
}

/// The text of an event appended to the field its open element names.
fn text_into(
    manifest: &mut ModManifest,
    game_path: &mut String,
    file_path: &mut String,
    open: &[&'static str],
    bytes: &[u8],
) {
    let text = String::from_utf8_lossy(bytes);
    match open.last().copied() {
        Some("Name") => manifest.name.push_str(&text),
        Some("Author") => manifest.author.push_str(&text),
        Some("Version") => manifest.version.push_str(&text),
        Some("GamePath") => game_path.push_str(&text),
        Some("FilePath") => file_path.push_str(&text),
        _ => {}
    }
}

/// A `FileReplacement` from its two paths, split and checked.
fn replacement_of(game_path: &str, file_path: &str) -> Result<Replacement> {
    if game_path.is_empty() {
        return Err(manifest_bad("a FileReplacement names no GamePath"));
    }
    if file_path.is_empty() {
        return Err(manifest_bad("a FileReplacement names no FilePath"));
    }
    let normalized = game_path.replace('\\', "/");
    let parts: Vec<&str> = normalized.split('/').collect();
    let Some(at) = parts.iter().position(|part| part.ends_with(".rpf")) else {
        return Err(manifest_bad(format!(
            "the GamePath {game_path:?} names no archive: it must name the archive of the build \
             its row lies in, ending .rpf"
        )));
    };
    let row = parts[at + 1..].join("/");
    if row.is_empty() {
        return Err(manifest_bad(format!(
            "the GamePath {game_path:?} names no row in its archive"
        )));
    }
    let file = file_path.replace('\\', "/");
    if file
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(manifest_bad(format!(
            "the FilePath {file_path:?} leaves its mod folder"
        )));
    }
    Ok(Replacement {
        archive: parts[..=at].join("/"),
        row,
        file,
    })
}

/// The tag of a start event, without its namespace.
fn tag_of(start: &quick_xml::events::BytesStart<'_>) -> String {
    let name = start.name();
    let text = std::str::from_utf8(name.as_ref()).unwrap_or("");
    match text.rsplit_once(':') {
        Some((_, local)) => local.to_string(),
        None => text.to_string(),
    }
}

/// An entity reference resolved to its text, kept as its source spelling where no table resolves it.
fn resolve_entity(entity: &BytesRef<'_>) -> String {
    let Ok(name) = entity.decode() else {
        return String::new();
    };
    if let Ok(Some(ch)) = entity.resolve_char_ref() {
        return ch.to_string();
    }
    match resolve_predefined_entity(&name) {
        Some(text) => text.to_string(),
        None => format!("&{name};"),
    }
}

/// `path` with `suffix` after its whole name, so `x.rpf` and `x.rpf.orp` are two names of one
/// archive rather than an archive and a file of another extension.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    name.push_str(suffix);
    path.with_file_name(name)
}

/// The error of a mod manifest, with its reason.
fn manifest_bad(why: impl Into<String>) -> Error {
    Error::Invalid {
        what: "a mod manifest".into(),
        why: why.into(),
    }
}

/// The error of opening an archive of a build, naming the archive and its file.
fn archive_error(archive: &str, path: &Path, why: std::io::Error) -> Error {
    Error::Invalid {
        what: format!("the archive {archive}"),
        why: format!("{}: {why}", path.display()),
    }
}

/// The PlayStation 5 answer where a table does not open: that build's tables are enciphered and
/// the keys held do not decipher them, so a key snapshot for that build is what its rows wait on.
fn playstation_or(archive: &str, path: &Path, error: Error) -> Error {
    let is_ps5 = File::open(path)
        .and_then(|mut file| {
            let mut header = [0u8; 0x40];
            file.read_exact(&mut header).map(|()| header[0x19])
        })
        .is_ok_and(|letter| letter == PS5_LETTER);
    if is_ps5 {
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

#[cfg(test)]
#[path = "gta6_mods_tests.rs"]
mod tests;
