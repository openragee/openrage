//! An entity taken out of a GTA VI map from the World screen: the removal the Map screen makes (`or_world_gta6::edit::entities`),
//! across the maps the world's index says it renumbers, as one step of Undo over their documents.
//!
//! ⚠ **The index names the maps, and a worker reads them.** The world's index states, for each map, the maps its level-of-detail
//! parents lie in: the maps that name the entity's map are its rows that state that map, and the entity's own parent map is the
//! row of that name. Only those bodies are read, on a worker the job list shows and stops, and one a document holds is read as
//! its tree stands. The index states the build: a map a document links to this one since is found among the open documents.
//!
//! ⚠ **One step across the documents.** Each body takes the removal as a step of its own document, and the steps are kept as one
//! group (`MapsWork::world_groups`): one stepped back or forth takes the others with it, whichever document Undo was asked of.

use std::collections::HashMap;
use std::fs::File;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use or_io::container::rpf::{read_rpf9_body, Rpf9Sections};
use or_io::gta6::map::grow::lod_parent;
use or_io::gta6::map::links::{self, Links};
use or_io::gta6::map::{self, MapBody};
use or_job::{Cancel, Progress};
use or_world_gta6::edit::entities::{
    gta6_entity_edit, Gta6Archetypes, Gta6EntityEdit, Gta6Extents,
};

use super::entity::{extents_said, length_said, side, Side};
use crate::state::edit_history::EditDirection;
use crate::state::jobs::{file_name, JobKind, Outcome, RunningJob, Then};
use crate::state::rpf9_scan::scanned_body;
use crate::state::{AppState, DocPayload, DocumentId};

/// A body a removal may renumber: the path its document opens under, and its sections where a document holds it.
type Related = (PathBuf, Option<Rpf9Sections>);

/// What a removal makes of the map and of the bodies it renumbers.
pub(crate) struct Removed {
    /// The map's sections the removal began from, and the map after it.
    map: (Rpf9Sections, Side),
    /// Each other body it changed: the path of its document, its sections before, and the body after.
    others: Vec<(PathBuf, Rpf9Sections, Side)>,
    extents: Gta6Extents,
    /// The bytes of the map's two sections together, before and after.
    bytes: (usize, usize),
}

type Ended = Result<Option<Removed>, String>;

/// A removal the World screen started, while the maps it renumbers are read.
pub(crate) struct WorldRemoval {
    map: PathBuf,
    place: usize,
    /// The revision of each document the removal read from, which must hold when it ends.
    revisions: Vec<(PathBuf, u64)>,
    cancel: Cancel,
    progress: Progress,
    ended: Arc<Mutex<Option<Ended>>>,
}

impl Drop for WorldRemoval {
    fn drop(&mut self) {
        self.cancel.set();
    }
}

impl WorldRemoval {
    fn has_ended(&self) -> bool {
        (self.ended.lock().unwrap_or_else(|p| p.into_inner())).is_some()
    }

    /// The removal while it reads, as the job list draws it.
    pub(super) fn job(&self) -> Option<RunningJob> {
        (!self.has_ended()).then(|| RunningJob {
            kind: JobKind::ArchetypeSearch,
            doing: tr!(
                "Looking for the maps linked to {map}",
                map = file_name(&self.map)
            ),
            fraction: Some(self.progress.snapshot().fraction()),
            detail: String::new(),
            stopping: self.cancel.is_set(),
        })
    }

    pub(super) fn stop(&self) {
        self.cancel.set();
    }
}

/// Each body of `related`, read from its archive where no document holds it, with `progress` told how far; `None` once `cancel` is set, and a refusal where one does not read, as the index says it is renumbered.
fn read_related(
    related: Vec<Related>,
    cancel: &Cancel,
    progress: &Progress,
) -> Result<Option<Vec<(PathBuf, Rpf9Sections)>>, String> {
    let total = related.len() as u64;
    let mut files: HashMap<PathBuf, File> = HashMap::new();
    let mut read = Vec::with_capacity(related.len());
    for (done, (path, held)) in related.into_iter().enumerate() {
        if cancel.is_set() {
            return Ok(None);
        }
        progress.reached(done as u64, total);
        let sections = match held {
            Some(sections) => sections,
            None => {
                let no_body =
                    || tr!("The world names what is selected by no body of an archive").to_string();
                let (archive, offset) = scanned_body(&path)
                    .map(|(archive, offset)| (archive.to_path_buf(), offset))
                    .ok_or_else(no_body)?;
                let unknown = |why: String| {
                    tr!(
                        "The body at {offset} does not read, so whether it names the map is not known: {why}",
                        offset = format!("{offset:#X}"),
                        why = why
                    )
                };
                let file = match files.entry(archive) {
                    std::collections::hash_map::Entry::Occupied(open) => open.into_mut(),
                    std::collections::hash_map::Entry::Vacant(slot) => {
                        let file = File::open(slot.key())
                            .map_err(|e| format!("{}: {e}", slot.key().display()))?;
                        slot.insert(file)
                    }
                };
                let (find, bytes) = read_rpf9_body(&*file, offset, super::BODY_LIMIT)
                    .map_err(|e| unknown(e.to_string()))?;
                let no_resource = || tr!("The scanned map's metadata did not read.").to_string();
                Rpf9Sections::of(&find, &bytes).ok_or_else(|| unknown(no_resource()))?
            }
        };
        read.push((path, sections));
    }
    progress.reached(total, total);
    Ok(Some(read))
}

