//! Save into a copy of the archive: a GTA VI document's edits, as its loose save writes them, put
//! in place of the entry it was read from in a new archive file, as a patched copy whose table is
//! byte-identical where the body fits its entry's chunks, else rebuilt, which the game refuses.

use std::collections::BTreeSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use or_io::container::rpf::{BodyForm, GtaViKeys, Rpf9ArchiveWriter, Rpf9Place};

use crate::platform::file_dialogs;
use crate::state::document::DocumentId;
use crate::state::extract_job::ExtractItem;
use crate::state::gta6_modding::mod_package::in_game_folder;
use crate::state::gta6_resource_save::EditedSave;
use crate::state::jobs::{JobKind, Outcome, Then};
use crate::state::rpf::Rpf9Session;
use crate::state::rpf_archive_open::tree_verbs::plan_job::{
    plan_save_with, save_tracked, Tick, Unplanned, SAVE_OPTIMAL_CAP,
};
use crate::state::rpf_archive_open::tree_verbs::{
    as_read_said, patched_said, with_kept, Replaced, Saved, Writes,
};
use crate::state::{AppState, DocPayload, Document, GateOutcome, RpfNodeBacking};

/// How a save into a copy of a document's archive ended: the document, the new file, and how it
/// was written, or why it was stopped or refused.
type Ended = (DocumentId, PathBuf, Result<Saved, Unplanned>);

/// What makes the body a save into a copy writes, on the save's worker.
type Body = Box<dyn FnOnce() -> Result<Vec<u8>, String> + Send>;

/// A save into a copy checked before its file is picked: the document, the archive copied, the
/// body's offset there, the row's name and what makes the body.
struct Pending {
    id: DocumentId,
    archive: PathBuf,
    offset: u64,
    name: Option<String>,
    body: Body,
}

#[derive(Clone, Default)]
pub(in crate::state::rpf) struct ArchiveSaveCache(Arc<Mutex<Vec<Ended>>>);

fn ended(rpf9: &Rpf9Session) -> MutexGuard<'_, Vec<Ended>> {
    rpf9.archive_save
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Which copy a planned save would write, and why each row named keeps it from being patched in place.
pub(crate) type CopyPlanned = (Writes, Vec<String>);

