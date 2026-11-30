//! A scanned GTA VI map's entities copied, a new one of an archetype placed, or one taken out on the
//! Map screen, through the edit `rpf map-entity` makes: a job reads the bodies the
//! archive's whole scan lists, finds the maps that name the map as a parent and its own parent map,
//! and makes the edit across them; the map and each body it renumbers take it as one step of their
//! own documents, which Save As writes as loose resources. A copy that keeps no link to another map,
//! of a map with no prop or grass list, renumbers no other map, so it needs no scan.
//!
//! ⚠ Each body an edit renumbers is a document with a step of its own, so Undo takes the edit back
//! one document at a time. A step holds both trees and both sections of its body.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use glam::Vec3;
use or_cli::{
    gta6_archetype_named, gta6_entity_edit, gta6_template, Gta6Archetypes, Gta6EntityEdit,
    Gta6Extents, Gta6Placement,
};
use or_io::container::rpf::{
    read_rpf9_body, Rpf9BodyKind, Rpf9ScanFind, Rpf9Sections, Rpf9ZlibRun,
};
use or_io::gta6::map::grow::{lod_parent, MapGrowError};
use or_io::gta6::map::links::{self, Links};
use or_io::gta6::map::{self, MapBody};
use or_io::meta::binary::MetaLayout;
use or_io::meta::MetaInstance;
use or_job::{Cancel, Progress};

use crate::state::document::MetaDocument;
use crate::state::edit_history::{Change, Swap};
use crate::state::jobs::{file_name, JobKind, Outcome, RunningJob, Then};
use crate::state::rpf9_scan::{body_path, scanned_body, Ended as ScanEnded, Row, View};
use crate::state::workbench::{Pick, PickKind};
use crate::state::{AppState, DocPayload, DocumentId};

/// The edit a job makes.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Edit {
    /// A copy of each entity of `from` standing `offset` from it, an orphan where `orphan` or where
    /// the entity is above HD.
    Add {
        from: Vec<usize>,
        orphan: bool,
        offset: [f32; 3],
    },
    /// An orphan of the archetype `name` (word `word`) at `at`, made from entity `template`'s record.
    New {
        template: usize,
        name: u32,
        word: u64,
        at: Gta6Placement,
    },
    Remove(usize),
}

/// A body as an edit leaves it: its sections, and the tree and layout they read to.
pub(super) struct Side {
    pub sections: Rpf9Sections,
    pub tree: MetaInstance,
    pub layout: MetaLayout,
}

pub(super) fn side(sections: Rpf9Sections) -> Result<Side, String> {
    let (tree, layout) =
        or_io::meta::binary::rbm::gta6::open(&sections.virtual_section, &sections.physical)
            .map_err(|e| e.to_string())?;
    Ok(Side {
        sections,
        tree,
        layout,
    })
}

/// What an edit makes of the map and the bodies it renumbers.
pub(super) struct Made {
    /// The map's sections the edit began from, and the map after it.
    pub map: (Rpf9Sections, Side),
    /// Each other body it changed: its offset, its sections before, and the body after.
    pub others: Vec<(u64, Rpf9Sections, Side)>,
    /// The index of an entity added.
    pub at: Option<usize>,
    pub extents: Gta6Extents,
    /// The bytes of the map's two sections together, before and after.
    pub bytes: (usize, usize),
}

/// `edit` made on `map` across `related`, each with its offset: an addition's extents grow over
/// the copy, and a removal's `entitiesExtents` are the union of the boxes left where `archetypes`
/// holds every one, else kept.
pub(super) fn make(
    map: Rpf9Sections,
    related: Vec<(u64, Rpf9Sections)>,
    edit: Edit,
    archetypes: &Gta6Archetypes,
) -> Result<Made, String> {
    let (offsets, before): (Vec<u64>, Vec<Rpf9Sections>) = related.into_iter().unzip();
    let shared = match edit {
        Edit::Add {
            from,
            orphan,
            offset,
        } => Gta6EntityEdit::Copies {
            from,
            orphan,
            offset,
        },
        Edit::New {
            template,
            name,
            word,
            at,
        } => Gta6EntityEdit::New {
            template,
            name,
            word,
            at,
        },
        Edit::Remove(index) => Gta6EntityEdit::Remove(index),
    };
    let done = gta6_entity_edit(&map, &before, &shared, archetypes)?;
    let mut out = Vec::with_capacity(done.others.len());
    for (k, now) in done.others {
        if let (Some(offset), Some(was)) = (offsets.get(k), before.get(k)) {
            out.push((*offset, was.clone(), side(now)?));
        }
    }
    Ok(Made {
        map: (map, side(done.map)?),
        others: out,
        at: done.added.first().copied(),
        extents: done.extents,
        bytes: done.bytes,
    })
}

