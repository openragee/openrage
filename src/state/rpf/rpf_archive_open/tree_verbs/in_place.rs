//! Save of a GTA VI archive of the install into itself: the tree's edits rebuilt into a staged file
//! beside it, read back, then moved into place by the install's journal, which keeps the original
//! for History to put back. The rebuilt table's signature no longer matches, so the game loads it
//! only through OpenRage's mod loader, which a question says before the first such save.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use or_io::container::rpf::{Gta6Mount, GtaViKeys};
use or_project::install_journal::InstallJournal;

use super::plan_job::{self, Unplanned};
use super::{adopt, lock, top_rpf9, tree_edits, tree_writer, write_plan, Edit};
use crate::state::document::DocumentId;
use crate::state::jobs::{file_name, JobKind, Outcome, Then};
use crate::state::rpf::Rpf9Session;
use crate::state::{AppState, DocPayload};

/// How a save in place ended: its document, the edit it was at, the archive, and the archive read
/// back where it reopens, or why nothing was replaced.
pub(super) type Ended = (
    DocumentId,
    u64,
    PathBuf,
    Result<Option<adopt::Reopened>, Unplanned>,
);

/// What the question before a save in place was answered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum InPlaceAnswer {
    /// Save in place; `dont_ask_again` keeps the question from being asked again.
    Proceed {
        dont_ask_again: bool,
    },
    /// Save a patched copy instead, which keeps the table's signature where every edit fits.
    KeepSignature,
    Cancel,
}

