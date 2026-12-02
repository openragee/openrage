//! A GTA VI mod package made from what the open trees hold edited: each row saved into its tree is
//! written as a body file into a folder the user picks, with a `mod.json` naming its archive and
//! row, as a job the list shows and stops. Making one writes nothing in the game folder.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use or_io::container::rpf::RpfVersion;
use or_job::{Cancel, Progress};
use or_project::gta6_mod::{Conflict, Installed, ModFile, ModPackage};

use crate::platform::file_dialogs;
use crate::state::document::{ArchiveId, RpfNodeId};
use crate::state::jobs::{JobKind, Outcome, RunningJob, Then};
use crate::state::rpf_node::{ArchiveSource, RpfNodeBacking};
use crate::state::rpf_session::RpfEditSession;
use crate::state::{AppState, DocPayload, GateOutcome};

/// The manifest a package folder holds.
pub(crate) const MANIFEST: &str = "mod.json";

/// The folder of a package its bodies are written into.
const BODIES: &str = "bodies";

/// The bytes of a body written between two ticks of the job.
const PART: usize = 1 << 20;

/// What a package says of itself, asked once before it is made.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct About {
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) author: String,
    pub(crate) about: String,
}

/// A row an open GTA VI tree holds saved into it: its top archive as a path under the install, its
/// path one element per nesting level, and its new body.
pub(crate) struct EditedRow {
    pub(crate) archive: String,
    pub(crate) row: Vec<String>,
    pub(crate) body: Arc<Vec<u8>>,
}

/// The packages a GTA VI install is brought to, as the Mods panel lists and orders them.
#[derive(Default)]
pub(crate) struct Gta6Mods {
    /// The install the list below was read for.
    pub(crate) read_for: Option<PathBuf>,
    /// The package folders read, in order, the later winning a row two change.
    pub(crate) folders: Vec<PathBuf>,
    /// The package each folder of `folders` holds, in the same order.
    pub(crate) packages: Vec<ModPackage>,
    /// Folders listed whose package did not read, and why.
    pub(crate) unread: Vec<(PathBuf, String)>,
    /// The rows more than one package of the list changes.
    pub(crate) conflicts: Vec<Conflict>,
    /// What the install holds installed now, or why that did not read.
    pub(crate) installed: Option<Result<Installed, String>>,
    /// The edited rows a package is being asked about, while its question is open.
    pub(crate) asking: Option<usize>,
    /// What the last package made said of itself, offered again.
    pub(crate) about: About,
    /// The question whose yes alone touches the game folder.
    pub(crate) question: Option<super::mod_package_install::Apply>,
    pub(super) running: Option<Arc<Running>>,
    /// The rows the installed packages changed, as the last comparison with the kept originals found them.
    pub(crate) changes: Option<or_cli::Gta6ModChanges>,
}

impl crate::state::panel_state::PanelState for Gta6Mods {
    const KEY: &'static str = "gta6_mod_packages";
}

/// How a package job ended.
pub(super) enum Ended {
    /// A package of `count` rows was written into `dir`.
    Made { dir: PathBuf, count: usize },
    /// The install at `install` was brought to `count` packages: `patched` archives put in place as
    /// patched copies, and `restored` put back to their originals.
    Applied {
        install: PathBuf,
        count: usize,
        patched: usize,
        restored: usize,
    },
    /// The archives the installed packages changed were compared with their kept originals.
    Compared(or_cli::Gta6ModChanges),
    /// The job was stopped.
    Stopped,
    /// The job was refused, saying why.
    Failed(String),
}

/// A package job running: what it does, its stop, how far it has got, and how it ended.
pub(super) struct Running {
    doing: String,
    pub(super) cancel: Cancel,
    pub(super) progress: Progress,
    ended: Mutex<Option<Ended>>,
}

impl Running {
    pub(super) fn new(doing: String) -> Arc<Self> {
        Arc::new(Self {
            doing,
            cancel: Cancel::new(),
            progress: Progress::new(),
            ended: Mutex::new(None),
        })
    }

    pub(super) fn end(&self, ended: Ended) {
        *self.ended.lock().unwrap_or_else(|p| p.into_inner()) = Some(ended);
    }

    fn take_ended(&self) -> Option<Ended> {
        self.ended.lock().unwrap_or_else(|p| p.into_inner()).take()
    }

    /// The tick a job's worker hands its write: records the bytes done, `false` once stopped.
    pub(super) fn tick(&self, done: u64, total: u64) -> bool {
        self.progress.reached(done, total);
        !self.cancel.is_set()
    }
}