/// Whether `find` starts a headerless resource with no signature, as a map body does.
fn starts(find: &Rpf9ScanFind) -> bool {
    let unsigned = matches!(
        find.kind,
        Rpf9BodyKind::Zlib(Rpf9ZlibRun {
            resource: Some(_),
            signature: None,
            ..
        })
    );
    unsigned && find.stored_len.is_some()
}

/// The map bodies at `offsets` of `archive` that name the map `name` as a parent or are one of the
/// maps `parents`, each read from `open` where a document holds it; the archetypes of each map types
/// body among them go to `archetypes`. `None` once `cancel` is set; refused where a body does not
/// read, as it may be one of them.
fn related(
    archive: &Path,
    offsets: &[u64],
    open: &HashMap<u64, Rpf9Sections>,
    (name, parents): (u32, &[u32]),
    archetypes: &mut Gta6Archetypes,
    (cancel, progress): (&Cancel, &Progress),
) -> Result<Option<Vec<(u64, Rpf9Sections)>>, String> {
    let file = File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let mut found = Vec::new();
    for (done, at) in offsets.iter().enumerate() {
        if cancel.is_set() {
            return Ok(None);
        }
        progress.reached(done as u64, offsets.len() as u64);
        let unknown = |why: String| {
            tr!(
                "The body at {offset} does not read, so whether it names the map is not known: {why}",
                offset = format!("{at:#X}"),
                why = why
            )
        };
        let s = match open.get(at) {
            Some(s) => s.clone(),
            None => {
                let (find, bytes) = read_rpf9_body(&file, *at, super::BODY_LIMIT)
                    .map_err(|e| unknown(e.to_string()))?;
                match Rpf9Sections::of(&find, &bytes) {
                    Some(s) => s,
                    None => continue,
                }
            }
        };
        let root = map::root_type(&s.virtual_section);
        if root == Some(map::C_MAP_TYPES) {
            if let Ok(MapBody::Types(t)) = map::open(&s.virtual_section, &s.physical) {
                archetypes.extend((t.archetypes.iter()).map(|a| (a.name_word, a.clone())));
            }
            continue;
        }
        if root != Some(map::C_MAP_DATA) {
            continue;
        }
        let named = match links::open(&s.virtual_section, &s.physical) {
            Ok((MapBody::Data(m), Ok(Links::Data(l)))) => {
                parents.contains(&m.name) || l.lod_parents.iter().any(|p| p.name == name)
            }
            Ok((_, Err(e))) | Err(e) => return Err(unknown(e.to_string())),
            Ok(_) => false,
        };
        if named {
            found.push((*at, s));
        }
    }
    Ok(Some(found))
}

/// A body's document as an edit leaves it, holding the other side: its tree, its layout and the
/// sections of each side, so a swap reads the side it puts in as the Map screen's map again.
pub(super) struct MapPart {
    path: PathBuf,
    tree: MetaInstance,
    layout: Option<MetaLayout>,
    /// The sections of the side this part holds.
    other: Rpf9Sections,
    /// The sections of the side the document holds.
    here: Rpf9Sections,
}

impl Swap for MapPart {
    fn swap(&mut self, payload: &mut DocPayload) -> bool {
        let DocPayload::Meta(meta) = payload else {
            return false;
        };
        let Some(parsed) = meta.parsed.as_mut() else {
            return false;
        };
        std::mem::swap(&mut parsed.instance, &mut self.tree);
        std::mem::swap(&mut meta.layout, &mut self.layout);
        std::mem::swap(&mut self.other, &mut self.here);
        meta.after_visual_edit_in_place();
        super::keep(&self.path, &self.here.virtual_section, &self.here.physical);
        true
    }
}

type Ended = Result<Option<Made>, String>;

struct Job {
    map: PathBuf,
    /// The revision of each document the job read from, which must hold when it ends.
    revisions: Vec<(PathBuf, u64)>,
    edit: Edit,
    cancel: Cancel,
    progress: Progress,
    ended: Arc<Mutex<Option<Ended>>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.set();
    }
}

