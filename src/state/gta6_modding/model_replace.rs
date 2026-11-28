//! One geometry of a scanned GTA VI drawable replaced from one glTF mesh primitive, as `model
//! replace --geometry` replaces it: worked out on a worker over the body read again with the
//! document's earlier geometry replaces, put in the document as one step of undo, and made again
//! over the body at save, after the document's other edits.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use or_interchange::Scene;
use or_io::container::rpf::{read_rpf9_body, Rpf9BodyKind, Rpf9Role, Rpf9Sections};
use or_io::gta6::headerless::{
    read_dictionary, read_drawable, read_drawable_with_bound, Drawable, Entry, Geometry,
    GeometryAt, HeaderlessError, Resource,
};

use crate::state::document::Document;
use crate::state::edit_history::{Change, Swap};
use crate::state::gta6_edit::EditSections;
use crate::state::gta6_resource_save::EditedSave;
use crate::state::jobs::{JobKind, Outcome, Then};
use crate::state::{AppState, DocPayload, DocumentId};

/// The most bytes a replace reads of a body again.
const BODY_LIMIT: u64 = 1 << 30;

/// One geometry replace made to a document: the dictionary entry whose drawable holds it, `None`
/// for the body's own or its fragment's, the geometry, and the mesh it was read from.
#[derive(Clone)]
struct Held {
    code: Option<u32>,
    at: GeometryAt,
    scene: Arc<Scene>,
}

/// The replaces made to each scanned body, by its document's path, oldest first.
// ponytail: one map for the whole app, as the glTF imports' is; an undo swaps a path's list.
static HELD: Mutex<BTreeMap<PathBuf, Vec<Held>>> = Mutex::new(BTreeMap::new());

fn held() -> MutexGuard<'static, BTreeMap<PathBuf, Vec<Held>>> {
    HELD.lock().unwrap_or_else(|p| p.into_inner())
}

/// What a worker made: the geometry as the body reads back with it, the drawable's box, and what
/// the replace says it wrote.
type Made = (
    Result<Geometry, HeaderlessError>,
    [f32; 3],
    [f32; 3],
    Vec<String>,
);

/// A replace a worker finished, waiting for the next poll to put it in its document.
struct Ended {
    doc: DocumentId,
    path: PathBuf,
    mesh: PathBuf,
    held: Held,
    made: Result<Made, String>,
}

// ponytail: one list for the process; a poll takes the replaces of the documents its app holds.
static ENDED: Mutex<Vec<Ended>> = Mutex::new(Vec::new());

fn ended() -> MutexGuard<'static, Vec<Ended>> {
    ENDED.lock().unwrap_or_else(|p| p.into_inner())
}

/// Forget the replaces of the body at `path`, which opens anew with none.
pub(crate) fn forget(path: &Path) {
    held().remove(path);
}

fn how(h: &Held) -> or_cli::GeometryReplace {
    or_cli::GeometryReplace {
        entry: h.code,
        at: h.at,
        primitive: None,
        fill_missing: false,
    }
}

/// The body at `offset` of `archive` read again, as sections, and its role.
fn body(archive: &Path, offset: u64) -> Result<(Rpf9Sections, Rpf9Role), String> {
    let file = std::fs::File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let (find, bytes) = read_rpf9_body(&file, offset, BODY_LIMIT).map_err(|e| e.to_string())?;
    let sections = Rpf9Sections::of(&find, &bytes).ok_or_else(|| {
        tr!("The body is not a resource, so no edit of it is written.").to_string()
    })?;
    let role = match find.kind {
        Rpf9BodyKind::Zlib(run) => run.signature.and_then(|s| s.role()),
        _ => None,
    };
    let role = role.ok_or_else(|| tr!("The body's role is not known.").to_string())?;
    Ok((sections, role))
}

fn only_a_drawable() -> String {
    tr!("Only a GTA VI drawable, fragment or dictionary entry takes its geometry from a glTF.")
        .to_string()
}

/// The drawable `code` names in sections of `role`: its own or its fragment's for `None`.
fn drawable_read(s: &Rpf9Sections, role: Rpf9Role, code: Option<u32>) -> Result<Drawable, String> {
    let (v, p) = (&s.virtual_section, Some(s.physical.as_slice()));
    let read = match (role, code) {
        (Rpf9Role::Drawable, None) => read_drawable(v, p),
        (Rpf9Role::DrawableWithBound, None) => read_drawable_with_bound(v, p).map(|r| r.drawable),
        (Rpf9Role::Dictionary, Some(code)) => {
            let entries = read_dictionary(v, p).map_err(|e| e.to_string())?.entries;
            return (entries.into_iter())
                .find_map(|(c, e)| match e {
                    Ok(Entry::Drawable(d)) if c == code => Some(*d),
                    _ => None,
                })
                .ok_or_else(only_a_drawable);
        }
        _ => return Err(only_a_drawable()),
    };
    read.map_err(|e| e.to_string())
}

