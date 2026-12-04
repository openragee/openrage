//! A GTA VI mod package, a folder of new row bodies and its `mod.json`, and an ordered list of them
//! installed into a GTA VI install as patched copies of the archives they touch, each original kept.
//!
//! Shares the transactional `.openrage/` patching, backup/restore, and verification engine in
//! [`crate::gta6_mod_engine`] with [`crate::gta6_mods`] (`install.xml` mods folders).
//!
//! ⚠ Every archive an install puts in place is a patched copy ([`PATCHED_NOTE`]): a body that does
//! not fit its row refuses the whole install, as only a rebuilt archive could hold it, and the game
//! refuses a rebuilt archive.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::File;
use std::path::{Path, PathBuf};

use or_io::container::rpf::gta6_patch::{plan_patch_with, OPTIMAL_CAP};
use or_io::container::rpf::{BodyPatch, GtaViKeys, PatchRefusal};
use serde::{Deserialize, Serialize};

pub mod archive_diff;
pub mod changes;

use crate::gta6_mod_engine::{
    self as engine, archive_key, beside, io_at, kept_path, relative_inside, row_key, row_text,
    Kept, OriginalSource, PlannedWrite, PreparedCommit, State, LEGACY_BACKUP_SUFFIX, STATE_DIR,
    STATE_FORMAT,
};
use crate::install_journal::PackageLists;

/// The `format` a package's manifest states.
pub const MOD_FORMAT: &str = "openrage-gta6-mod";
/// The manifest's file name inside a package folder.
pub const MOD_MANIFEST: &str = "mod.json";
/// What every verb and action over mods says of what an install puts in place.
pub const PATCHED_NOTE: &str = "Every archive a mod changes is put in place as a patched copy, \
its tables byte-identical to the original's, and no check read in the game's code rejects one; no \
run of the game was made by OpenRage with them, so whether the game loads them is not known.";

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

/// The packages installed in `install`, in their order, and the archives they changed.
pub fn installed(install: &Path) -> Result<Installed, ModError> {
    engine::installed(install)
}

/// A row as the ordered list leaves it: the package that wins it, its parts and its new body.
struct Row {
    package: String,
    row: Vec<String>,
    body: Vec<u8>,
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
    engine::recover(install)?;
    engine::clear_leftovers(install);
    let prepared = prepare(install, keys, packages, tick)?;
    let lists = PackageLists {
        before: prepared.old.order.clone(),
        after: prepared.state.order.clone(),
    };
    let report = engine::commit(install, keys, prepared, tick)?.report;
    let archives: Vec<String> = (report.patched.iter())
        .chain(&report.restored)
        .cloned()
        .collect();
    if !archives.is_empty() {
        crate::install_journal::record_package_install(install, &archives, lists);
    }
    Ok(report)
}

/// Move every kept original back into place and remove the mod state.
pub fn uninstall_all(install: &Path) -> Result<(), ModError> {
    // Read before the uninstall's own recovery, which `installed` would refuse to wait for.
    let before = engine::read_state(install).map_or_else(|_| Vec::new(), |s| s.order);
    let restored = engine::uninstall_all_reporting(install)?;
    if !restored.is_empty() {
        let lists = PackageLists {
            before,
            after: Vec::new(),
        };
        crate::install_journal::record_package_install(install, &restored, lists);
    }
    Ok(())
}

fn prepare(
    install: &Path,
    keys: &GtaViKeys,
    packages: &[(PathBuf, ModPackage)],
    tick: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<PreparedCommit, ModError> {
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
    engine::not_interrupted(install)?;
    let old = engine::read_state(install)?;
    engine::no_unlisted(install, &old)?;
    for kept in old.archives.values() {
        engine::check_installed(install, kept)?;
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
        let applied =
            engine::applied_digest(rows.iter().map(|(k, r)| (k.as_slice(), r.body.as_slice())));
        let previous = old.archives.get(&key);
        // An archive installed before keeps the spelling its kept original is stored under.
        let path = previous.map_or(path, |prev| prev.path.clone());
        let unchanged =
            previous.filter(|prev| prev.applied == applied && engine::copy_in_place(install, prev));
        if let Some(prev) = unchanged {
            report.unchanged.push(prev.path.clone());
            state.archives.insert(key, prev.clone());
            continue;
        }
        let in_place = install.join(&path);
        engine::no_leftovers(&in_place)?;
        let (source, kept) = match previous {
            Some(prev) => (
                OriginalSource::Kept,
                Kept {
                    applied,
                    ..prev.clone()
                },
            ),
            None => {
                let at = kept_path(install, &path);
                if at.exists() {
                    return Err(ModError::Unlisted(at));
                }
                let legacy = beside(&in_place, LEGACY_BACKUP_SUFFIX);
                let (source, original) = if legacy.is_file() {
                    (OriginalSource::LegacySidecar(legacy.clone()), legacy)
                } else {
                    (OriginalSource::InPlace, in_place.clone())
                };
                let (size, table) = engine::fingerprint(&original, &path)?;
                (
                    source,
                    Kept {
                        path: path.clone(),
                        size,
                        table,
                        applied,
                        placed: Vec::new(),
                        placed_digest: String::new(),
                    },
                )
            }
        };
        todo.push((source, kept.size, path.clone(), rows));
        report.patched.push(path);
        state.archives.insert(key, kept);
    }
    let mut restores = Vec::new();
    for (key, prev) in &old.archives {
        if !state.archives.contains_key(key) {
            engine::no_leftovers(&install.join(&prev.path))?;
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
    for (source, size, path, rows) in todo {
        let original = match &source {
            OriginalSource::Kept => kept_path(install, &path),
            OriginalSource::InPlace => install.join(&path),
            OriginalSource::LegacySidecar(backup) => backup.clone(),
        };
        let mut file = File::open(&original).map_err(io_at(&original))?;
        let (mut plans, mut patches) = (Vec::new(), Vec::new());
        for row in rows.into_values() {
            let text = row_text(&row.row);
            let (base, entry) =
                engine::locate_parts(&mut file, keys, &row.row).map_err(|why| ModError::NoRow {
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
        writes.push(PlannedWrite {
            path,
            source,
            plans,
            patches,
            size,
        });
    }
    Ok(PreparedCommit {
        writes,
        restores,
        legacy_restores: Vec::new(),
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