// ponytail: one edit for the whole app; another started in its place drops it, and says nothing of it.
static JOB: Mutex<Option<Job>> = Mutex::new(None);

fn running_job() -> MutexGuard<'static, Option<Job>> {
    JOB.lock().unwrap_or_else(|p| p.into_inner())
}

fn has_ended(job: &Job) -> bool {
    job.ended
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .is_some()
}

/// The edit while it reads, as the job list draws it.
// ponytail: listed as an archetype search, whose Stop stops it, as the world's fill is.
pub(super) fn job() -> Option<RunningJob> {
    let held = running_job();
    let job = held.as_ref().filter(|job| !has_ended(job))?;
    Some(RunningJob {
        kind: JobKind::ArchetypeSearch,
        doing: tr!(
            "Looking for the maps linked to {map}",
            map = file_name(&job.map)
        ),
        fraction: Some(job.progress.snapshot().fraction()),
        detail: String::new(),
        stopping: job.cancel.is_set(),
    })
}

pub(super) fn stop() {
    if let Some(job) = running_job().as_ref() {
        job.cancel.set();
    }
}

impl AppState {
    /// Add a copy of the entity selected on the scanned map shown, else of its first, standing where
    /// the view is looking, as a job: an entity of a level of detail above HD is copied as an orphan.
    pub(crate) fn add_scanned_entity(&mut self) {
        let entities = self
            .scanned_map()
            .and_then(|s| s.data())
            .map(|m| &m.entities);
        let from = match self.workbench.maps.selected.as_ref().map(|p| p.kind) {
            Some(PickKind::Entity(i)) if entities.is_some_and(|e| i < e.len()) => i,
            _ => 0,
        };
        let source = entities.and_then(|e| e.get(from)).map(|e| e.position);
        let at = self.look_point();
        let offset = source.map_or([0.0; 3], |p| (at - Vec3::from(p)).to_array());
        let offset = match offset.iter().all(|v| v.is_finite()) {
            true => offset,
            false => [0.0; 3],
        };
        self.start_entity_edit(Edit::Add {
            from: vec![from],
            orphan: false,
            offset,
        });
    }

    /// Where the view is looking, on the grid where it snaps.
    fn look_point(&self) -> Vec3 {
        let work = &self.workbench.maps;
        let mut at = work.camera.target;
        if work.snap.grid_on {
            at.x = (at.x / work.snap.grid).round() * work.snap.grid;
            at.y = (at.y / work.snap.grid).round() * work.snap.grid;
        }
        at
    }

    /// Copy each entity of `from` on the scanned map shown, one grid step east of it, as one job.
    pub(crate) fn duplicate_scanned_entities(&mut self, from: Vec<usize>) {
        let snap = &self.workbench.maps.snap;
        self.start_entity_edit(Edit::Add {
            from,
            orphan: false,
            offset: duplicate_offset(snap.grid_on, snap.grid),
        });
    }

    /// The archetypes a new entity of the scanned map shown may take, as (word, name).
    // Those its entities name and every base or time archetype an open or found map types body holds.
    pub(crate) fn new_entity_choices(&self) -> Vec<(u64, u32)> {
        let named = (self.scanned_map().and_then(|s| s.data()).into_iter())
            .flat_map(|m| m.entities.iter())
            .filter(|e| !e.interior)
            .map(|e| (e.archetype_word, e.archetype_name));
        let mut kinds: Vec<(u64, u32)> = named.collect();
        self.each_known_archetype(|a| {
            if a.class != or_io::gta6::map::ArchetypeClass::Interior {
                kinds.push((a.name_word, a.name));
            }
        });
        kinds.sort_unstable();
        kinds.dedup();
        kinds
    }