/// Entity `place` taken out of `map` across `related`: the map after it, and each body of `related` it renumbered.
pub(crate) fn remove(
    map: Rpf9Sections,
    related: Vec<(PathBuf, Rpf9Sections)>,
    place: usize,
    archetypes: &Gta6Archetypes,
) -> Result<Removed, String> {
    let (paths, before): (Vec<PathBuf>, Vec<Rpf9Sections>) = related.into_iter().unzip();
    let done = gta6_entity_edit(&map, &before, &Gta6EntityEdit::Remove(place), archetypes)
        .map_err(|e| e.to_string())?;
    let mut others = Vec::with_capacity(done.others.len());
    for (k, now) in done.others {
        if let (Some(path), Some(was)) = (paths.get(k), before.get(k)) {
            others.push((path.clone(), was.clone(), side(now)?));
        }
    }
    Ok(Removed {
        map: (map, side(done.map)?),
        others,
        extents: done.extents,
        bytes: done.bytes,
    })
}

/// Whether the map body `sections` names the map `name` as a level-of-detail parent, or is the map named `parent`.
fn names(sections: &Rpf9Sections, name: u32, parent: Option<u32>) -> bool {
    match links::open(&sections.virtual_section, &sections.physical) {
        Ok((MapBody::Data(m), Ok(Links::Data(l)))) => {
            Some(m.name) == parent || l.lod_parents.iter().any(|p| p.name == name)
        }
        _ => false,
    }
}

impl AppState {
    /// Whether a removal the World screen started is still reading the maps it renumbers.
    pub fn world_removal_runs(&self) -> bool {
        let job = self.workbench.maps.gta6.world_removal.as_ref();
        job.is_some_and(|job| !job.has_ended())
    }

