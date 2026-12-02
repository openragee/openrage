//! The import job of a content that keeps its sources in a folder of its own (particles, weapons): game files made sources of the pack
//! one at a time, or one new source, as the import worker runs them, so each is one step of History that Undo takes back with the
//! sources it made and the place they had in the pack, and Redo makes again.
//!
//! ⚠ A pack's model (`effects.json`, `weapons.json`) is not part of the project file, so the History does not hold it: what Undo takes
//! away is the source folders, and this puts the model right after (`forget_removed_pack_sources`), as Redo puts it right after the
//! folders come back (`adopt_restored_pack_sources`).

use std::path::{Path, PathBuf};

use or_project::ModuleKind;
use or_source::game_import::{tree_digest, Created, FileReport, LeftOut, Report, Verdict, Watch};

use crate::state::AppState;

/// How many files a stopped import lists as not reached, as `or_source::game_import` lists them.
const LISTED: usize = 1_000;

/// What the job does to the pack.
pub(super) enum PackJob {
    /// Make a source of each of these game files, which join the set `into` names where the content has sets.
    Add {
        files: Vec<PathBuf>,
        into: Option<String>,
    },
    /// Make one new source called this.
    New(String),
}

/// Run `job` on the pack of the `kind` of content in `folder`.
pub(super) fn run(kind: &ModuleKind, folder: &Path, job: PackJob, watch: &Watch<'_>) -> Report {
    match (kind, job) {
        (ModuleKind::Particles, PackJob::Add { files, .. }) => {
            super::particles::add_to_pack(folder, &files, watch)
        }
        (ModuleKind::Particles, PackJob::New(name)) => super::particles::new_in_pack(folder, &name),
        (ModuleKind::Weapons, PackJob::Add { files, .. }) => {
            super::weapons::add_to_pack(folder, &files, watch)
        }
        (ModuleKind::Maps, PackJob::Add { files, into }) => {
            super::maps::add_to_pack(folder, &files, into.as_deref(), watch)
        }
        (ModuleKind::Weapons, PackJob::New(name)) => super::weapons::new_in_pack(folder, &name),
        (other, _) => {
            let mut report = Report::default();
            report
                .notes
                .push(format!("{other:?} content has no import job"));
            report
        }
    }
}

/// Run `one` for each of `files` with its name, stopping between files when the watch says so; what was made stays and the rest is listed.
pub(super) fn each_file(
    files: &[PathBuf],
    watch: &Watch<'_>,
    mut one: impl FnMut(&Path, &str, &mut Report),
) -> Report {
    let mut report = Report::default();
    for (done, path) in files.iter().enumerate() {
        if watch.cancelled.is_some_and(|stop| stop()) {
            let rest = &files[done..];
            report.cancelled = true;
            report.notes.push(format!(
                "Stopped after {done} of {} file(s): the {} not reached were not imported; the first {} are listed",
                files.len(),
                rest.len(),
                rest.len().min(LISTED)
            ));
            report
                .left_out
                .extend(rest.iter().take(LISTED).map(|left| LeftOut {
                    path: left.display().to_string(),
                    why: "was not reached before the import was stopped".to_string(),
                }));
            break;
        }
        let name =
            (path.file_name()).map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        if let Some(say) = watch.progress {
            say(done, files.len(), &name);
        }
        one(path, &name, &mut report);
    }
    report
}

/// The source folder `dir` that the file `input` became.
pub(super) fn made(report: &mut Report, input: &str, dir: PathBuf) {
    match tree_digest(&dir) {
        Ok(digest) => {
            let source = dir
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            report.files.push(FileReport {
                input: input.to_string(),
                verdict: Verdict::Made {
                    folder: dir.clone(),
                },
                reason: format!("became {source}"),
            });
            report.created.push(Created { path: dir, digest });
        }
        Err(e) => report.notes.push(format!(
            "{} was made but cannot be read, so Undo cannot take it back: {e}",
            dir.display()
        )),
    }
}

/// The file `input` that could not become a source, and why.
pub(super) fn refused(report: &mut Report, input: &str, why: String) {
    report.files.push(FileReport {
        input: input.to_string(),
        verdict: Verdict::Refused,
        reason: why,
    });
}

/// The source folders of `folder` named in `paths`: only a direct child with a `.src` name is one a pack holds.
pub(super) fn pack_sources<'p>(
    folder: &Path,
    paths: impl IntoIterator<Item = &'p PathBuf>,
) -> Vec<String> {
    paths
        .into_iter()
        .filter_map(|path| {
            let inside = path.strip_prefix(folder).ok()?.to_str()?;
            (inside.to_ascii_lowercase().ends_with(".src") && !inside.contains(['/', '\\']))
                .then(|| inside.to_string())
        })
        .collect()
}