/// `archive` with `suffix` added to its whole name.
fn beside(archive: &Path, suffix: &str) -> PathBuf {
    let mut name = archive.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Refuse `file` unless it opens through the RPF9 reader with `keys`.
fn reads_back(file: &Path, keys: &GtaViKeys) -> Result<(), String> {
    let opened = File::open(file)
        .map_err(|e| e.to_string())
        .and_then(|mut f| Gta6Mount::open_root(&mut f, keys).map_err(|e| e.to_string()));
    opened.map(drop).map_err(|reason| {
        tr!(
            "{file} does not read back as a GTA VI archive: {reason}",
            file = file.display().to_string(),
            reason = reason
        )
    })
}

/// Rebuild the archive at `source` with `edits` made into `<source>.openrage-new`, read it back,
/// then have the journal of the install at `root` move it into place and keep the original.
fn write_in_place(
    rpf9: &Rpf9Session,
    source: &Path,
    root: &Path,
    edits: &[Edit],
    keys: &GtaViKeys,
) -> Result<(), Unplanned> {
    let staged = beside(source, ".openrage-new");
    let partial = beside(source, ".openrage-new.partial");
    // Only this save names its files so, so one left by a save that died is its own to remove.
    for stale in [&partial, &staged] {
        let _ = std::fs::remove_file(stale);
    }
    plan_job::tracked_write(rpf9, source, &partial, |_| {
        let (writer, _, _) = tree_writer(source, edits, keys)?;
        write_plan(&writer, source, &partial, keys)?;
        reads_back(&partial, keys).inspect_err(|_| {
            let _ = std::fs::remove_file(&partial);
        })
    })?;
    if let Err(e) = std::fs::rename(&partial, &staged) {
        let _ = std::fs::remove_file(&partial);
        return Err(Unplanned::Refused(format!("{}: {e}", staged.display())));
    }
    let label = tr!("Save {file} in place", file = file_name(source));
    let replaced = InstallJournal::open(root)
        .and_then(|mut journal| journal.replace(source, &staged, &label).map(drop))
        .map_err(|e| e.to_string());
    if let Err(why) = replaced {
        let _ = std::fs::remove_file(&staged);
        return Err(Unplanned::Refused(why));
    }
    Ok(())
}

impl AppState {
    /// The archive of the GTA VI tree `doc_id` and the root of the GTA VI install it is in; `None`
    /// for any other document, and for an archive outside a GTA VI install.
    pub(crate) fn gta6_in_place_target(&self, doc_id: DocumentId) -> Option<(PathBuf, PathBuf)> {
        let DocPayload::Rpf(rpf) = &self.document(doc_id)?.payload else {
            return None;
        };
        let source = top_rpf9(&rpf.session)?.path()?.to_path_buf();
        let game = crate::state::retail::game_of(&source, &self.prefs)?;
        if !game.is_gta_vi() {
            return None;
        }
        let root = crate::state::retail::install_root_of(&source, &self.prefs)?.to_path_buf();
        Some((source, root))
    }

    /// Save the GTA VI tree `doc_id` into its archive of the install, asking first unless the
    /// preferences say not to; false for any other document, which is left to its own save.
    pub(crate) fn save_gta6_tree_in_place(&mut self, doc_id: DocumentId) -> bool {
        let rpf9 = self.gta6.rpf9.clone();
        self.in_place_or_ask(doc_id, move || {
            crate::state::rpf9_scan::rpf9_table::keys(&rpf9)
        })
    }

    fn in_place_or_ask(
        &mut self,
        doc_id: DocumentId,
        keys: impl FnOnce() -> Result<Arc<GtaViKeys>, String> + Send + 'static,
    ) -> bool {
        if self.gta6_in_place_target(doc_id).is_none() {
            return false;
        }
        if self.prefs.skip_gta6_in_place_warning {
            self.save_in_place_with(doc_id, keys);
        } else {
            *lock(&self.gta6.rpf9.tree_verbs.in_place_asked) = Some(doc_id);
        }
        true
    }

    /// The name of the archive whose save in place waits on its question.
    pub(crate) fn gta6_in_place_question(&self) -> Option<String> {
        let asked = *lock(&self.gta6.rpf9.tree_verbs.in_place_asked);
        let (source, _) = self.gta6_in_place_target(asked?)?;
        Some(file_name(&source))
    }

    /// Answer the question before a save in place.
    pub(crate) fn answer_gta6_in_place(&mut self, answer: InPlaceAnswer) {
        let rpf9 = self.gta6.rpf9.clone();
        self.answer_in_place_with(answer, move || {
            crate::state::rpf9_scan::rpf9_table::keys(&rpf9)
        });
    }

    fn answer_in_place_with(
        &mut self,
        answer: InPlaceAnswer,
        keys: impl FnOnce() -> Result<Arc<GtaViKeys>, String> + Send + 'static,
    ) {
        let Some(doc_id) = lock(&self.gta6.rpf9.tree_verbs.in_place_asked).take() else {
            return;
        };
        match answer {
            InPlaceAnswer::Proceed { dont_ask_again } => {
                if dont_ask_again {
                    self.prefs.skip_gta6_in_place_warning = true;
                    crate::state::prefs::save_prefs(&self.prefs);
                }
                self.save_in_place_with(doc_id, keys);
            }
            InPlaceAnswer::KeepSignature => {
                self.plan_gta6_tree_save(doc_id);
            }
            InPlaceAnswer::Cancel => {}
        }
    }

    /// Rebuild the tree `doc_id` into its archive of the install on a worker; false, said, where it
    /// cannot start.
    fn save_in_place_with(
        &mut self,
        doc_id: DocumentId,
        keys: impl FnOnce() -> Result<Arc<GtaViKeys>, String> + Send + 'static,
    ) -> bool {
        let Some((source, root)) = self.gta6_in_place_target(doc_id) else {
            return false;
        };
        let started = match self.document(doc_id) {
            Some(doc) => match &doc.payload {
                DocPayload::Rpf(rpf) => (self.no_job_reads(&source, "save"))
                    .and_then(|()| tree_edits(&rpf.session))
                    .map(|edits| {
                        let crypto = Arc::clone(&rpf.session.crypto);
                        (edits, crypto, adopt::listed(&rpf.session), doc.history.at())
                    }),
                _ => return false,
            },
            None => return false,
        };
        let (edits, crypto, listed, at) = match started {
            Ok(started) => started,
            Err(why) => {
                self.show_error_toast(why);
                return false;
            }
        };
        let rpf9 = self.gta6.rpf9.clone();
        std::thread::spawn(move || {
            let said = (keys().map_err(Unplanned::Refused))
                .and_then(|keys| write_in_place(&rpf9, &source, &root, &edits, &keys))
                .map(|()| adopt::reopened(&source, crypto, &listed));
            lock(&rpf9.tree_verbs.in_place).push((doc_id, at, source, said));
        });
        true
    }

    /// Say how each save in place ended, the tree reading the archive as it now is.
    pub(super) fn poll_in_place_saves(&mut self) {
        let done: Vec<Ended> = {
            let mut ended = lock(&self.gta6.rpf9.tree_verbs.in_place);
            let (here, others): (Vec<_>, Vec<_>) = (std::mem::take(&mut *ended).into_iter())
                .partition(|(doc_id, ..)| self.document(*doc_id).is_some());
            *ended = others;
            here
        };
        for (doc_id, at, archive, said) in done {
            let file = file_name(&archive);
            let reopened = match said {
                Ok(reopened) => reopened,
                Err(Unplanned::Stopped) => {
                    let then = Outcome::Stopped(Then::Nothing);
                    self.jobs
                        .record(JobKind::Save, then, tr!("Nothing was written"));
                    continue;
                }
                Err(Unplanned::Refused(why)) => {
                    self.show_error_toast(tr!(
                        "Cannot save {file} in place: {reason}",
                        file = file,
                        reason = why
                    ));
                    self.jobs.record(JobKind::Save, Outcome::Failed, why);
                    continue;
                }
            };
            // The archive's bytes changed under the tree, so the tree must read it again whether or
            // not it was edited since the save began.
            let rpf9 = self.gta6.rpf9.clone();
            let adopted = self.document_mut(doc_id).is_some_and(|doc| {
                let adopted =
                    reopened.is_some_and(|copy| adopt::become_copy(&rpf9, doc, copy, &archive));
                if adopted {
                    doc.saved_as_of(at);
                }
                adopted
            });
            self.file_replaced(&archive);
            if !adopted {
                self.show_error_toast(tr!(
                    "{file} was saved in place but the tree could not read it again: close it and open it again before editing further.",
                    file = file
                ));
            }
            let then = archive
                .parent()
                .map_or(Then::Nothing, |dir| Then::OpenFolder(dir.to_path_buf()));
            let said = tr!(
                "{file} is saved in place as a rebuilt archive, which the game loads only through OpenRage's mod loader. The original is kept in the install's journal, and History puts it back.",
                file = file
            );
            self.jobs
                .record(JobKind::Save, Outcome::Done(then), said.clone());
            self.show_toast(said);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use or_io::container::rpf::gta6_container_write::Rpf9NewBody;

    use super::super::tests::{
        archive_of, finished, reading_with, row_holding, showing, synthetic_keys, table_form_pso,
        toasts, tree, DOC, PSO,
    };
    use super::*;
    use crate::state::prefs::Game;
    use crate::state::ToastType;

    /// Every file under `dir`, at any depth.
    fn files_under(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(at) = stack.pop() {
            for entry in std::fs::read_dir(&at).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    out.push(path);
                }
            }
        }
        out
    }

    /// An install of GTA VI at `dir` holding an archive of the PSO body, shown with that body
    /// replaced by `edited`.
    fn edited_in_install(dir: &Path, edited: Vec<u8>) -> (PathBuf, AppState) {
        let pso = (PSO.to_owned(), Rpf9NewBody::Chunked(table_form_pso()));
        let path = archive_of(dir, vec![pso]);
        let mut tree = tree(&path);
        let row = row_holding(&tree.session, &table_form_pso());
        (tree.session.set_bytes_for(row, edited)).expect("the row takes the bytes");
        let mut state = showing(path.clone(), tree);
        (state.prefs.game_paths).set(Game::GtaVI, Some(dir.to_path_buf()));
        state.prefs.skip_gta6_in_place_warning = false;
        (path, state)
    }

    #[test]
    fn a_save_in_place_asks_once_then_stages_the_rebuild_and_the_journal_keeps_the_original() {
        let _serial = crate::ui::theme::serial();
        let _reading = reading_with(synthetic_keys().expect("the synthetic snapshot parses"));
        let dir = tempfile::tempdir().expect("a scratch directory");
        let edited = b"a body of another size, rebuilt in place. ".repeat(30);
        let (path, mut state) = edited_in_install(dir.path(), edited.clone());
        let before = std::fs::read(&path).expect("the archive");

        // Save asks before anything is written.
        assert!(!state.save_active_document());
        assert_eq!(
            state.gta6_in_place_question().as_deref(),
            Some("source.rpf")
        );
        assert_eq!(std::fs::read(&path).expect("the archive"), before);
        state.answer_in_place_with(InPlaceAnswer::Cancel, synthetic_keys);
        assert_eq!(state.gta6_in_place_question(), None);
        assert_eq!(std::fs::read(&path).expect("the archive"), before);

        // Proceeding with the box ticked keeps the choice and writes in place.
        assert!(state.in_place_or_ask(DOC, synthetic_keys));
        let answer = InPlaceAnswer::Proceed {
            dont_ask_again: true,
        };
        state.answer_in_place_with(answer, synthetic_keys);
        assert!(state.prefs.skip_gta6_in_place_warning);
        finished(&mut state);
        assert!(
            crate::state::opening_an_rpf9_archive::said(
                &state,
                ToastType::Success,
                &["source.rpf", "saved in place", "mod loader", "journal"]
            ),
            "{:?}",
            toasts(&state)
        );
        let written = std::fs::read(&path).expect("the archive");
        assert_eq!(super::super::tests::body_of(&written, PSO), edited);
        let all = files_under(dir.path());
        assert!(
            !all.iter()
                .any(|p| p.to_string_lossy().contains(".openrage-new")),
            "the staged file is moved into place: {all:?}"
        );
        let journal = dir.path().join(".openrage").join("journal");
        let kept = files_under(&journal)
            .iter()
            .any(|p| std::fs::read(p).is_ok_and(|b| b == before));
        assert!(kept, "the journal keeps the original: {all:?}");

        // The choice kept, the next save asks nothing.
        state.toasts.clear();
        assert!(state.in_place_or_ask(DOC, synthetic_keys));
        assert_eq!(state.gta6_in_place_question(), None);
        finished(&mut state);
    }

    #[test]
    fn the_patched_copy_of_the_context_menu_still_writes_a_patched_copy() {
        let _serial = crate::ui::theme::serial();
        let _reading = reading_with(synthetic_keys().expect("the synthetic snapshot parses"));
        let dir = tempfile::tempdir().expect("a scratch directory");
        let mut edited = table_form_pso();
        // A byte of the checksum word, a literal either way, so the chunk keeps its size.
        let at = (edited
            .windows(4)
            .position(|w| w == [0xDE, 0xAD, 0xBE, 0xEF]))
        .expect("the checksum word");
        edited[at] = 0xDF;
        let (path, mut state) = edited_in_install(dir.path(), edited.clone());
        let before = std::fs::read(&path).expect("the archive");

        assert!(state.plan_tree_save(DOC, synthetic_keys));
        let deadline = Instant::now() + Duration::from_secs(30);
        while state.planned_save_question().is_none() {
            state.poll_archive_saves();
            assert!(Instant::now() < deadline, "the plan never arrived");
            assert!(
                !(state.toasts.iter()).any(|t| matches!(t.toast_type, ToastType::Error)),
                "{:?}",
                toasts(&state)
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let (title, _) = state.planned_save_question().expect("asked");
        assert_eq!(title, "Save a patched copy");
        // The dialog's answer, a new file, holds the plan for the save to write.
        let plan = lock(&state.gta6.rpf9.tree_verbs.asked).take();
        *lock(&state.gta6.rpf9.tree_verbs.held) = plan;
        let out = dir.path().join("copy.rpf");
        assert_eq!(
            state.save_gta6_tree_with(DOC, &out, synthetic_keys),
            Some(true)
        );
        finished(&mut state);
        assert!(
            crate::state::opening_an_rpf9_archive::said(
                &state,
                ToastType::Success,
                &["copy.rpf", "is a patched copy"]
            ),
            "{:?}",
            toasts(&state)
        );
        let copy = std::fs::read(&out).expect("the copy");
        assert_eq!(super::super::tests::body_of(&copy, PSO), edited);
        assert_eq!(std::fs::read(&path).expect("the archive"), before);
    }
}