/// Where a walk of a tree is: the top archive's path under the install (`None` where it is not
/// under it) and file name, the rows above, and the archive whose rows these are.
#[derive(Clone)]
struct At {
    archive: Option<String>,
    file: String,
    row: Vec<String>,
    id: ArchiveId,
}

/// `path` under the folder `install`, with forward slashes; `None` where it is not under it.
fn under(install: &Path, path: &Path) -> Option<String> {
    let rest = path
        .strip_prefix(install)
        .ok()
        .map(Path::to_path_buf)
        .or_else(|| {
            let (install, path) = (install.canonicalize().ok()?, path.canonicalize().ok()?);
            path.strip_prefix(install).ok().map(Path::to_path_buf)
        })?;
    let parts: Vec<String> = (rest.components())
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Whether `path` is the folder `root` or lies under it, as spelled or once both are resolved.
pub(crate) fn inside(root: &Path, path: &Path) -> bool {
    let same = |a: &Path, b: &Path| {
        a == b || (a.canonicalize().ok()).is_some_and(|a| b.canonicalize().is_ok_and(|b| a == b))
    };
    same(root, path) || under(root, path).is_some()
}

/// Why a write into `folder`, which is in a game folder, is refused.
pub(crate) fn in_game_folder(folder: &Path) -> String {
    tr!(
        "{folder} is in the game folder, and OpenRage writes there only when it installs a mod package",
        folder = folder.display()
    )
}

/// A row's part as a package names it: `hash_` and the 16 hex digits of the entry's name hash,
/// which the install matches whatever name, numbering or extension the tree shows the row by.
pub(super) fn row_part(archive: &or_io::container::rpf::RpfArchive, entry: u32) -> Option<String> {
    Some(format!("hash_{:016x}", archive.rpf9_row(entry)?.name64))
}

/// The rows of `session` saved into their tree under the GTA VI install at `install`, and why each
/// edited row that a package cannot name is left out.
pub(crate) fn edited_rows(
    session: &RpfEditSession,
    install: &Path,
) -> (Vec<EditedRow>, Vec<String>) {
    let mut found = (Vec::new(), Vec::new());
    walk(session, session.root_id(), None, install, &mut found);
    found
}

/// The walk of a top GTA VI archive `id` of `session`; `None` for an archive of any other kind.
fn top(session: &RpfEditSession, id: ArchiveId, install: &Path) -> Option<At> {
    let archive = &session.archive(id)?.archive;
    if archive.version != RpfVersion::Rpf9 {
        return None;
    }
    let path = archive.path()?;
    Some(At {
        archive: under(install, path),
        file: crate::state::jobs::file_name(path),
        row: Vec::new(),
        id,
    })
}

fn walk(
    session: &RpfEditSession,
    id: RpfNodeId,
    at: Option<&At>,
    install: &Path,
    found: &mut (Vec<EditedRow>, Vec<String>),
) {
    let Some(node) = session.node(id) else {
        return;
    };
    let inner: Option<At> = match (&node.backing, at) {
        (
            RpfNodeBacking::ArchiveFile {
                archive_id,
                entry_index,
                override_bytes: Some(body),
            },
            Some(at),
        ) => {
            let name = (session.archive(at.id))
                .filter(|_| *archive_id == at.id)
                .and_then(|slot| row_part(&slot.archive, *entry_index));
            match (name, &at.archive) {
                (Some(name), Some(archive)) => {
                    let mut row = at.row.clone();
                    row.push(name);
                    found.0.push(EditedRow {
                        archive: archive.clone(),
                        row,
                        body: Arc::clone(body),
                    });
                }
                (Some(_), None) => found.1.push(tr!(
                    "{name} is in {file}, which is not under the GTA VI install {install}, so a package cannot name its archive",
                    name = node.name,
                    file = at.file,
                    install = install.display()
                )),
                (None, _) => found.1.push(tr!(
                    "{name} is moved in from another archive, and a package names only the rows an archive holds",
                    name = node.name
                )),
            }
            return;
        }
        (RpfNodeBacking::InMemoryFile { .. } | RpfNodeBacking::DiskFile { .. }, Some(_)) => {
            found.1.push(tr!(
                "{name} is added to the archive, and a package replaces only the rows an archive holds",
                name = node.name
            ));
            return;
        }
        (RpfNodeBacking::ArchiveFile { .. } | RpfNodeBacking::InMemoryFile { .. }, _)
        | (RpfNodeBacking::DiskFile { .. }, None) => return,
        // A top archive of any other kind is no GTA VI tree's.
        (RpfNodeBacking::ArchiveDir { archive_id }, None)
        | (
            RpfNodeBacking::Archive {
                archive_id: Some(archive_id),
                source: ArchiveSource::Disk(Some(_)),
                ..
            },
            None,
        ) => match top(session, *archive_id, install) {
            Some(top) => Some(top),
            None => return,
        },
        (
            RpfNodeBacking::Archive {
                archive_id: Some(archive_id),
                source:
                    ArchiveSource::Nested {
                        parent_archive_id,
                        parent_entry_index,
                        ..
                    },
                ..
            },
            Some(at),
        ) if *parent_archive_id == at.id => {
            let name = (session.archive(at.id))
                .and_then(|slot| row_part(&slot.archive, *parent_entry_index));
            let Some(name) = name else {
                return;
            };
            let mut row = at.row.clone();
            row.push(name);
            Some(At {
                row,
                id: *archive_id,
                ..at.clone()
            })
        }
        // An archive not opened holds no edit, and one inside any other kind of archive is no GTA VI tree's.
        (RpfNodeBacking::Archive { .. }, _) => return,
        (_, at) => at.cloned(),
    };
    for child in session.children_of(id) {
        walk(session, child, inner.as_ref(), install, found);
    }
}

/// The file of a package that holds the body of the `at`th row, `row`.
fn body_name(at: usize, row: &[String]) -> String {
    let leaf = (row.last())
        .and_then(|r| r.rsplit(['/', '\\']).next())
        .filter(|l| !l.is_empty())
        .unwrap_or("body");
    let leaf: String = (leaf.chars())
        .map(|c| match c.is_ascii_alphanumeric() || "._-".contains(c) {
            true => c,
            false => '_',
        })
        .collect();
    format!("{BODIES}/{at:04}_{leaf}")
}

/// Write `rows` as a package into the folder `dir` with its `mod.json`, telling `tick` the bytes
/// written of all; the number of rows. `false` from `tick` stops it, and a stopped or refused write
/// removes what it wrote.
pub(crate) fn write_package(
    dir: &Path,
    about: &About,
    rows: &[EditedRow],
    tick: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<usize, String> {
    if dir.join(MANIFEST).exists() {
        return Err(tr!(
            "{folder} already holds a mod.json, and a package is written only into a folder that holds none",
            folder = dir.display()
        ));
    }
    let bodies = dir.join(BODIES);
    if bodies.exists() {
        return Err(tr!(
            "{folder} exists, and a package writes its bodies only into a new folder",
            folder = bodies.display()
        ));
    }
    std::fs::create_dir_all(&bodies).map_err(|e| format!("{}: {e}", bodies.display()))?;
    let written = write_bodies(dir, about, rows, tick);
    if written.is_err() {
        // Neither existed before the write, so each is the write's own.
        let _ = std::fs::remove_dir_all(&bodies);
        let _ = std::fs::remove_file(dir.join(MANIFEST));
    }
    written
}

fn write_bodies(
    dir: &Path,
    about: &About,
    rows: &[EditedRow],
    tick: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<usize, String> {
    let stopped = || tr!("the package was stopped, and what it wrote is removed").to_string();
    let total: u64 = rows.iter().map(|r| r.body.len() as u64).sum();
    let mut done = 0u64;
    let mut files = Vec::with_capacity(rows.len());
    for (at, row) in rows.iter().enumerate() {
        let body = body_name(at, &row.row);
        let path = dir.join(&body);
        let mut file = (OpenOptions::new().write(true).create_new(true))
            .open(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        for part in row.body.chunks(PART) {
            if !tick(done, total) {
                return Err(stopped());
            }
            (file.write_all(part)).map_err(|e| format!("{}: {e}", path.display()))?;
            done += part.len() as u64;
        }
        file.flush()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        files.push(ModFile {
            archive: row.archive.clone(),
            row: row.row.clone(),
            body,
        });
    }
    if !tick(done, total) {
        return Err(stopped());
    }
    let package = ModPackage {
        name: about.name.trim().to_owned(),
        version: about.version.trim().to_owned(),
        author: about.author.trim().to_owned(),
        about: about.about.trim().to_owned(),
        files,
    };
    package.write(dir).map_err(|e| e.to_string())?;
    Ok(rows.len())
}

impl AppState {
    /// The GTA VI install whose packages the Mods panel lists: the active game's, where it is a build of GTA VI.
    pub(crate) fn gta6_mods_install(&self) -> Option<PathBuf> {
        let game = self.prefs.active_game.filter(|g| g.is_gta_vi())?;
        self.prefs.game_paths.get(game).cloned()
    }

    /// Every row saved into an open GTA VI tree under the install at `install`, and why each edited
    /// row left out is.
    fn gta6_edited_rows(&self, install: &Path) -> (Vec<EditedRow>, Vec<String>) {
        let mut all = (Vec::new(), Vec::new());
        for doc in &self.documents {
            if let DocPayload::Rpf(rpf) = &doc.payload {
                let (rows, left) = edited_rows(&rpf.session, install);
                all.0.extend(rows);
                all.1.extend(left);
            }
        }
        // A row edited in two trees of one archive is packaged once, as the first tree holds it.
        let mut seen = std::collections::HashSet::new();
        (all.0).retain(|r| seen.insert((r.archive.to_lowercase(), r.row.clone())));
        all
    }

    /// Whether a package job runs, saying so where one does.
    pub(super) fn gta6_package_job_runs(&mut self) -> bool {
        let runs = (self.panels.get::<Gta6Mods>()).is_some_and(|m| m.running.is_some());
        if runs {
            self.show_error_toast(tr!(
                "A mod package job is running: this waits until it ends"
            ));
        }
        runs
    }

    /// The edited rows a package would hold, or why there are none, said as an error; with `say_left`,
    /// each edited row left out is said too.
    fn gta6_package_rows(&mut self, say_left: bool) -> Option<Vec<EditedRow>> {
        let Some(install) = self.gta6_mods_install() else {
            self.show_error_toast(tr!(
                "Choose a GTA VI install first: a package names each archive by its path in the install"
            ));
            return None;
        };
        let (rows, left) = self.gta6_edited_rows(&install);
        if !rows.is_empty() {
            if say_left && !left.is_empty() {
                self.show_info_toast(tr!(
                    "Left out of the package: {reasons}",
                    reasons = left.join("; ")
                ));
            }
            return Some(rows);
        }
        let why = match left.is_empty() {
            true => tr!("No row of an open GTA VI archive is saved into its tree, so there is nothing to package: save an edited document into its row first").to_string(),
            false => tr!("No edited row can be packaged: {reasons}", reasons = left.join("; ")),
        };
        self.show_error_toast(why);
        None
    }

    /// Ask what the package of the edits says of itself, where rows are saved into a GTA VI tree.
    pub(crate) fn ask_gta6_package(&mut self) {
        if self.gta6_package_job_runs() {
            return;
        }
        if let Some(rows) = self.gta6_package_rows(false) {
            self.panels.get_or_default_mut::<Gta6Mods>().asking = Some(rows.len());
        }
    }

    /// Make the package of the edits, which says `about` of itself, into a folder the user picks.
    pub(crate) fn make_gta6_package(&mut self, about: About) {
        let mods = self.panels.get_or_default_mut::<Gta6Mods>();
        mods.asking = None;
        mods.about = about.clone();
        let Some(dir) = file_dialogs::pick_folder(tr!("Folder of the mod package")) else {
            return;
        };
        self.make_gta6_package_in(dir, about);
    }

    /// Write the package of the edits into the folder `dir` as a listed job; false where it does not start.
    pub(crate) fn make_gta6_package_in(&mut self, dir: PathBuf, about: About) -> bool {
        if self.gta6_package_job_runs() {
            return false;
        }
        match self.gate_permits(Some(&dir)) {
            GateOutcome::Proceed => {}
            GateOutcome::Refused => return false,
            GateOutcome::Confirm(_) => {
                self.show_error_toast(in_game_folder(&dir));
                return false;
            }
        }
        let Some(rows) = self.gta6_package_rows(true) else {
            return false;
        };
        let job = Running::new(tr!(
            "Making the mod package {name}",
            name = about.name.trim()
        ));
        self.panels.get_or_default_mut::<Gta6Mods>().running = Some(Arc::clone(&job));
        std::thread::spawn(move || {
            let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let made = write_package(&dir, &about, &rows, &mut |done, total| {
                    job.tick(done, total)
                });
                match made {
                    // A stop seen after the last tick removes the package it finished.
                    Ok(_) if job.cancel.is_set() => {
                        let _ = std::fs::remove_dir_all(dir.join(BODIES));
                        let _ = std::fs::remove_file(dir.join(MANIFEST));
                        Ended::Stopped
                    }
                    _ if job.cancel.is_set() => Ended::Stopped,
                    Ok(count) => Ended::Made { dir, count },
                    Err(why) => Ended::Failed(why),
                }
            }))
            .unwrap_or_else(|_| Ended::Failed("The mod package build stopped unexpectedly".into()));
            job.end(ended);
        });
        true
    }

    /// The package job running now, as the job list draws it.
    pub(in crate::state) fn mod_package_job(&self) -> Option<RunningJob> {
        let job = self.panels.get::<Gta6Mods>()?.running.as_ref()?;
        let at = job.progress.snapshot();
        let detail = match at.total {
            0 => String::new(),
            _ => tr!(
                "{done} of {total}",
                done = or_job::human_bytes(at.attempted),
                total = or_job::human_bytes(at.total)
            ),
        };
        Some(RunningJob {
            kind: JobKind::ModPackage,
            doing: job.doing.clone(),
            fraction: (at.total > 0).then(|| at.fraction()),
            detail,
            stopping: job.cancel.is_set(),
        })
    }

    /// Stop the package job running: it ends at its next part, leaving no package it was making.
    pub(in crate::state) fn stop_mod_package(&mut self) -> bool {
        if let Some(job) = (self.panels.get::<Gta6Mods>()).and_then(|m| m.running.as_ref()) {
            job.cancel.set();
        }
        false
    }

    /// Say how the package job ended, once it has.
    pub(in crate::state) fn poll_mod_packages(&mut self) {
        let Some(job) = (self.panels.get::<Gta6Mods>()).and_then(|m| m.running.clone()) else {
            return;
        };
        let Some(ended) = job.take_ended() else {
            return;
        };
        self.panels.get_or_default_mut::<Gta6Mods>().running = None;
        let kind = JobKind::ModPackage;
        match ended {
            Ended::Made { dir, count } => {
                let said = tr_n!(
                    "{folder} holds a mod package of {count} row: its new body and a mod.json naming its archive and row. Nothing in the game folder is written.",
                    "{folder} holds a mod package of {count} rows: their new bodies and a mod.json naming each one's archive and row. Nothing in the game folder is written.",
                    count,
                    folder = dir.display()
                );
                self.jobs
                    .record(kind, Outcome::Done(Then::OpenFolder(dir)), said.clone());
                self.show_toast(said);
            }
            Ended::Applied {
                install,
                count,
                patched,
                restored,
            } => {
                self.refresh_gta6_packages();
                // The installer moved files of the folder, so an open listing of it is read again.
                let listings: Vec<_> = (self.documents.iter())
                    .filter(|d| d.path.as_deref() == Some(install.as_path()))
                    .filter_map(|d| match &d.payload {
                        DocPayload::Rpf(rpf) => Some((d.id, rpf.session.root_id())),
                        _ => None,
                    })
                    .collect();
                for (doc, root) in listings {
                    if let Err(why) = self.refresh_folder(doc, root) {
                        tracing::warn!("the game folder's listing could not be read again: {why}");
                    }
                }
                let said = match count {
                    0 => tr_n!(
                        "Every mod package is taken out of the game folder at {install}: {count} archive put back to its original.",
                        "Every mod package is taken out of the game folder at {install}: {count} archives put back to their originals.",
                        restored,
                        install = install.display()
                    ),
                    _ => tr_n!(
                        "The game folder at {install} holds {count} mod package as listed: {patched} archive(s) put in place as patched copies, {restored} put back to the original. OpenRage has made no run of the game with them.",
                        "The game folder at {install} holds {count} mod packages as listed: {patched} archive(s) put in place as patched copies, {restored} put back to the original. OpenRage has made no run of the game with them.",
                        count,
                        install = install.display(),
                        patched = patched,
                        restored = restored
                    ),
                };
                self.jobs
                    .record(kind, Outcome::Done(Then::Nothing), said.clone());
                self.show_toast(said);
            }
            Ended::Compared(changes) => self.gta6_mods_compared(changes),
            Ended::Stopped => {
                self.refresh_gta6_packages();
                let said = tr!("The mod package job was stopped");
                self.jobs
                    .record(kind, Outcome::Stopped(Then::Nothing), said);
            }
            Ended::Failed(why) => {
                self.refresh_gta6_packages();
                self.show_error_toast(tr!(
                    "The mod package job was refused: {reason}",
                    reason = why
                ));
                self.jobs.record(kind, Outcome::Failed, why);
            }
        }
    }
}

#[cfg(test)]
#[path = "mod_package_tests.rs"]
mod tests;
