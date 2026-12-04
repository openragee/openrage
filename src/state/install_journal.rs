//! The install journal as the app opens it: the History panel's list of the active install's steps,
//! and the undo it asks for.
//!
//! ⚠ A journal is opened for one action and dropped: while one is open its install's journal is
//! locked, and the overlay copy's worker opens its own.

use std::path::{Path, PathBuf};

use or_project::install_journal::{InstallJournal, JournalStep, StepId, JOURNAL_DIR};
use or_title::OVERLAY_DIR;

use super::{AppState, GateOutcome};

/// The steps of one install's journal, as last read.
#[derive(Debug, Clone)]
pub struct InstallHistory {
    pub root: PathBuf,
    pub steps: Result<Vec<JournalStep>, String>,
}

impl AppState {
    /// Read the active install's journal again.
    pub fn refresh_install_history(&mut self) {
        self.bg.mod_manager.history = self.prefs.active_game_root().cloned().map(|root| {
            // Looking writes nothing: an install OpenRage never wrote into gets no journal folder.
            let none_yet = !root.join(".openrage").join(JOURNAL_DIR).is_dir();
            let steps = if none_yet {
                Ok(Vec::new())
            } else {
                InstallJournal::open(&root)
                    .map(|journal| journal.steps().to_vec())
                    .map_err(|e| e.to_string())
            };
            InstallHistory { root, steps }
        });
    }

    /// Undo the active install's newest step, or with `to` every step back to it, that one included.
    pub fn undo_install_steps(&mut self, to: Option<StepId>) {
        let Some(root) = self.prefs.active_game_root().cloned() else {
            return;
        };
        // ⚠ Asks about the `mods` folder, as Enable and Disable of a mod do: what the journal moves
        // is the user's own mods and plugins.
        if !matches!(
            self.gate_permits(Some(&root.join(OVERLAY_DIR))),
            GateOutcome::Proceed
        ) {
            return;
        }
        let Some(mut journal) = self.open_install_journal(&root) else {
            return;
        };
        let undoing: Vec<&JournalStep> = (journal.steps().iter().rev())
            .take_while(|s| to.is_none_or(|id| s.id >= id))
            .take(if to.is_none() { 1 } else { usize::MAX })
            .collect();
        let held = undoing
            .iter()
            .flat_map(|step| &step.paths)
            .find_map(|path| self.install_path_held(path).err());
        if let Some(why) = held {
            drop(journal);
            self.show_error_toast(why);
            return;
        }
        let undone = match to {
            Some(id) => journal.undo_to(id),
            None => journal.undo_last().map(|step| step.into_iter().collect()),
        };
        drop(journal);
        match undone {
            Ok(steps) if steps.is_empty() => self.show_info_toast(tr!("Nothing to undo")),
            Ok(steps) => {
                let labels: Vec<&str> = steps.iter().map(|s| s.label.as_str()).collect();
                self.show_info_toast(tr_n!(
                    "Undone: {labels}",
                    "Undone {count} steps: {labels}",
                    steps.len(),
                    labels = labels.join("; ")
                ));
            }
            Err(e) => self.show_error_toast(e.to_string()),
        }
        self.after_install_write(&root);
    }

    /// Everything read from the install's folder, read again after a write into it.
    pub(super) fn after_install_write(&mut self, root: &Path) {
        self.recheck_overlay_loader(root);
        self.refresh_mods();
        self.refresh_install_history();
    }

    /// The journal of `root`, or `None` with a toast saying why it did not open.
    pub(super) fn open_install_journal(&mut self, root: &Path) -> Option<InstallJournal> {
        match InstallJournal::open(root) {
            Ok(journal) => Some(journal),
            Err(e) => {
                self.show_error_toast(e.to_string());
                None
            }
        }
    }

    /// Why `path` cannot be moved now, if a tab or a job holds something under it.
    pub(super) fn install_path_held(&self, path: &Path) -> Result<(), String> {
        if let Some(open) =
            (self.documents.iter()).find(|d| d.path.as_deref().is_some_and(|p| p.starts_with(path)))
        {
            return Err(tr!(
                "{file_name} is open in a tab; close it first",
                file_name = open.file_name()
            ));
        }
        self.no_job_holds(path, tr!("move it"))
    }
}