    /// Place a new entity of the archetype `typed` names where the view is looking, as a job.
    // `typed` is its text or a `0x` name; the record it starts from is the one `map-entity new` takes.
    pub(crate) fn new_scanned_entity(&mut self, typed: &str) {
        let mut archetypes = Gta6Archetypes::new();
        self.each_known_archetype(|a| {
            archetypes.insert(a.name_word, a.clone());
        });
        let Some(m) = self.scanned_map().and_then(|s| s.data()) else {
            self.show_error_toast(tr!("No scanned GTA VI map is shown."));
            return;
        };
        let asked = (gta6_archetype_named(typed, m, &archetypes))
            .and_then(|(name, word, _)| Ok((name, word, gta6_template(m, word)?)));
        let (name, word, template) = match asked {
            Ok(asked) => asked,
            Err(why) => return self.show_error_toast(why),
        };
        let at = Gta6Placement {
            position: self.look_point().to_array(),
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale_xy: 1.0,
            scale_z: 1.0,
        };
        self.start_entity_edit(Edit::New {
            template,
            name,
            word,
            at,
        });
    }

    /// Take the entity selected out of the scanned map shown, as a job.
    pub(crate) fn remove_scanned_entity(&mut self) {
        if let Some(PickKind::Entity(index)) = self.workbench.maps.selected.as_ref().map(|p| p.kind)
        {
            self.start_entity_edit(Edit::Remove(index));
        }
    }

    fn start_entity_edit(&mut self, edit: Edit) {
        if let Err(why) = self.try_start_entity_edit(edit) {
            self.show_error_toast(why);
        }
    }

    /// The document holding the metadata tree of the body at `path`.
    pub(crate) fn meta_document_at(&self, path: &Path) -> Option<DocumentId> {
        (self.documents.iter())
            .find(|d| d.path.as_deref() == Some(path) && matches!(d.payload, DocPayload::Meta(_)))
            .map(|d| d.id)
    }

    /// The offsets of the bodies the finished whole scan of `archive` lists that may be map bodies.
    fn whole_scan_offsets(&self, archive: &Path) -> Option<Vec<u64>> {
        self.documents.iter().find_map(|d| match &d.payload {
            DocPayload::Rpf9(scan) if scan.path.as_path() == archive && scan.start == 0 => {
                let found = scan.found();
                let whole = matches!(found.ended, Some(ScanEnded::Whole));
                let offsets: Vec<u64> = (found.rows.iter())
                    .filter_map(|row| match row {
                        Row::Body(find) if starts(find) => Some(find.offset),
                        _ => None,
                    })
                    .collect();
                whole.then_some(offsets)
            }
            _ => None,
        })
    }