    /// Take the entity the World screen has selected out of its GTA VI map, across the maps the world's index says name it: a worker reads them, and [`Self::poll_world_removal`] makes the removal once it has.
    pub(in crate::state) fn delete_gta6_world_selection(&mut self) -> Result<(), String> {
        if self.world_removal_runs() {
            return Err(tr!("An entity is already being taken out of a map: wait for it, or stop it in the job list").to_string());
        }
        let Some(session) = self.world.session() else {
            return Ok(());
        };
        let picked = session.picking().picked().cloned();
        let Some(docs) = session.document_edits() else {
            return Ok(());
        };
        let (Some(picked), Some((path, place))) = (picked, docs.picked_document()) else {
            return Ok(());
        };
        // ⚠ Before its map's document is opened: a thing refused leaves no tab behind.
        (docs.picked_takes_edits()).map_err(|why| crate::i18n::tr(why.key()).to_string())?;
        let doc = match self.meta_document_at(&path) {
            Some(doc) => doc,
            None => self.open_world_map(&path)?,
        };
        let not_read = || tr!("The scanned map's metadata did not read.").to_string();
        let document = self.document(doc).ok_or_else(not_read)?;
        // A scanned body saves its edits as a copy, so its map edits as its form does.
        let read_only = crate::state::rpf9_scan::READ_ONLY_BODY;
        if let Some(why) = (document.read_only).filter(|why| *why != read_only) {
            return Err(crate::i18n::tr(why).to_string());
        }
        let DocPayload::Meta(meta) = &document.payload else {
            return Err(not_read());
        };
        let sections = meta.headerless_sections().ok_or_else(not_read)??;
        let mut revisions = vec![(path.clone(), meta.revision())];
        let name = match map::open(&sections.virtual_section, &sections.physical) {
            Ok(MapBody::Data(m)) => {
                crate::state::gta6_world_edit::held_at_its_place(&picked, m.entities.get(place))?;
                m.name
            }
            Ok(MapBody::Types(_)) => return Err(not_read()),
            Err(e) => return Err(e.to_string()),
        };
        let parent = lod_parent(&sections, place).map_err(|e| e.to_string())?;
        let parent = parent.map(|(name, _)| name);
        let indexed = (self.world.peek())
            .and_then(|session| session.document_edits()?.renumbered_with(&path, parent));
        let indexed = indexed.ok_or_else(|| {
            tr!("The world's index holds no row of this map, so the maps that name it are not known and the entity is not taken out").to_string()
        })?;
        // The maps open as documents are read as their trees now hold them: one linked to this map since the index was built is among them.
        let mut related: Vec<Related> = Vec::new();
        for d in &self.documents {
            let Some(p) = d.path.as_deref().filter(|p| *p != path.as_path()) else {
                continue;
            };
            if !matches!(super::opened_map(&self.gta6.world, p), Some(Ok(_))) {
                continue;
            }
            let DocPayload::Meta(meta) = &d.payload else {
                continue;
            };
            let Some(Ok(held)) = meta.headerless_sections() else {
                continue;
            };
            if indexed.iter().any(|path| path == p) || names(&held, name, parent) {
                revisions.push((p.to_path_buf(), meta.revision()));
                related.push((p.to_path_buf(), Some(held)));
            }
        }
        for path in indexed {
            if !related.iter().any(|(held, _)| *held == path) {
                related.push((path, None));
            }
        }
        let mut archetypes = Gta6Archetypes::new();
        self.each_known_archetype(|a| {
            archetypes.insert(a.name_word, a.clone());
        });
        let (cancel, progress) = (Cancel::new(), Progress::new());
        let ended: Arc<Mutex<Option<Ended>>> = Arc::default();
        let job = WorldRemoval {
            map: path,
            place,
            revisions,
            cancel: cancel.clone(),
            progress: progress.clone(),
            ended: Arc::clone(&ended),
        };
        std::thread::spawn(move || {
            let run = || -> Ended {
                let Some(read) = read_related(related, &cancel, &progress)? else {
                    return Ok(None);
                };
                remove(sections, read, place, &archetypes).map(Some)
            };
            let outcome = or_world::pool::or_on_panic(
                "a removal of the GTA VI world",
                run,
                Err("The removal stopped unexpectedly".into()),
            );
            *ended.lock().unwrap_or_else(|p| p.into_inner()) = Some(outcome);
        });
        self.workbench.maps.gta6.world_removal = Some(job);
        Ok(())
    }

    /// Say in the job list how the removal the World screen started went, and make it where it was made: called once a frame.
    pub(in crate::state) fn poll_world_removal(&mut self) {
        if !(self.workbench.maps.gta6.world_removal.as_ref()).is_some_and(WorldRemoval::has_ended) {
            return;
        }
        let Some(job) = self.workbench.maps.gta6.world_removal.take() else {
            return;
        };
        let ended = job.ended.lock().unwrap_or_else(|p| p.into_inner()).take();
        let (outcome, said) = match ended {
            Some(Ok(Some(removed))) => match self.make_world_removal(&job, removed) {
                Ok(said) => (Outcome::Done(Then::Nothing), said),
                Err(why) => (Outcome::Failed, why),
            },
            Some(Ok(None)) | None => (
                Outcome::Stopped(Then::Nothing),
                tr!("Stopped before it finished").to_string(),
            ),
            Some(Err(why)) => (
                Outcome::Failed,
                tr!("The entity was not added or removed: {why}", why = why),
            ),
        };
        match outcome {
            Outcome::Failed => self.show_error_toast(said.clone()),
            Outcome::Done(_) => self.show_toast(said.clone()),
            _ => {}
        }
        self.jobs.record(JobKind::ArchetypeSearch, outcome, said);
    }

