//! The journal of every write OpenRage makes into a game install or its `mods` folder, with what each
//! step needs to be undone, newest first.
//!
//! The journal and the kept originals live under the install's `.openrage/journal/`. A step writes
//! its pending record before it moves anything and the journal after the last move, so a step a
//! crash cut short is found on the next [`InstallJournal::open`] and put back, and an undo a crash
//! cut short is finished.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The folder under the install's `.openrage/` the journal lives in.
pub const JOURNAL_DIR: &str = "journal";
const STATE_DIR: &str = ".openrage";
const STEPS_FILE: &str = "steps.json";
const PENDING_FILE: &str = "pending.json";
const LOCK_FILE: &str = "lock";
const KEPT_DIR: &str = "kept";
const JOURNAL_FORMAT: &str = "openrage-install-journal";
/// What a copy across volumes is written under until it is whole.
const PARTIAL_SUFFIX: &str = ".journal-partial";
/// The bytes at each end of a file the fingerprint digests.
const DIGESTED: u64 = 1 << 20;

/// The number of a step, unique in its install's journal and rising.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct StepId(pub u64);

impl std::fmt::Display for StepId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// What a step did to the install.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StepKind {
    Replace,
    Create,
    Move,
    Remove,
    /// A GTA VI mod list installed through `gta6_mod`, which keeps its own originals.
    Package,
}

impl StepKind {
    /// The kind as one word, for a list.
    pub fn word(self) -> &'static str {
        match self {
            Self::Replace => "replace",
            Self::Create => "create",
            Self::Move => "move",
            Self::Remove => "remove",
            Self::Package => "package",
        }
    }
}

/// A file's size and a digest of it, which an undo compares to what is in place.
///
/// ⚠ A file larger than 2 MiB is digested over its first and last MiB only, with its size, so an
/// archive of gigabytes is not read whole: an edit inside that keeps the size is not seen. A
/// folder is digested over its files' relative paths and sizes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fingerprint {
    pub size: u64,
    pub digest: String,
}

/// One move of a step, and whether its undo throws the moved thing away instead of moving it back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Shift {
    from: PathBuf,
    to: PathBuf,
    /// The moved thing was a new file the step brought in, so an undo discards it.
    discard: bool,
}

/// The GTA VI mod lists before and after a [`StepKind::Package`] step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageLists {
    pub before: Vec<String>,
    pub after: Vec<String>,
}

/// One step of the journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalStep {
    pub id: StepId,
    pub when_unix: u64,
    pub label: String,
    pub kind: StepKind,
    pub paths: Vec<PathBuf>,
    #[serde(default)]
    shifts: Vec<Shift>,
    /// What the step left in place, which an undo refuses to touch if it changed.
    #[serde(default)]
    placed: Option<(PathBuf, Fingerprint)>,
    #[serde(default)]
    pub package: Option<PackageLists>,
}