/// The body read again with `earlier` and then `new` made to it: the new geometry as it reads
/// back, the drawable's box, and the replace's lines.
fn made(archive: &Path, offset: u64, earlier: &[Held], new: &Held) -> Result<Made, String> {
    let (mut sections, role) = body(archive, offset)?;
    for h in earlier {
        sections = or_cli::replace_gta6_geometry(&sections, role, &h.scene, &how(h))?.0;
    }
    let (sections, lines) = or_cli::replace_gta6_geometry(&sections, role, &new.scene, &how(new))?;
    let mut d = drawable_read(&sections, role, new.code)?;
    let gone = || tr!("The replaced geometry does not read back.").to_string();
    let models = (d.levels.get_mut(new.at.level))
        .and_then(Option::take)
        .ok_or_else(gone)?;
    let mut model = models.into_iter().nth(new.at.model).ok_or_else(gone)?;
    if new.at.geometry >= model.geometries.len() {
        return Err(gone());
    }
    let geometry = model.geometries.swap_remove(new.at.geometry);
    Ok((geometry, d.box_min, d.box_max, lines))
}

/// The drawable of `resource` that `code` names: its own or its fragment's for `None`, a
/// dictionary's entry otherwise.
fn drawable_in(resource: &mut Resource, code: Option<u32>) -> Option<&mut Drawable> {
    match (resource, code) {
        (Resource::Drawable(d), None) => Some(d),
        (Resource::DrawableWithBound(r), None) => Some(&mut r.drawable),
        (Resource::Dictionary(dict), Some(code)) => {
            (dict.entries.iter_mut()).find_map(|(c, e)| match e {
                Ok(Entry::Drawable(d)) if *c == code => Some(&mut **d),
                _ => None,
            })
        }
        _ => None,
    }
}

/// That drawable of a document's payload, while no other holder of the body is reading it.
fn drawable_mut(payload: &mut DocPayload, code: Option<u32>) -> Option<&mut Drawable> {
    let DocPayload::Gta6Drawable(resource) = payload else {
        return None;
    };
    drawable_in(Arc::get_mut(resource)?, code)
}

fn geometry_mut(
    payload: &mut DocPayload,
    code: Option<u32>,
    at: GeometryAt,
) -> Option<&mut Result<Geometry, HeaderlessError>> {
    let models = drawable_mut(payload, code)?
        .levels
        .get_mut(at.level)?
        .as_mut()?;
    models.get_mut(at.model)?.geometries.get_mut(at.geometry)
}

/// A step's list of replaces of the body at `path`: the one the map does not hold now.
struct Replaces {
    path: PathBuf,
    other: Vec<Held>,
}

impl Swap for Replaces {
    fn swap(&mut self, _: &mut DocPayload) -> bool {
        let mut map = held();
        let now = map.entry(self.path.clone()).or_default();
        std::mem::swap(now, &mut self.other);
        true
    }
}

/// The GTA VI drawable row's `edited_sections`: every other edit of the document, its glTF imports
/// included, then each geometry replace it holds made again over the body, oldest first.
pub(crate) fn edited_save(document: &Document) -> Option<Result<EditedSave, String>> {
    let save = crate::state::gta6_gltf_import::edited_save(document)?;
    let list = (document.path.as_deref()).and_then(|p| held().get(p).cloned());
    let Some(list) = list.filter(|l| !l.is_empty()) else {
        return Some(save);
    };
    Some(save.map(|save| match save {
        EditedSave::Body {
            archive,
            offset,
            edit,
        } => {
            let edit: Arc<EditSections> = Arc::new(move |role, sections| {
                edit(role, sections)?;
                let role = role.ok_or_else(|| tr!("The body's role is not known.").to_string())?;
                for h in &list {
                    *sections = or_cli::replace_gta6_geometry(sections, role, &h.scene, &how(h))?.0;
                }
                Ok(())
            });
            EditedSave::Body {
                archive,
                offset,
                edit,
            }
        }
        other => other,
    }))
}

impl AppState {
    /// Replace geometry `at` of the drawable document `doc` shows from the glTF at `mesh`, on a
    /// worker; a poll puts it in the document as one step of undo, or says why it is refused.
    pub(crate) fn replace_gta6_geometry(&mut self, doc: DocumentId, at: GeometryAt, mesh: PathBuf) {
        if let Err(why) = self.start_geometry_replace(doc, at, mesh) {
            self.show_error_toast(why);
        }
    }