    fn try_start_entity_edit(&mut self, edit: Edit) -> Result<(), String> {
        let path = (self.scanned_map().map(|s| s.path.clone()))
            .ok_or_else(|| tr!("No scanned GTA VI map is shown.").to_string())?;
        let (archive, offset) = scanned_body(&path)
            .map(|(a, o)| (a.to_path_buf(), o))
            .ok_or_else(|| tr!("The scanned map's document is closed.").to_string())?;
        let doc = (self.meta_document_at(&path))
            .ok_or_else(|| tr!("The scanned map's document is closed.").to_string())?;
        let not_read = || tr!("The scanned map's metadata did not read.").to_string();
        let map_sections = match self.document(doc).map(|d| &d.payload) {
            Some(DocPayload::Meta(meta)) => meta.headerless_sections().ok_or_else(not_read)??,
            _ => return Err(not_read()),
        };
        // A new entity is an orphan copy of its template, so it keeps no link of it.
        let (sources, orphan) = match &edit {
            Edit::Add { from, orphan, .. } => (from.clone(), *orphan),
            Edit::New { .. } => (Vec::new(), true),
            Edit::Remove(index) => (vec![*index], false),
        };
        let (name, lists, levels) =
            match map::open(&map_sections.virtual_section, &map_sections.physical) {
                Ok(MapBody::Data(m)) => (
                    m.name,
                    m.prop_lists.len() + m.grass_lists.len(),
                    (sources.iter())
                        .map(|k| m.entities.get(*k).map(|e| e.lod_level))
                        .collect::<Vec<_>>(),
                ),
                Ok(MapBody::Types(_)) => return Err(MapGrowError::NotMapData.to_string()),
                Err(e) => return Err(e.to_string()),
            };
        let mut parents = Vec::new();
        // A copy goes after every index another map can name but those into the map's lists, and
        // one that keeps no link to another map changes no count there.
        let mut keeps_links = false;
        for (k, level) in sources.iter().zip(&levels) {
            let parent = lod_parent(&map_sections, *k).map_err(|e| e.to_string())?;
            if let Some((p, _)) = parent {
                parents.push(p);
                keeps_links |= !orphan && level.is_some_and(|l| matches!(l, 0 | 5));
            }
        }
        let alone = match edit {
            Edit::Add { .. } | Edit::New { .. } => lists == 0 && !keeps_links,
            Edit::Remove(_) => false,
        };
        // A loose map file holds no other body.
        let offsets = match archive == path || alone {
            true => Vec::new(),
            false => (self.whole_scan_offsets(&archive)).ok_or_else(|| {
                tr!(
                    "Open the whole scan of {archive}: the maps that name this one as a parent, and its own parent map, are found among the bodies it lists.",
                    archive = archive.display()
                )
            })?,
        };
        let offsets: Vec<u64> = offsets.into_iter().filter(|at| *at != offset).collect();
        // The maps open as documents are read as their trees now hold them.
        let mut revisions = vec![(path.clone(), self.document(doc).map_or(0, meta_revision))];
        let mut open = HashMap::new();
        for d in &self.documents {
            let Some(p) = d.path.as_deref().filter(|p| *p != path.as_path()) else {
                continue;
            };
            if !matches!(super::opened_map(p), Some(Ok(_))) {
                continue;
            }
            let Some((a, at)) = scanned_body(p) else {
                continue;
            };
            if a != archive.as_path() {
                continue;
            }
            if let DocPayload::Meta(meta) = &d.payload {
                if let Some(Ok(sections)) = meta.headerless_sections() {
                    revisions.push((p.to_path_buf(), meta.revision()));
                    open.insert(at, sections);
                }
            }
        }
        let mut archetypes = Gta6Archetypes::new();
        self.each_known_archetype(|a| {
            archetypes.insert(a.name_word, a.clone());
        });
        let (cancel, progress) = (Cancel::new(), Progress::new());
        let ended: Arc<Mutex<Option<Ended>>> = Arc::default();
        let job = Job {
            map: path,
            revisions,
            edit: edit.clone(),
            cancel: cancel.clone(),
            progress: progress.clone(),
            ended: Arc::clone(&ended),
        };
        std::thread::spawn(move || {
            let outcome = (|| -> Ended {
                let mut archetypes = archetypes;
                let keys = (name, parents.as_slice());
                let found = related(
                    &archive,
                    &offsets,
                    &open,
                    keys,
                    &mut archetypes,
                    (&cancel, &progress),
                )?;
                let Some(found) = found else {
                    return Ok(None);
                };
                make(map_sections, found, edit, &archetypes).map(Some)
            })();
            *ended.lock().unwrap_or_else(|p| p.into_inner()) = Some(outcome);
        });
        *running_job() = Some(job);
        Ok(())
    }