/// What plans a save into a copy with the keys it is handed, telling its tick how far it is and stopping where the tick says so.
pub(crate) type CopyPlan =
    Box<dyn FnOnce(&GtaViKeys, Tick<'_>) -> Result<CopyPlanned, String> + Send>;

/// The archive a document at `path` was read out of and the body's offset there; `None` for a
/// document of a file of its own.
fn archive_origin(path: &Path) -> Option<(PathBuf, u64)> {
    let (archive, offset) = crate::state::rpf9_scan::scanned_body(path)?;
    (archive != path).then(|| (archive.to_path_buf(), offset))
}

impl AppState {
    /// Where the body at `path` sits in the archive its open tree's row reads, which a Save as…
    /// made the copy, and the row's path in the tree; `None` for a body no open tree's row holds.
    fn tree_row_place(&self, path: &Path) -> Option<(Rpf9Place, String)> {
        let row = crate::state::rpf_archive_open::tree_open::row_of(self, path)?;
        let DocPayload::Rpf(rpf) = &self.document(row.parent_doc_id)?.payload else {
            return None;
        };
        let RpfNodeBacking::ArchiveFile {
            archive_id,
            entry_index,
            ..
        } = &rpf.session.node(row.entry_id)?.backing
        else {
            return None;
        };
        let place = rpf
            .session
            .archive(*archive_id)?
            .archive
            .rpf9_place(*entry_index)?;
        // The row's path inside the file on disk: the tree's path is from its root, which may be a
        // folder holding the archive.
        let shown = crate::state::rpf_archive_open::tree_open::shown(&self.gta6.rpf9, path);
        let inner = (shown
            .as_deref()
            .and_then(|s| s.strip_prefix(&place.file).ok()))
        .map(|p| {
            (p.iter().map(|c| c.to_string_lossy()))
                .collect::<Vec<_>>()
                .join("/")
        })
        .or_else(|| rpf.session.path_of(row.entry_id))?;
        Some((place, inner))
    }

    /// The archive a save into a copy of the body at `path` copies and the body's offset there:
    /// its tree row's archive, else the archive it was read out of.
    fn copy_origin(&self, path: &Path) -> Option<(PathBuf, u64)> {
        match self.tree_row_place(path) {
            Some((place, _)) => Some((place.file, place.offset)),
            None => archive_origin(path),
        }
    }

    /// Whether the active document was read out of a GTA VI archive, so a copy of it can take it.
    pub(crate) fn can_save_into_archive_copy(&self) -> Result<(), &'static str> {
        let doc = self.active_document.and_then(|id| self.document(id));
        match doc
            .and_then(|d| d.path.as_deref())
            .and_then(|p| self.copy_origin(p))
        {
            Some(_) => Ok(()),
            None => Err(tr!(
                "Only a document opened from a GTA VI archive is saved into a copy of it"
            )),
        }
    }

    /// The name the dialog offers: the archive's own, marked as an edited copy.
    pub(crate) fn archive_copy_name(&self) -> Option<String> {
        let doc = self.document(self.active_document?)?;
        let (archive, _) = self.copy_origin(doc.path.as_deref()?)?;
        Some(format!(
            "{}_edited.rpf",
            archive.file_stem()?.to_string_lossy()
        ))
    }

    /// Ask where the copy of the active document's archive goes, then write its edits there on a
    /// worker; the toast after says which copy it is.
    pub(crate) fn ask_and_save_into_archive_copy(&mut self) -> bool {
        let rpf9 = self.gta6.rpf9.clone();
        self.ask_and_save_with(move || super::keys(&rpf9))
    }

    fn ask_and_save_with(
        &mut self,
        keys: impl FnOnce() -> Result<Arc<GtaViKeys>, String> + Send + 'static,
    ) -> bool {
        let Some(name) = self.archive_copy_name() else {
            return false;
        };
        // Nothing to save is said before a dialog asks where a copy goes.
        let pending = match self.pending_copy() {
            Ok(pending) => pending,
            Err(why) => return self.refused_copy(why),
        };
        // Which copy is written is planned once the file is picked, so the title names neither.
        let Some(out) = file_dialogs::save_gta6_archive_copy(&name, tr!("Save a copy")) else {
            return false;
        };
        self.write_copy_on_worker(pending, out, keys)
    }

    #[cfg(test)]
    pub(in crate::state) fn save_into_archive_copy_with(
        &mut self,
        out: PathBuf,
        keys: impl FnOnce() -> Result<Arc<GtaViKeys>, String> + Send + 'static,
    ) -> bool {
        match self.pending_copy() {
            Ok(pending) => self.write_copy_on_worker(pending, out, keys),
            Err(why) => self.refused_copy(why),
        }
    }

    /// What plans on a worker, writing nothing, which copy a save of the document `id` into a copy of its archive would be, with why each row named keeps it from being patched in place; refused where nothing of it is to be saved.
    pub(crate) fn archive_copy_plan(&self, id: DocumentId) -> Result<CopyPlan, String> {
        let pending = self.pending_copy_of(Some(id))?;
        Ok(Box::new(move |keys: &GtaViKeys, tick: Tick<'_>| {
            let body = (pending.body)()?;
            let (archive, offset) = (pending.archive, pending.offset);
            let (row, writer) = replaced(&archive, offset, pending.name, body, keys)?;
            let cap = SAVE_OPTIMAL_CAP;
            let planned = plan_save_with(&archive, keys, &[row], Vec::new(), writer, cap, tick)?;
            Ok((planned.writes(), planned.kept))
        }))
    }

    /// The active document's save into a copy of its archive, its body still to be made; refused
    /// where it is no archive's or nothing in it is to be saved.
    fn pending_copy(&mut self) -> Result<Pending, String> {
        self.pending_copy_of(self.active_document)
    }

    /// [`Self::pending_copy`] of the document `id`.
    fn pending_copy_of(&self, id: Option<DocumentId>) -> Result<Pending, String> {
        let refused =
            || tr!("Only a document opened from a GTA VI archive is saved into a copy of it");
        let id = id.ok_or_else(|| refused().to_string())?;
        let doc = self.document(id).ok_or_else(|| refused().to_string())?;
        let (archive, offset) = (doc.path.as_deref())
            .and_then(|p| self.copy_origin(p))
            .ok_or_else(|| refused().to_string())?;
        // The row's name as the tree shows it, where the document was opened from a tree's row.
        let name = (doc.path.as_deref())
            .and_then(|p| crate::state::rpf_archive_open::tree_open::shown(&self.gta6.rpf9, p))
            .and_then(|shown| Some(shown.file_name()?.to_string_lossy().into_owned()));
        Ok(Pending {
            id,
            archive,
            offset,
            name,
            body: archive_body(doc, &self.gta6)?,
        })
    }

    fn write_copy_on_worker(
        &mut self,
        pending: Pending,
        out: PathBuf,
        keys: impl FnOnce() -> Result<Arc<GtaViKeys>, String> + Send + 'static,
    ) -> bool {
        match self.gate_permits(Some(&out)) {
            GateOutcome::Proceed => {}
            GateOutcome::Refused => return false,
            GateOutcome::Confirm(_) => {
                self.show_error_toast(in_game_folder(&out));
                return false;
            }
        }
        let Pending {
            id,
            archive,
            offset,
            name,
            body,
        } = pending;
        self.say_the_checksum_is_kept(id);
        let rpf9 = self.gta6.rpf9.clone();
        std::thread::spawn(move || {
            let said = (keys().map_err(Unplanned::Refused)).and_then(|keys| {
                let body = body()?;
                write_copy(&rpf9, &archive, offset, name, body, &out, &keys)
            });
            ended(&rpf9).push((id, out, said));
        });
        true
    }

    fn refused_copy(&mut self, why: String) -> bool {
        self.show_error_toast(tr!(
            "Cannot save into a copy of the archive: {reason}",
            reason = why
        ));
        false
    }

    /// The archive the document `doc_id` was opened from a GTA VI tree's row of, and the row's
    /// path there; `None` for a document opened any other way.
    pub(crate) fn tree_row_origin(&self, doc_id: DocumentId) -> Option<(PathBuf, String)> {
        let path = self.document(doc_id)?.path.as_deref()?;
        // The tree's own archive, which a Save as… made the copy, while the tree is open.
        if let Some((place, inner)) = self.tree_row_place(path) {
            return Some((place.file, inner));
        }
        let shown = crate::state::rpf_archive_open::tree_open::shown(&self.gta6.rpf9, path)?;
        let (source, _) = crate::state::rpf9_scan::scanned_body(path)?;
        // A tree saved as a copy shows its rows under the copy, the file on disk its path starts with.
        let archive = match shown.starts_with(source) {
            true => source.to_path_buf(),
            false => crate::state::rpf_archive_open::tree_open::copy_of(&self.gta6.rpf9, path)?,
        };
        let inner = shown.strip_prefix(&archive).ok()?;
        let inner = (inner.iter().map(|p| p.to_string_lossy()))
            .collect::<Vec<_>>()
            .join("/");
        Some((archive, inner))
    }

    /// Say how each save into a copy of an archive ended.
    pub(in crate::state) fn poll_archive_saves(&mut self) {
        self.poll_tree_saves();
        let done: Vec<Ended> = {
            let mut list = ended(&self.gta6.rpf9);
            let (mine, rest) = std::mem::take(&mut *list)
                .into_iter()
                .partition(|(id, ..)| self.document(*id).is_some());
            *list = rest;
            mine
        };
        for (_, out, said) in done {
            let saved = match said {
                Ok(saved) => saved,
                Err(Unplanned::Stopped) => {
                    let then = Outcome::Stopped(Then::Nothing);
                    self.jobs
                        .record(JobKind::Save, then, tr!("Nothing was written"));
                    continue;
                }
                Err(Unplanned::Refused(why)) => {
                    self.show_error_toast(tr!(
                        "Cannot save into a copy of the archive: {reason}",
                        reason = why
                    ));
                    self.jobs.record(JobKind::Save, Outcome::Failed, why);
                    continue;
                }
            };
            let folder = out.parent().map(Path::to_path_buf);
            let then = folder.map_or(Then::Nothing, Then::OpenFolder);
            let file = crate::state::jobs::file_name(&out);
            // The list keeps the toast's sentence, which names the kind of archive written.
            let (tables, bodies, kept) = match saved {
                Saved::AsRead => {
                    let said = as_read_said(&file);
                    self.jobs
                        .record(JobKind::Save, Outcome::Done(then), said.clone());
                    self.show_toast(said);
                    continue;
                }
                Saved::Patched => {
                    let said = patched_said(&file);
                    self.jobs
                        .record(JobKind::Save, Outcome::Done(then), said.clone());
                    self.show_toast(said);
                    continue;
                }
                Saved::Rebuilt {
                    tables,
                    bodies,
                    kept,
                } => (tables, bodies, kept),
            };
            let said = match (tables, bodies) {
                (true, _) => tr!(
                    "{file} is a rebuilt archive with the document's edit, which the game refuses because only its maker can sign the table it changed.",
                    file = file
                ),
                (false, true) => tr!(
                    "{file} is a new archive with the edit in its entry's place and its table as it was read.",
                    file = file
                ),
                (false, false) => tr!(
                    "{file} is a new archive the same as the one it was read from: the edit writes the bytes the entry holds.",
                    file = file
                ),
            };
            let said = with_kept(said, &kept);
            self.jobs
                .record(JobKind::Save, Outcome::Done(then), said.clone());
            self.show_toast(said);
        }
    }
}