impl JournalStep {
    /// Why this step cannot be undone here, if it cannot.
    pub fn not_undoable(&self) -> Option<String> {
        let lists = self.package.as_ref()?;
        (!lists.before.is_empty()).then(|| {
            format!(
                "the mod list before it ({}) is put back by installing that list again with \
                 `gta6 mod install`; only an install over no mods is undone here",
                lists.before.join(", ")
            )
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum JournalError {
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{}: the install journal does not read: {why}", path.display())]
    State { path: PathBuf, why: String },
    #[error("{}: another OpenRage is writing this install's journal; try again when it ends", .0.display())]
    Busy(PathBuf),
    #[error("{}: no such file or folder", .0.display())]
    Missing(PathBuf),
    #[error("{}: something is already there, so nothing was moved", .0.display())]
    Exists(PathBuf),
    #[error("{}: the same path is named twice, so nothing was moved", .0.display())]
    SamePath(PathBuf),
    #[error(
        "\"{label}\" is not undone: {} is not what it put there (its size or digest changed since)",
        path.display()
    )]
    Changed { label: String, path: PathBuf },
    #[error("\"{label}\" is not undone: {why}")]
    NotUndoable { label: String, why: String },
    #[error("\"{label}\" is not undone: {why}")]
    Package { label: String, why: String },
    #[error("{}: a step a crash cut short could not be put back ({why}); the files it names need checking", path.display())]
    Interrupted { path: PathBuf, why: String },
    #[error("the journal has no step {0}")]
    NoSuchStep(StepId),
}

fn io_at(path: &Path) -> impl FnOnce(std::io::Error) -> JournalError + '_ {
    move |source| JournalError::Io {
        path: path.to_path_buf(),
        source,
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Steps {
    format: String,
    next: u64,
    steps: Vec<JournalStep>,
}

#[derive(Debug, Serialize, Deserialize)]
enum Pending {
    Do(JournalStep),
    Undo(JournalStep),
}

/// An install's journal, held locked while this value lives.
///
/// ponytail: paths are stored whole, so an install moved to another folder has steps whose undo
/// refuses as missing; store them relative to the install when that matters.
#[derive(Debug)]
pub struct InstallJournal {
    install: PathBuf,
    dir: PathBuf,
    next: u64,
    steps: Vec<JournalStep>,
    _lock: File,
}

impl InstallJournal {
    /// The journal of `install`, a step a crash cut short put back and an undo a crash cut short finished.
    pub fn open(install: &Path) -> Result<Self, JournalError> {
        let dir = install.join(STATE_DIR).join(JOURNAL_DIR);
        std::fs::create_dir_all(&dir).map_err(io_at(&dir))?;
        let lock_path = dir.join(LOCK_FILE);
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .map_err(io_at(&lock_path))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Err(JournalError::Busy(dir)),
            Err(std::fs::TryLockError::Error(e)) => return Err(io_at(&lock_path)(e)),
        }
        let steps_path = dir.join(STEPS_FILE);
        let stored: Steps = match std::fs::read(&steps_path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| JournalError::State {
                path: steps_path.clone(),
                why: e.to_string(),
            })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Steps::default(),
            Err(e) => return Err(io_at(&steps_path)(e)),
        };
        let mut journal = Self {
            install: install.to_path_buf(),
            next: stored
                .next
                .max(stored.steps.iter().map(|s| s.id.0 + 1).max().unwrap_or(1)),
            steps: stored.steps,
            dir,
            _lock: lock,
        };
        journal.recover()?;
        Ok(journal)
    }

    /// The install this journal is of.
    pub fn install(&self) -> &Path {
        &self.install
    }

    /// Put `new_file` in place of `target` (moved, not copied), keeping `target`'s original to put back.
    pub fn replace(
        &mut self,
        target: &Path,
        new_file: &Path,
        label: &str,
    ) -> Result<StepId, JournalError> {
        must_exist(target)?;
        must_exist(new_file)?;
        if target == new_file {
            return Err(JournalError::SamePath(target.to_path_buf()));
        }
        let id = StepId(self.next);
        let kept = self.kept_path(id, target);
        let placed = fingerprint(new_file)?;
        let shifts = vec![
            Shift {
                from: target.to_path_buf(),
                to: kept,
                discard: false,
            },
            Shift {
                from: new_file.to_path_buf(),
                to: target.to_path_buf(),
                discard: true,
            },
        ];
        let step = self.step(id, label, StepKind::Replace, vec![target.to_path_buf()]);
        self.run(JournalStep {
            shifts,
            placed: Some((target.to_path_buf(), placed)),
            ..step
        })
    }

    /// Move `from` (a new file) to `target`, where nothing was.
    pub fn create(
        &mut self,
        target: &Path,
        from: &Path,
        label: &str,
    ) -> Result<StepId, JournalError> {
        must_exist(from)?;
        must_be_free(target)?;
        let id = StepId(self.next);
        let placed = fingerprint(from)?;
        let step = self.step(id, label, StepKind::Create, vec![target.to_path_buf()]);
        self.run(JournalStep {
            shifts: vec![Shift {
                from: from.to_path_buf(),
                to: target.to_path_buf(),
                discard: true,
            }],
            placed: Some((target.to_path_buf(), placed)),
            ..step
        })
    }

    /// Move a file or folder from `from` to `to`, where nothing was; an undo moves it back.
    pub fn move_path(
        &mut self,
        from: &Path,
        to: &Path,
        label: &str,
    ) -> Result<StepId, JournalError> {
        must_exist(from)?;
        must_be_free(to)?;
        if from == to {
            return Err(JournalError::SamePath(from.to_path_buf()));
        }
        let id = StepId(self.next);
        let placed = fingerprint(from)?;
        let paths = vec![from.to_path_buf(), to.to_path_buf()];
        let step = self.step(id, label, StepKind::Move, paths);
        self.run(JournalStep {
            shifts: vec![Shift {
                from: from.to_path_buf(),
                to: to.to_path_buf(),
                discard: false,
            }],
            placed: Some((to.to_path_buf(), placed)),
            ..step
        })
    }

    /// Take `target` away, keeping it to put back.
    pub fn remove(&mut self, target: &Path, label: &str) -> Result<StepId, JournalError> {
        must_exist(target)?;
        let id = StepId(self.next);
        let kept = self.kept_path(id, target);
        let step = self.step(id, label, StepKind::Remove, vec![target.to_path_buf()]);
        self.run(JournalStep {
            shifts: vec![Shift {
                from: target.to_path_buf(),
                to: kept,
                discard: false,
            }],
            ..step
        })
    }

    /// Record a GTA VI mod list install that `gta6_mod` already made, with its own originals kept.
    pub fn record_package(
        &mut self,
        label: &str,
        archives: Vec<PathBuf>,
        lists: PackageLists,
    ) -> Result<StepId, JournalError> {
        let id = StepId(self.next);
        let step = JournalStep {
            package: Some(lists),
            ..self.step(id, label, StepKind::Package, archives)
        };
        self.steps.push(step);
        self.next += 1;
        self.save().inspect_err(|_| {
            self.steps.pop();
            self.next -= 1;
        })?;
        Ok(id)
    }

    pub fn steps(&self) -> &[JournalStep] {
        &self.steps
    }

    /// Undo the newest step; Ok(None) when there is none.
    pub fn undo_last(&mut self) -> Result<Option<JournalStep>, JournalError> {
        let Some(step) = self.steps.last().cloned() else {
            return Ok(None);
        };
        if step.kind == StepKind::Package {
            self.undo_package(&step)?;
        } else {
            self.check_undo(&step)?;
            self.write_pending(&Pending::Undo(step.clone()))?;
            self.finish_undo(&step)?;
        }
        Ok(Some(step))
    }

    /// Undo every step from the newest back to `id`, `id` included, stopping at the first refusal.
    pub fn undo_to(&mut self, id: StepId) -> Result<Vec<JournalStep>, JournalError> {
        if !self.steps.iter().any(|s| s.id == id) {
            return Err(JournalError::NoSuchStep(id));
        }
        let mut undone = Vec::new();
        while self.steps.last().is_some_and(|s| s.id >= id) {
            match self.undo_last()? {
                Some(step) => undone.push(step),
                None => break,
            }
        }
        Ok(undone)
    }

    fn step(&self, id: StepId, label: &str, kind: StepKind, paths: Vec<PathBuf>) -> JournalStep {
        JournalStep {
            id,
            when_unix: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            label: label.to_owned(),
            kind,
            paths,
            shifts: Vec::new(),
            placed: None,
            package: None,
        }
    }

    fn kept_path(&self, id: StepId, target: &Path) -> PathBuf {
        let name = target
            .file_name()
            .map_or_else(|| "kept".into(), |n| n.to_owned());
        self.dir.join(KEPT_DIR).join(id.0.to_string()).join(name)
    }

    fn kept_dir(&self, id: StepId) -> PathBuf {
        self.dir.join(KEPT_DIR).join(id.0.to_string())
    }

    /// Make every move of `step`, its pending record written first; a failure puts back what moved.
    fn run(&mut self, step: JournalStep) -> Result<StepId, JournalError> {
        self.write_pending(&Pending::Do(step.clone()))?;
        let done = step
            .shifts
            .iter()
            .try_for_each(|shift| move_any(&shift.from, &shift.to))
            .and_then(|()| {
                self.steps.push(step.clone());
                self.save().inspect_err(|_| {
                    self.steps.pop();
                })
            });
        match done {
            Ok(()) => {
                self.next += 1;
                self.clear_pending()?;
                Ok(step.id)
            }
            Err(e) => {
                self.roll_back(&step)?;
                Err(e)
            }
        }
    }

    /// Put back every move of `step` that was made, newest first, and forget the step.
    fn roll_back(&mut self, step: &JournalStep) -> Result<(), JournalError> {
        for shift in step.shifts.iter().rev() {
            let _ = std::fs::remove_file(partial_of(&shift.to));
            let _ = std::fs::remove_dir_all(partial_of(&shift.to));
            if !shift.from.exists() && shift.to.exists() {
                move_any(&shift.to, &shift.from).map_err(|e| JournalError::Interrupted {
                    path: shift.to.clone(),
                    why: e.to_string(),
                })?;
            }
        }
        let _ = std::fs::remove_dir_all(self.kept_dir(step.id));
        self.clear_pending()
    }

    fn check_undo(&self, step: &JournalStep) -> Result<(), JournalError> {
        let changed = || JournalError::Changed {
            label: step.label.clone(),
            path: step
                .placed
                .as_ref()
                .map_or_else(PathBuf::new, |(p, _)| p.clone()),
        };
        if let Some((path, recorded)) = &step.placed {
            if !path.exists() || fingerprint(path)? != *recorded {
                return Err(changed());
            }
        }
        for shift in &step.shifts {
            if shift.discard {
                continue;
            }
            if !shift.to.exists() {
                return Err(JournalError::NotUndoable {
                    label: step.label.clone(),
                    why: format!("{} is no longer there", shift.to.display()),
                });
            }
            let put_back_over =
                shift.from.exists() && !step.shifts.iter().any(|s| s.discard && s.to == shift.from);
            if put_back_over {
                return Err(JournalError::NotUndoable {
                    label: step.label.clone(),
                    why: format!(
                        "{} is there again, and an undo would put back over it",
                        shift.from.display()
                    ),
                });
            }
        }
        Ok(())
    }

    /// The undo moves of `step`, each skipped where it is already made, then the step forgotten.
    fn finish_undo(&mut self, step: &JournalStep) -> Result<(), JournalError> {
        let kept = self.kept_dir(step.id);
        for (n, shift) in step.shifts.iter().enumerate().rev() {
            let (from, to) = if shift.discard {
                (shift.to.clone(), kept.join(format!("discarded-{n}")))
            } else {
                (shift.to.clone(), shift.from.clone())
            };
            if from.exists() && !to.exists() {
                move_any(&from, &to)?;
            }
        }
        self.forget(step.id)?;
        let _ = std::fs::remove_dir_all(&kept);
        self.clear_pending()
    }

    fn undo_package(&mut self, step: &JournalStep) -> Result<(), JournalError> {
        if let Some(why) = step.not_undoable() {
            return Err(JournalError::NotUndoable {
                label: step.label.clone(),
                why,
            });
        }
        let failed = |why: String| JournalError::Package {
            label: step.label.clone(),
            why,
        };
        let now = crate::gta6_mod::installed(&self.install).map_err(|e| failed(e.to_string()))?;
        let after = step.package.as_ref().map_or(&[][..], |l| &l.after[..]);
        if !now.order.is_empty() {
            if now.order != after {
                return Err(failed(format!(
                    "the mods installed now ({}) are not the list it installed",
                    now.order.join(", ")
                )));
            }
            // The engine directly, which records no step of its own while this journal is held.
            crate::gta6_mod_engine::uninstall_all_reporting(&self.install)
                .map_err(|e| failed(e.to_string()))?;
        }
        self.forget(step.id)
    }

    fn forget(&mut self, id: StepId) -> Result<(), JournalError> {
        let Some(at) = self.steps.iter().position(|s| s.id == id) else {
            return Ok(());
        };
        let step = self.steps.remove(at);
        self.save().inspect_err(|_| self.steps.insert(at, step))
    }

    fn recover(&mut self) -> Result<(), JournalError> {
        let path = self.dir.join(PENDING_FILE);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(io_at(&path)(e)),
        };
        let pending: Pending = serde_json::from_slice(&bytes).map_err(|e| JournalError::State {
            path: path.clone(),
            why: e.to_string(),
        })?;
        match pending {
            Pending::Do(step) => {
                // A step whose journal entry was written is whole; only its pending record is left.
                if self.steps.iter().any(|s| s.id == step.id) {
                    self.next = self.next.max(step.id.0 + 1);
                    return self.clear_pending();
                }
                tracing::warn!("putting back \"{}\", which a crash cut short", step.label);
                self.roll_back(&step)
            }
            Pending::Undo(step) => {
                tracing::warn!(
                    "finishing the undo of \"{}\", which a crash cut short",
                    step.label
                );
                self.finish_undo(&step)
            }
        }
    }