    /// Say in the job list how the edit that ended went, and make it where it was made.
    pub(super) fn poll_entity_edit(&mut self) {
        let job = {
            let mut held = running_job();
            if !held.as_ref().is_some_and(has_ended) {
                return;
            }
            held.take()
        };
        let Some(job) = job else {
            return;
        };
        let ended = job.ended.lock().unwrap_or_else(|p| p.into_inner()).take();
        let (outcome, said) = match ended {
            Some(Ok(Some(made))) => match self.make_entity_edit(&job, made) {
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
        if outcome == Outcome::Failed {
            self.show_error_toast(said.clone());
        }
        self.jobs.record(JobKind::ArchetypeSearch, outcome, said);
    }

    /// `made` taken by the map's document and each body's it renumbers, one step each.
    fn make_entity_edit(&mut self, job: &Job, made: Made) -> Result<String, String> {
        for (path, revision) in &job.revisions {
            let now = (self.meta_document_at(path))
                .and_then(|doc| self.document(doc))
                .map(meta_revision);
            if now != Some(*revision) {
                return Err(tr!("A map changed or closed while the maps linked to it were read: make the edit again.").to_string());
            }
        }
        let closed = || tr!("The scanned map's document is closed.").to_string();
        let archive = (scanned_body(&job.map).map(|(a, _)| a.to_path_buf())).ok_or_else(closed)?;
        let doc = self.meta_document_at(&job.map).ok_or_else(closed)?;
        let label = match &job.edit {
            Edit::Add { from, .. } if from.len() > 1 => {
                tr_n!("Added a copy", "Added {count} copies", from.len())
            }
            Edit::Add { from, .. } => {
                let shown = (self.scanned_map().and_then(|s| s.data()))
                    .and_then(|m| m.entities.get(*from.first()?))
                    .map(|e| archetype_shown(e.archetype_name))
                    .unwrap_or_default();
                tr!("Added an entity of {name}", name = shown)
            }
            Edit::New { name, .. } => {
                let shown = archetype_shown(*name);
                tr!("Added an entity of {name}", name = shown)
            }
            Edit::Remove(index) => tr!("Removed entity {index}", index = index),
        };
        let mut renumbered = Vec::new();
        for (offset, before, after) in made.others {
            let path = body_path(&archive, offset, View::Headerless);
            let other = match self.meta_document_at(&path) {
                Some(other) => other,
                None => self.open_linked_map(&path, &before)?,
            };
            self.make_map_step(other, &path, before, after, label.clone())?;
            renumbered.push(format!("{offset:#X}"));
        }
        let (before, after) = made.map;
        self.make_map_step(doc, &job.map, before, after, label.clone())?;
        self.workbench.maps.selected = None;
        self.refresh_scanned_map();
        if let Some(at) = made.at {
            let pick = Pick {
                source: job.map.display().to_string(),
                kind: PickKind::Entity(at),
            };
            self.pick_shown(None, None, Some(pick));
        }
        let extents = extents_said(made.extents);
        if made.extents == Gta6Extents::PositionOnly {
            self.show_warning_toast(extents.clone());
        }
        let edit = match renumbered.is_empty() {
            true => label,
            false => tr!(
                "{edit}. The maps it renumbers are open as documents of their own, each with this edit as one step: {maps}",
                edit = label,
                maps = renumbered.join(", ")
            ),
        };
        Ok(format!("{edit}. {extents} {}", length_said(made.bytes)))
    }

    /// The body at `path`, which `before` holds, opened as a document behind the one shown.
    pub(crate) fn open_linked_map(
        &mut self,
        path: &Path,
        before: &Rpf9Sections,
    ) -> Result<DocumentId, String> {
        let meta = MetaDocument::from_gta_vi_headerless(&before.virtual_section, &before.physical)?;
        super::keep(path, &before.virtual_section, &before.physical);
        let (active, workspace) = (self.active_document, self.active_workspace);
        let doc = self.insert_document(path.to_path_buf(), DocPayload::Meta(meta), None, None);
        (self.active_document, self.active_workspace) = (active, workspace);
        Ok(doc)
    }

    /// Document `doc` of the body at `path`, whose sections are `before`, given `after` as one step.
    pub(super) fn make_map_step(
        &mut self,
        doc: DocumentId,
        path: &Path,
        before: Rpf9Sections,
        after: Side,
        label: String,
    ) -> Result<(), String> {
        let mut part = MapPart {
            path: path.to_path_buf(),
            tree: after.tree,
            layout: Some(after.layout),
            other: after.sections,
            here: before,
        };
        let not_read = || tr!("The scanned map's metadata did not read.").to_string();
        let document = (self.document_mut(doc))
            .ok_or_else(|| tr!("The scanned map's document is closed.").to_string())?;
        if !part.swap(&mut document.payload) {
            return Err(not_read());
        }
        let part: Box<dyn Swap> = Box::new(part);
        let change = Change::Part {
            key: None,
            parts: vec![part],
        };
        self.record(doc, label, change);
        // Never folded into the next edit: entity numbers change under it.
        if let Some(document) = self.document_mut(doc) {
            document.history.seal();
        }
        Ok(())
    }
}

/// An archetype as the entity list names it: the harvested GTA VI name for its hash, else its hash.
fn archetype_shown(hash: u32) -> String {
    crate::state::gta6_names::name32(hash).unwrap_or_else(|| or_maps::Name::of(hash).shown())
}

/// How far east a duplicate stands from its source: one grid step where the grid snaps, else a metre.
fn duplicate_offset(grid_on: bool, grid: f32) -> [f32; 3] {
    let step = Some(grid).filter(|g| grid_on && g.is_finite() && *g > 0.0);
    [step.unwrap_or(1.0), 0.0, 0.0]
}

/// What an edit made of the map's stored extents, as the job list says it.
pub(super) fn extents_said(extents: Gta6Extents) -> String {
    match extents {
        Gta6Extents::Kept => tr!("The map's extents already hold it.").to_string(),
        Gta6Extents::Grown => tr!("The map's extents grew to hold it.").to_string(),
        Gta6Extents::PositionOnly => tr!("The box or stream distance of the archetype added is not known, so the map's extents were grown to hold its position only.").to_string(),
        Gta6Extents::Recomputed => {
            tr!("The map's entitiesExtents are recomputed over the boxes left.").to_string()
        }
        Gta6Extents::BoxNotKnown => tr!("The map's entitiesExtents are kept: the box of an entity left is in no open or found map types body.").to_string(),
    }
}

/// Whether the body grew or shrank, by its two sections' bytes before and after, and so which kind
/// of archive the archive's Save as… writes.
pub(super) fn length_said((before, after): (usize, usize)) -> String {
    match after.cmp(&before) {
        std::cmp::Ordering::Greater => tr!(
            "The body grew from {before} to {after} bytes, so the archive's Save as… writes a rebuilt archive, which the game refuses because only its maker can sign the table: a patched copy keeps every length its entry's chunks state.",
            before = before,
            after = after
        ),
        std::cmp::Ordering::Less => tr!(
            "The body shrank from {before} to {after} bytes, so the archive's Save as… writes a rebuilt archive, which the game refuses because only its maker can sign the table: a patched copy keeps every length its entry's chunks state.",
            before = before,
            after = after
        ),
        std::cmp::Ordering::Equal => tr!(
            "The body keeps its length of {bytes} bytes, so the archive's Save as… writes a patched copy where it deflates into its entry's chunks, whose table is unchanged and which no run of the game has loaded, else a rebuilt archive, which the game refuses because only its maker can sign the table.",
            bytes = before
        ),
    }
}

/// The revision of a metadata document's tree; 0 for any other document.
fn meta_revision(d: &crate::state::Document) -> u64 {
    match &d.payload {
        DocPayload::Meta(meta) => meta.revision(),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use or_io::container::rpf::Rpf9Form;
    use or_io::meta::Value;

    use super::*;

    fn sections(byte: u8) -> Rpf9Sections {
        Rpf9Sections {
            form: Rpf9Form::BlockMapped,
            virtual_section: vec![byte; 4],
            physical: Vec::new(),
        }
    }

    fn tree(value: u64) -> MetaInstance {
        let mut t = MetaInstance::new("CMapData");
        t.set("flags", Value::UInt(value));
        t
    }

    #[test]
    fn a_map_part_puts_each_side_s_tree_and_sections_in_and_bumps_the_revision() {
        let mut meta = MetaDocument::empty();
        meta.parsed.as_mut().expect("a tree").instance = tree(1);
        let mut payload = DocPayload::Meta(meta);
        let revision = |p: &DocPayload| match p {
            DocPayload::Meta(m) => (m.revision(), m.parsed.as_ref().map(|t| t.instance.clone())),
            _ => panic!("a metadata document"),
        };
        let mut part = MapPart {
            path: PathBuf::from("a_map_part_puts_each_side_in/0x10.rbm"),
            tree: tree(2),
            layout: None,
            other: sections(2),
            here: sections(1),
        };
        assert!(part.swap(&mut payload));
        assert_eq!(revision(&payload), (1, Some(tree(2))));
        assert_eq!(
            (part.tree.clone(), part.here.clone()),
            (tree(1), sections(2))
        );
        assert!(part.swap(&mut payload));
        assert_eq!(revision(&payload), (2, Some(tree(1))));
        assert_eq!(part.here, sections(1), "the sections of the side put back");

        let mut other = DocPayload::Text(crate::state::TextDocument::empty());
        assert!(!part.swap(&mut other), "no tree to swap with");
        assert_eq!(part.tree, tree(2), "and nothing changed");
    }

    #[test]
    fn the_edit_says_whether_the_body_grew_and_so_which_kind_of_archive_its_save_ends_in() {
        let grew = length_said((10, 26));
        assert!(grew.contains("grew from 10 to 26 bytes"), "{grew}");
        assert!(
            grew.contains("rebuilt archive, which the game refuses"),
            "{grew}"
        );
        let shrank = length_said((26, 10));
        assert!(shrank.contains("shrank from 26 to 10 bytes"), "{shrank}");
        assert!(shrank.contains("rebuilt archive"), "{shrank}");
        let kept = length_said((10, 10));
        assert!(kept.contains("keeps its length of 10 bytes"), "{kept}");
        assert!(kept.contains("patched copy where it deflates"), "{kept}");
        assert!(kept.contains("no run of the game"), "{kept}");
        let only = extents_said(Gta6Extents::PositionOnly);
        assert!(only.contains("position only"), "{only}");
        assert_ne!(
            extents_said(Gta6Extents::Kept),
            extents_said(Gta6Extents::Grown)
        );
    }

    #[test]
    fn an_edit_of_sections_that_are_no_map_is_refused_before_any_body_is_written() {
        // The refusal is the map's own read's, made before any related body is looked at.
        let s = sections(0);
        let why = match map::open(&s.virtual_section, &s.physical) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("four zero bytes read as a map"),
        };
        let none = Gta6Archetypes::new();
        let refused = make(sections(0), Vec::new(), Edit::Remove(0), &none);
        assert_eq!(refused.err(), Some(why.clone()));
        let refused = make(
            sections(0),
            vec![(0x10, sections(1))],
            Edit::Add {
                from: vec![0, 1],
                orphan: true,
                offset: [0.0; 3],
            },
            &none,
        );
        assert_eq!(refused.err(), Some(why.clone()));
        let new = Edit::New {
            template: 0,
            name: 1,
            word: 2,
            at: Gta6Placement {
                position: [0.0; 3],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale_xy: 1.0,
                scale_z: 1.0,
            },
        };
        let refused = make(sections(0), Vec::new(), new, &none);
        assert_eq!(refused.err(), Some(why));
    }

    #[test]
    fn a_duplicate_stands_a_grid_step_east_of_its_source_or_a_metre_where_none_snaps() {
        assert_eq!(duplicate_offset(true, 0.5), [0.5, 0.0, 0.0]);
        assert_eq!(duplicate_offset(false, 0.5), [1.0, 0.0, 0.0]);
        assert_eq!(duplicate_offset(true, 0.0), [1.0, 0.0, 0.0]);
        assert_eq!(duplicate_offset(true, f32::NAN), [1.0, 0.0, 0.0]);
    }

    #[test]
    fn the_map_screen_adds_and_removes_on_a_scanned_map_only_where_the_edit_can_start() {
        use or_io::gta6::map::{Aabb, MapData};

        let _serial = crate::ui::theme::serial();
        let dir = tempfile::tempdir().expect("a scratch directory");
        // An archive's head, so the map's path names a body of it.
        let archive = dir.path().join("a.rpf");
        let head = or_io::container::rpf::RPF9_MAGIC.to_le_bytes();
        std::fs::write(&archive, [&head[..], &[0; 0x3C]].concat()).expect("written");
        let path = archive.join("0x10.rbm");
        let box_of = |x: f32| Aabb {
            min: [-x; 3],
            max: [x; 3],
        };
        let m = MapData {
            name: 1,
            name_word: 2,
            parent: 0,
            hash_6c0f9c8c: 0,
            hash_9e8d32a0: 0,
            hash_ec16451d: 0,
            hash_36c898aa: 0,
            flags: 0,
            content_flags: 0,
            streaming_extents: box_of(500.0),
            entities_extents: box_of(50.0),
            entities: Vec::new(),
            prop_lists: Vec::new(),
            grass_lists: Vec::new(),
        };
        super::super::keep_read(&path, MapBody::Data(m));
        let mut state = AppState::new();
        let meta = DocPayload::Meta(MetaDocument::empty());
        let doc = state.insert_document(path.clone(), meta, None, None);
        state.active_document = Some(doc);
        state.refresh_scanned_map();
        let offered = |state: &AppState, action| {
            let command = crate::ui::commands::of(state, action).expect("the command");
            command.enabled.is_ok()
        };
        use crate::ui::commands::Action;
        assert!(offered(&state, Action::AddEntity));
        assert!(!offered(&state, Action::RemoveEntity), "no entity selected");
        // A tree with no layout writes no sections, so the edit says why and starts no job.
        state.toasts.clear();
        state.add_scanned_entity();
        assert!(job().is_none());
        let said = crate::state::opening_an_rpf9_archive::said;
        let why = ["The scanned map's metadata did not read."];
        assert!(
            said(&state, crate::state::ToastType::Error, &why),
            "{:?}",
            state.toasts
        );
        assert!(!state.document(doc).expect("open").history.can_undo());
    }
}