/// What the loose save writes of `doc`'s edits, made on the save's worker; refused where it
/// writes none.
fn archive_body(
    doc: &Document,
    gta6: &crate::state::gta6::session::Gta6Session,
) -> Result<Body, String> {
    if let DocPayload::Meta(meta) = &doc.payload {
        if meta.is_edited() && !meta.is_headerless() {
            // A metadata body's text is parsed and written on the worker, never on the UI thread;
            // a form edit reaches the text there too.
            let mut meta = meta.clone();
            let rpf9 = gta6.rpf9.clone();
            return Ok(Box::new(move || {
                meta.ensure_text_current();
                let keys = || crate::state::rpf9_scan::rpf9_table::keys(&rpf9).ok();
                crate::state::gta6_meta_save::meta_bytes(&meta, keys)
            }));
        }
    }
    let item = archive_item(doc, gta6)?;
    Ok(Box::new(move || item.read(BodyForm::Decoded)))
}

/// The item the loose save writes of `doc`'s edits other than a metadata body's, refused where it
/// writes none.
fn archive_item(
    doc: &Document,
    gta6: &crate::state::gta6::session::Gta6Session,
) -> Result<ExtractItem, String> {
    let name = String::new();
    match &doc.payload {
        // An edited text body is written in the encoding and line endings it was read with.
        DocPayload::Text(text)
            if doc.dirty
                && (doc.path.as_deref())
                    .is_some_and(|p| crate::state::rpf9_scan::opened_as_text(&gta6.rpf9, p)) =>
        {
            return Ok(ExtractItem::bytes(name, text.encode()));
        }
        _ => {}
    }
    let edited = crate::state::capabilities::for_payload(&doc.payload)
        .and_then(|row| row.edited_sections)
        .and_then(|edited| edited(doc, gta6));
    match edited {
        Some(Ok(EditedSave::Sections(sections))) => Ok(ExtractItem::sections(name, sections)),
        Some(Ok(EditedSave::Body {
            archive,
            offset,
            edit,
        })) => Ok(ExtractItem::edited(name, archive, offset, edit)),
        Some(Ok(EditedSave::Written(write))) => Ok(ExtractItem::written(name, write)),
        Some(Ok(EditedSave::Bytes(bytes))) => Ok(ExtractItem::bytes(name, bytes)),
        Some(Err(why)) => Err(why),
        None => Err(tr!(
            "nothing this view holds is edited, or OpenRage writes none of its edits to a GTA VI body"
        )
        .to_string()),
    }
}