/// The files under `paths`: a folder is walked for the files in it, a bounded way down.
pub(super) fn files_under(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    const DEPTH: usize = 8;
    const FILES: usize = 2000;
    fn walk(path: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        if out.len() >= FILES {
            return;
        }
        if path.is_dir() {
            if depth == 0 {
                return;
            }
            let mut entries: Vec<PathBuf> = std::fs::read_dir(path)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .collect();
            entries.sort();
            for entry in entries {
                walk(&entry, depth - 1, out);
            }
        } else {
            out.push(path.to_path_buf());
        }
    }
    let mut out = Vec::new();
    for path in paths {
        walk(&path, DEPTH, &mut out);
    }
    out
}

impl AppState {
    /// Shared scaffolding for adding a maps/weapons/particles content module to the open project.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn add_workbench_module(
        &mut self,
        base_id: &str,
        model_file: &str,
        make_module: impl FnOnce(&str) -> or_project::Module,
        start_module: impl FnOnce(
            &Path,
            &or_project::Module,
        ) -> Result<(), or_project::content::folder::FolderError>,
        select_module: impl FnOnce(&mut Self, String),
        step_label: impl FnOnce(&str) -> String,
        workspace: crate::state::Workspace,
        toast: String,
    ) {
        if self.refused_as_read_only() {
            return;
        }
        let Some(project) = self.project_path.clone() else {
            return;
        };
        let taken: Vec<&str> = (self.project_carried.container.modules.iter())
            .map(|m| m.id.as_str())
            .collect();
        let id = super::commands::unique(base_id, taken.into_iter());
        let module = make_module(&id);
        let project_root = or_project::project_folder(&project);
        let folder = project_root.join(&id);
        let refused = or_project::links::refuse_write(
            &self.project_carried.container,
            &project,
            &folder.join(model_file),
        );
        if let Err(why) = refused {
            self.show_error_toast(why.to_string());
            return;
        }
        if let Err(why) = start_module(&project_root, &module) {
            self.show_error_toast(why.to_string());
            return;
        }
        let container = &mut self.project_carried.container;
        container.modules.push(module);
        for output in &mut container.outputs {
            output.take.push(id.clone());
        }
        self.workbench.want_scan();
        select_module(self, id.clone());
        self.record_step(step_label(&id));
        self.active_workspace = workspace;
        self.show_toast(toast);
    }

    /// Resolve the writable module folder for a content kind (`Maps`, `Weapons`, or `Particles`).
    pub(super) fn workbench_folder_to_write<E: std::fmt::Display>(
        &mut self,
        kind: or_project::ModuleKind,
        chosen: Option<String>,
        missing_warning: String,
        linked_warning: String,
        resolve_folder: impl FnOnce(&Path, &or_project::Module) -> Result<PathBuf, E>,
    ) -> Option<(String, PathBuf)> {
        if self.refused_as_read_only() {
            return None;
        }
        // ⚠ The content as the project file states it, not as the scan read it: a pack just made has not been scanned yet.
        let modules = &self.project_carried.container.modules;
        let module = chosen
            .as_deref()
            .and_then(|id| modules.iter().find(|m| m.id == id && m.kind == kind))
            .or_else(|| modules.iter().find(|m| m.kind == kind));
        let (Some(module), Some(project)) = (module, self.project_path.as_ref()) else {
            self.show_warning_toast(missing_warning);
            return None;
        };
        if module.is_link() {
            self.show_warning_toast(linked_warning);
            return None;
        }
        match resolve_folder(&or_project::project_folder(project), module) {
            Ok(folder) => Some((module.id.clone(), folder)),
            Err(why) => {
                self.show_error_toast(why.to_string());
                None
            }
        }
    }

    /// A source folder that Undo took away is no source of the pack that named it: each pack goes back to what it held before.
    pub(super) fn forget_removed_pack_sources(&mut self, created: &[Created]) {
        self.forget_removed_particle_sources(created);
        self.forget_removed_weapon_sources(created);
        self.forget_removed_map_sources(created);
    }

    /// A source folder that Redo put back is a source of its pack again.
    pub(super) fn adopt_restored_pack_sources(&mut self, restored: &[PathBuf]) {
        self.adopt_restored_particle_sources(restored);
        self.adopt_restored_weapon_sources(restored);
        self.adopt_restored_map_sources(restored);
    }
}