    fn write_pending(&self, pending: &Pending) -> Result<(), JournalError> {
        write_json(&self.dir.join(PENDING_FILE), pending)
    }

    fn clear_pending(&self) -> Result<(), JournalError> {
        let path = self.dir.join(PENDING_FILE);
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io_at(&path)(e)),
            _ => Ok(()),
        }
    }

    fn save(&self) -> Result<(), JournalError> {
        let stored = Steps {
            format: JOURNAL_FORMAT.to_owned(),
            next: self
                .next
                .max(self.steps.iter().map(|s| s.id.0 + 1).max().unwrap_or(1)),
            steps: self.steps.clone(),
        };
        write_json(&self.dir.join(STEPS_FILE), &stored)
    }
}

/// Record a completed `gta6_mod` install as one step, logged rather than failed: the install is made.
pub fn record_package_install(install: &Path, archives: &[String], lists: PackageLists) {
    let label = if lists.after.is_empty() {
        "Take every GTA VI mod out".to_owned()
    } else {
        format!("Install GTA VI mods: {}", lists.after.join(", "))
    };
    let paths = archives.iter().map(|a| install.join(a)).collect();
    let recorded = InstallJournal::open(install)
        .and_then(|mut journal| journal.record_package(&label, paths, lists));
    if let Err(e) = recorded {
        tracing::warn!("the install journal did not record \"{label}\": {e}");
    }
}