    fn start_geometry_replace(
        &mut self,
        doc: DocumentId,
        at: GeometryAt,
        mesh: PathBuf,
    ) -> Result<(), String> {
        let document = self.document(doc).ok_or_else(only_a_drawable)?;
        let DocPayload::Gta6Drawable(resource) = &document.payload else {
            return Err(only_a_drawable());
        };
        let selection = self.selection.selected(doc);
        let code = crate::state::gta6_edit::drawable_code(resource, selection)
            .ok_or_else(only_a_drawable)?;
        let no_file = || {
            tr!("This body has no file to be read again from, so no glTF replaces its geometry.")
                .to_string()
        };
        let path = document.path.clone().ok_or_else(no_file)?;
        let (archive, offset) = crate::state::rpf9_scan::scanned_body(&path)
            .map(|(archive, offset)| (archive.to_path_buf(), offset))
            .ok_or_else(no_file)?;
        let earlier = held().get(&path).cloned().unwrap_or_default();
        let name = crate::state::jobs::file_name(&mesh);
        self.show_toast(tr!(
            "Replacing geometry {geometry} of model {model}, level {level} from {mesh}",
            geometry = at.geometry,
            model = at.model,
            level = at.level,
            mesh = name
        ));
        std::thread::spawn(move || {
            let read = std::fs::read(&mesh)
                .map_err(|e| tr!("{mesh} did not read: {e}", e = e, mesh = name))
                .and_then(|source| {
                    or_interchange::gltf::read::load(&mesh, &source).map_err(|e| {
                        tr!(
                            "{mesh} is not a mesh this can read: {e}",
                            e = e,
                            mesh = name
                        )
                    })
                });
            let (worked, scene) = match read {
                Ok(scene) => {
                    let new = Held {
                        code,
                        at,
                        scene: Arc::new(scene),
                    };
                    (made(&archive, offset, &earlier, &new), new.scene)
                }
                Err(why) => (Err(why), Arc::new(Scene::default())),
            };
            ended().push(Ended {
                doc,
                path,
                mesh,
                held: Held { code, at, scene },
                made: worked,
            });
        });
        Ok(())
    }

    /// Put each finished geometry replace into its document, or say why it was refused.
    pub(in crate::state) fn poll_gta6_geometry_replaces(&mut self) {
        let done: Vec<Ended> = {
            let mut list = ended();
            let (mine, rest) = std::mem::take(&mut *list)
                .into_iter()
                .partition(|e| self.document(e.doc).is_some());
            *list = rest;
            mine
        };
        for e in done {
            self.apply_geometry_replace(e);
        }
    }

    fn apply_geometry_replace(&mut self, e: Ended) {
        let Ended {
            doc,
            path,
            mesh,
            held: new,
            made,
        } = e;
        let name = crate::state::jobs::file_name(&mesh);
        let (fresh, box_min, box_max, lines) = match made {
            Ok(made) => made,
            Err(why) => {
                let said = tr!(
                    "The geometry is not replaced from {mesh}: {reason}",
                    mesh = name,
                    reason = why
                );
                self.jobs
                    .record(JobKind::Gltf, Outcome::Failed, said.clone());
                return self.show_error_toast(said);
            }
        };
        let busy = || {
            tr!("The geometry is not replaced while a task reads the body; replace it again once it ends.")
        };
        let (code, at) = (new.code, new.at);
        let Some(document) = self.document_mut(doc) else {
            return;
        };
        if document.path.as_deref() != Some(path.as_path()) {
            return;
        }
        let Some(slot) = geometry_mut(&mut document.payload, code, at) else {
            return self.show_error_toast(busy());
        };
        let before = std::mem::replace(slot, fresh);
        let Some(drawable) = drawable_mut(&mut document.payload, code) else {
            return self.show_error_toast(busy());
        };
        let min = std::mem::replace(&mut drawable.box_min, box_min);
        let max = std::mem::replace(&mut drawable.box_max, box_max);
        let mut list = held().get(&path).cloned().unwrap_or_default();
        list.push(new);
        let other = held().insert(path.clone(), list).unwrap_or_default();
        let mut change = Change::part("gta6 geometry replace", before, move |p| {
            geometry_mut(p, code, at)
        })
        .and_part(min, move |p| drawable_mut(p, code).map(|d| &mut d.box_min))
        .and_part(max, move |p| drawable_mut(p, code).map(|d| &mut d.box_max));
        if let Change::Part { parts, .. } = &mut change {
            parts.push(Box::new(Replaces { path, other }));
        }
        self.record(
            doc,
            tr!("Replace a geometry from {mesh}", mesh = name),
            change,
        );
        // A replace is a step of its own, never folded into the next.
        if let Some(document) = self.document_mut(doc) {
            document.history.seal();
        }
        let said = tr!(
            "Geometry {geometry} of model {model}, level {level} replaced from {mesh}: {lines}. Save into a copy of the archive writes a patched copy where the body still fits its entry's chunks, which a larger geometry rarely does, else a rebuilt archive, which the game refuses.",
            geometry = at.geometry,
            model = at.model,
            level = at.level,
            mesh = name,
            lines = lines.join("; ")
        );
        self.jobs
            .record(JobKind::Gltf, Outcome::Done(Then::Show(doc)), said.clone());
        self.show_toast(said);
    }
}

#[cfg(test)]
#[path = "model_replace_tests.rs"]
mod tests;