/// Write `body` in place of the entry whose body is at `offset` of the archive at `archive`, into
/// the new file `out`, as a patched copy where it fits the entry's chunks, else rebuilt, planned
/// before anything is written, each as a job the list shows and stops; the row is named `name`, else
/// by its offset. A headerless resource's entry takes `body` as its loose form, any other its bytes,
/// and the writer refuses what it would not read back.
fn write_copy(
    rpf9: &Rpf9Session,
    archive: &Path,
    offset: u64,
    name: Option<String>,
    body: Vec<u8>,
    out: &Path,
    keys: &GtaViKeys,
) -> Result<Saved, Unplanned> {
    let (row, writer) = replaced(archive, offset, name, body, keys)?;
    save_tracked(rpf9, archive, out, keys, &[row], writer)
}

/// `body` as the row a save writes in place of the entry whose body is at `offset` of the archive
/// at `archive`, with the writer that rebuilds the archive around it.
fn replaced(
    archive: &Path,
    offset: u64,
    name: Option<String>,
    body: Vec<u8>,
    keys: &GtaViKeys,
) -> Result<(Replaced, Rpf9ArchiveWriter), String> {
    let mut file = File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let wanted = BTreeSet::from([offset]);
    let mut found = crate::state::rpf_archive_open::tree_verbs::chains(&mut file, &wanted, keys)?;
    drop(file);
    let at = found.remove(&offset).unwrap_or_default();
    let mut writer = Rpf9ArchiveWriter::new();
    if at.headerless {
        writer.replace_resource(&at.chain, body.clone(), None);
    } else {
        writer.replace(&at.chain, body.clone());
    }
    let row = Replaced {
        name: name.unwrap_or_else(|| format!("{offset:#X}")),
        at,
        body,
    };
    Ok((row, writer))
}

#[cfg(test)]
mod tests;