fn must_exist(path: &Path) -> Result<(), JournalError> {
    if path.symlink_metadata().is_err() {
        return Err(JournalError::Missing(path.to_path_buf()));
    }
    Ok(())
}

fn must_be_free(path: &Path) -> Result<(), JournalError> {
    if path.symlink_metadata().is_ok() {
        return Err(JournalError::Exists(path.to_path_buf()));
    }
    Ok(())
}

fn partial_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(PARTIAL_SUFFIX);
    PathBuf::from(name)
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), JournalError> {
    let text = serde_json::to_vec_pretty(value).map_err(|e| JournalError::State {
        path: path.to_path_buf(),
        why: e.to_string(),
    })?;
    let partial = partial_of(path);
    std::fs::write(&partial, text).map_err(io_at(&partial))?;
    std::fs::rename(&partial, path).map_err(io_at(path))
}

/// Move `from` to `to`, by rename where both are on one volume and by a copy made whole beside `to`
/// and then a delete where they are not.
fn move_any(from: &Path, to: &Path) -> Result<(), JournalError> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(io_at(parent))?;
    }
    let renamed = match std::fs::rename(from, to) {
        Ok(()) => return Ok(()),
        Err(e) => e,
    };
    if !from.exists() || to.exists() {
        return Err(io_at(from)(renamed));
    }
    let partial = partial_of(to);
    let copied = copy_tree(from, &partial).and_then(|()| std::fs::rename(&partial, to));
    if let Err(e) = copied {
        let _ = std::fs::remove_file(&partial);
        let _ = std::fs::remove_dir_all(&partial);
        return Err(io_at(to)(e));
    }
    let removed = if from.is_dir() {
        std::fs::remove_dir_all(from)
    } else {
        std::fs::remove_file(from)
    };
    if let Err(e) = removed {
        // The copy is taken back so the step stays one move: the original is still where it was.
        let _ = std::fs::remove_file(to);
        let _ = std::fs::remove_dir_all(to);
        return Err(io_at(from)(e));
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_dir() {
        return std::fs::copy(from, to).map(|_| ());
    }
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        copy_tree(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

/// The fingerprint of the file or folder at `path`.
pub fn fingerprint(path: &Path) -> Result<Fingerprint, JournalError> {
    let mut hasher = Sha256::new();
    let size = if path.is_dir() {
        let mut files = Vec::new();
        walk(path, path, &mut files).map_err(io_at(path))?;
        files.sort();
        for (relative, size) in &files {
            hasher.update(relative.as_bytes());
            hasher.update(size.to_le_bytes());
        }
        files.iter().map(|(_, size)| size).sum()
    } else {
        let mut file = File::open(path).map_err(io_at(path))?;
        let size = file.metadata().map_err(io_at(path))?.len();
        let mut buf = Vec::new();
        if size <= 2 * DIGESTED {
            file.read_to_end(&mut buf).map_err(io_at(path))?;
        } else {
            (&mut file)
                .take(DIGESTED)
                .read_to_end(&mut buf)
                .map_err(io_at(path))?;
            file.seek(SeekFrom::End(-(DIGESTED as i64)))
                .map_err(io_at(path))?;
            file.take(DIGESTED)
                .read_to_end(&mut buf)
                .map_err(io_at(path))?;
        }
        hasher.update(&buf);
        size
    };
    let digest = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok(Fingerprint { size, digest })
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, u64)>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            walk(root, &path, out)?;
        } else {
            let relative = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((relative, entry.metadata()?.len()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn install() -> tempfile::TempDir {
        tempfile::tempdir().expect("scratch install")
    }

    #[test]
    fn every_kind_of_step_is_undone_newest_first() {
        let dir = install();
        let root = dir.path();
        let target = root.join("update.rpf");
        std::fs::write(&target, b"shipped").expect("target");
        let new = root.join("update.rpf.new");
        std::fs::write(&new, b"patched").expect("new");
        let incoming = root.join("incoming.asi");
        std::fs::write(&incoming, b"plugin").expect("incoming");
        std::fs::create_dir_all(root.join("mods").join("car")).expect("mod");
        std::fs::write(root.join("mods").join("car").join("a.yft"), b"car").expect("mod file");

        let mut journal = InstallJournal::open(root).expect("open");
        journal.replace(&target, &new, "replace").expect("replace");
        journal
            .create(&root.join("p.asi"), &incoming, "create")
            .expect("create");
        journal
            .move_path(
                &root.join("mods").join("car"),
                &root.join("mods_").join("car"),
                "move",
            )
            .expect("move");
        journal
            .remove(&root.join("p.asi"), "remove")
            .expect("remove");
        assert_eq!(std::fs::read(&target).expect("replaced"), b"patched");
        assert!(!root.join("p.asi").exists());
        assert!(root.join("mods_").join("car").join("a.yft").is_file());
        drop(journal);

        let mut journal = InstallJournal::open(root).expect("reopen");
        assert_eq!(journal.steps().len(), 4, "the journal outlives the value");
        assert_eq!(
            journal.undo_last().expect("undo").map(|s| s.label),
            Some("remove".into())
        );
        assert!(root.join("p.asi").is_file());
        let first = journal.steps()[0].id;
        assert_eq!(journal.undo_to(first).expect("undo all").len(), 3);
        assert_eq!(std::fs::read(&target).expect("original"), b"shipped");
        assert!(!root.join("p.asi").exists());
        assert!(root.join("mods").join("car").join("a.yft").is_file());
        assert!(journal.steps().is_empty());
        assert!(journal.undo_last().expect("nothing").is_none());
    }

    #[test]
    fn an_undo_refuses_when_the_file_in_place_changed() {
        let dir = install();
        let root = dir.path();
        let incoming = root.join("x.part");
        std::fs::write(&incoming, b"ours").expect("incoming");
        let target = root.join("x.asi");
        let mut journal = InstallJournal::open(root).expect("open");
        journal.create(&target, &incoming, "put x").expect("create");
        std::fs::write(&target, b"edited since").expect("edit");
        assert!(matches!(
            journal.undo_last(),
            Err(JournalError::Changed { .. })
        ));
        assert_eq!(std::fs::read(&target).expect("left"), b"edited since");
        assert_eq!(journal.steps().len(), 1);
    }

    #[test]
    fn a_step_a_crash_cut_short_is_put_back_on_open() {
        let dir = install();
        let root = dir.path();
        let target = root.join("a.rpf");
        let new = root.join("a.rpf.new");
        std::fs::write(&target, b"original").expect("target");
        std::fs::write(&new, b"new").expect("new");
        let journal = InstallJournal::open(root).expect("open");
        let id = StepId(journal.next);
        let kept = journal.kept_path(id, &target);
        let step = JournalStep {
            shifts: vec![
                Shift {
                    from: target.clone(),
                    to: kept.clone(),
                    discard: false,
                },
                Shift {
                    from: new.clone(),
                    to: target.clone(),
                    discard: true,
                },
            ],
            ..journal.step(id, "cut short", StepKind::Replace, vec![target.clone()])
        };
        journal.write_pending(&Pending::Do(step)).expect("pending");
        move_any(&target, &kept).expect("the first move");
        drop(journal);

        let journal = InstallJournal::open(root).expect("recovering open");
        assert!(journal.steps().is_empty());
        assert_eq!(std::fs::read(&target).expect("put back"), b"original");
        assert_eq!(std::fs::read(&new).expect("left"), b"new");
        assert!(!root
            .join(STATE_DIR)
            .join(JOURNAL_DIR)
            .join(PENDING_FILE)
            .exists());
    }
}