    /// `removed` taken by the map's document and by each body's it renumbers, as steps kept as one, and the world drawn from them.
    fn make_world_removal(
        &mut self,
        job: &WorldRemoval,
        removed: Removed,
    ) -> Result<String, String> {
        for (path, revision) in &job.revisions {
            let now = (self.meta_document_at(path))
                .and_then(|doc| self.document(doc))
                .map(|d| match &d.payload {
                    DocPayload::Meta(meta) => meta.revision(),
                    _ => 0,
                });
            if now != Some(*revision) {
                return Err(tr!("A map changed or closed while the maps linked to it were read: make the edit again.").to_string());
            }
        }
        let closed = || tr!("The scanned map's document is closed.").to_string();
        let doc = self.meta_document_at(&job.map).ok_or_else(closed)?;
        let label = tr!("Removed entity {index}", index = job.place);
        let top = |state: &AppState, doc: DocumentId| {
            let done = state.document(doc).map(|d| d.history.done());
            done.and_then(|done| done.last()).map(|step| (doc, step.id))
        };
        // ⚠ Every document is found, or opened, and seen to take a step before any takes one: a removal one map cannot take is made in none.
        let changed = || {
            tr!("A map changed or closed while the maps linked to it were read: make the edit again.").to_string()
        };
        let not_read = || tr!("The scanned map's metadata did not read.").to_string();
        let takes =
            |state: &AppState, doc: DocumentId| match state.document(doc).map(|d| &d.payload) {
                Some(DocPayload::Meta(meta)) => meta.parsed.is_some(),
                _ => false,
            };
        let mut others = Vec::with_capacity(removed.others.len());
        for (path, before, after) in removed.others {
            let other = match self.meta_document_at(&path) {
                Some(other) => {
                    // ⚠ One opened since the worker read its body from the archive takes the removal only where it holds that body still.
                    let read_from = job.revisions.iter().any(|(read, _)| *read == path);
                    let holds = || match self.document(other).map(|d| &d.payload) {
                        Some(DocPayload::Meta(meta)) => {
                            matches!(meta.headerless_sections(), Some(Ok(held)) if held == before)
                        }
                        _ => false,
                    };
                    if !read_from && !holds() {
                        return Err(changed());
                    }
                    other
                }
                None => self.open_linked_map(&path, &before)?,
            };
            if !takes(self, other) {
                return Err(not_read());
            }
            others.push((other, path, before, after));
        }
        if !takes(self, doc) {
            return Err(not_read());
        }
        let (mut group, mut renumbered, mut laid) = (Vec::new(), Vec::new(), Vec::new());
        for (other, path, before, after) in others {
            self.make_map_step(other, &path, before, after, label.clone())?;
            group.extend(top(self, other));
            renumbered.push(file_name(&path));
            laid.push(path);
        }
        let (before, after) = removed.map;
        self.make_map_step(doc, &job.map, before, after, label.clone())?;
        group.extend(top(self, doc));
        laid.push(job.map.clone());
        if group.len() > 1 {
            self.workbench.maps.gta6.world_groups.push(group);
        }
        // What was selected is gone, and each map the removal touched is drawn as its document holds it now.
        if let Some(session) = self.world.session() {
            session.clear_pick();
        }
        for path in laid {
            self.workbench.maps.gta6.world_document = Some(path);
            self.world_follows_the_documents();
        }
        self.world_fit_is_asked(&job.map);
        let extents = extents_said(removed.extents);
        let edit = match renumbered.is_empty() {
            true => label,
            false => tr!(
                "{edit}. The maps it renumbers took it in the same step, which one Undo takes back: {maps}",
                edit = label,
                maps = renumbered.join(", ")
            ),
        };
        Ok(format!("{edit}. {extents} {}", length_said(removed.bytes)))
    }

    /// Step with the step `id` of `doc` each other step a removal of the World screen made as one with it; one no longer the next of its document stays, and a warning says so.
    pub(in crate::state) fn world_step_follows(
        &mut self,
        doc: DocumentId,
        id: u64,
        direction: EditDirection,
    ) {
        let groups = &self.workbench.maps.gta6.world_groups;
        let Some(group) = groups
            .iter()
            .find(|group| group.contains(&(doc, id)))
            .cloned()
        else {
            return;
        };
        for (other, step) in group {
            if other == doc {
                continue;
            }
            // A document closed gave its edits up with it.
            let Some(history) = self.document(other).map(|d| &d.history) else {
                continue;
            };
            // ⚠ A step already taken with this one, by the document that followed first, is on its other side by now.
            let stands = |way| history.next(way).map(|next| next.id) == Some(step);
            let back = match direction {
                EditDirection::Undo => EditDirection::Redo,
                EditDirection::Redo => EditDirection::Undo,
            };
            let (next, taken) = (stands(direction), stands(back));
            if next {
                self.step(other, direction);
            } else if !taken {
                let name = (self.document(other).and_then(|d| d.path.as_deref()))
                    .map_or_else(String::new, file_name);
                self.show_warning_toast(tr!(
                    "{map} was changed since the removal renumbered it, so its step stays: Undo of that map's document takes it back",
                    map = name
                ));
            }
        }
    }
}
