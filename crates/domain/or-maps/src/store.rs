//! GTA V's edit store behind the world contract: a project's maps content as the store, an entity of the mounted install placed
//! or deleted there through [`crate::first_edit`], held unwritten in a [`Session`] until a flush, and each map an edit changed
//! answered as a body the driver draws in place of the install's.
//!
//! An envelope of [`PLACE`] or [`DELETE`] names an entity as a pick names it: the logical path of its map file, its place there and
//! the guid and archetype it states. Its inverse, and the inverse of that, is an envelope of [`OPERATIONS`]: the operations of
//! [`crate::operation`] the session gave, each stating the state of its source it applies to.
//!
//! ⚠ **The import is written and is not taken back by an inverse.** The first edit of a map file of the game makes a source of it,
//! on disk, at the apply. The inverse puts the source's map back as the game's file states it and leaves the source where it is; a
//! source in that state is guarded as the game's file is, so an operation and its inverse leave every guard as it was.
//!
//! ⚠ **A place is a place in what the session holds.** Once a map file is a source, the entity an envelope names is the one at
//! that place of the source as the operations done so far leave it, which is what a body answered here was built from.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use or_io::decl::File;
use or_io::meta::typed::CMapData;
use or_project::{Container, Module, ModuleKind, Target};
use or_world::contract::{
    Address, Applied, Base, EditError, EditPlace, EditSession, EditTitle, Envelope, Guard, MapBody,
    OperationId, OperationKind, WorldInstall, Written,
};
use or_world::model::{Index, MapId};
use or_world_gta5::{linked, Addressed, Gta5World, EDIT_LABELS};
use serde::{Deserialize, Serialize};

use crate::first_edit::{self, Change, Edit, Place, Record, Which};
use crate::model::Maps;
use crate::operation::{self, Operation, PoseData, Session};

/// Stand an entity at a pose.
pub const PLACE: OperationId = OperationId(1);
/// Take an entity out with the far models that stood for it alone.
pub const DELETE: OperationId = OperationId(2);
/// A list of operations of [`crate::operation`], as an inverse states them.
pub const OPERATIONS: OperationId = OperationId(3);

/// The token of a map file no edit stands in: the game's file, or a source that holds it as the import made it.
const AS_THE_GAME_HOLDS_IT: Guard = Guard::Unwritten(0);

/// What a file name of a project ends in.
const PROJECT: &str = "openrage-proj";

/// GTA V's edit store, opened over a project's folder.
pub struct Gta5Edits;

/// GTA V's install and the index its maps are rows of, as an edit reads them.
#[derive(Clone, Copy)]
pub struct World<'a> {
    pub install: &'a Gta5World,
    pub index: &'a Index,
}

impl<'a> World<'a> {
    /// The world `install` is, where it is GTA V's own.
    pub fn of(install: &'a (dyn WorldInstall + '_), index: &'a Index) -> Result<Self, EditError> {
        let own = install
            .own()
            .and_then(|own| own.downcast_ref::<Gta5World>());
        let install = own.ok_or_else(|| {
            EditError::Refused("the world is not a GTA V install, which this store edits".into())
        })?;
        linked(index)?;
        Ok(Self { install, index })
    }

    /// The row and the logical path of the map called by the hash `name`, as the mount loads it.
    fn named(&self, name: u32) -> Option<(MapId, String)> {
        let linked = linked(self.index).ok()?;
        Some((
            linked.row_of(name)?,
            linked.world.map(name)?.logical.clone(),
        ))
    }
}

impl first_edit::Game for World<'_> {
    fn edition(&self) -> Target {
        match self.install.game().game.generation().is_gen9() {
            true => Target::Enhanced,
            false => Target::Legacy,
        }
    }

    fn read(&self, logical: &str) -> Option<Vec<u8>> {
        self.install.game().vfs.open(logical)
    }

    fn lies_at(&self, logical: &str) -> Option<String> {
        self.install.game().vfs.locate(logical)
    }

    fn map_file(&self, name: u32) -> Option<String> {
        let world = &linked(self.index).ok()?.world;
        world.map(name).map(|map| map.logical.clone())
    }

    fn maps_under(&self, parent: u32) -> Vec<String> {
        let Ok(linked) = linked(self.index) else {
            return Vec::new();
        };
        let under = (linked.world.maps().iter()).filter(|map| map.parent == parent);
        under.map(|map| map.logical.clone()).collect()
    }
}

/// The maps content of a project the store writes to.
#[derive(Debug, Clone)]
pub struct Project {
    /// The project file.
    pub file: PathBuf,
    pub container: Container,
    module: usize,
}

fn refused(why: impl std::fmt::Display) -> EditError {
    EditError::Refused(why.to_string())
}

impl Project {
    /// The project whose file is `file` and states `container`, with the first maps content it holds itself.
    pub fn of(file: &Path, container: Container) -> Result<Self, EditError> {
        let own = |module: &Module| module.kind == ModuleKind::Maps && !module.is_link();
        let module = container.modules.iter().position(own).ok_or_else(|| {
            refused(
                "the project holds no maps content of its own for an edit of the world to go to",
            )
        })?;
        Ok(Self {
            file: file.to_path_buf(),
            container,
            module,
        })
    }

    /// The one project of `folder`.
    pub fn in_folder(folder: &Path) -> Result<Self, EditError> {
        let io = |source| EditError::Io {
            what: folder.display().to_string(),
            source,
        };
        let mut files: Vec<PathBuf> = (std::fs::read_dir(folder).map_err(io)?)
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| path.extension().is_some_and(|ends| ends == PROJECT))
            .collect();
        files.sort();
        let [file] = files.as_slice() else {
            return Err(refused(format!(
                "{} holds {} project files, and an edit store is opened over the folder of one",
                folder.display(),
                files.len()
            )));
        };
        let project = or_project::Project::load(file).map_err(|source| EditError::Io {
            what: file.display().to_string(),
            source,
        })?;
        Self::of(file, project.container)
    }

    pub fn place(&self) -> Place<'_> {
        Place {
            project: &self.file,
            container: &self.container,
            module: &self.container.modules[self.module],
        }
    }

    /// The folder of the maps content, which a session of the store is opened over.
    pub fn folder(&self) -> Result<PathBuf, EditError> {
        let place = self.place();
        crate::plan::module_folder_to_edit(place.project, place.container, place.module)
            .map_err(refused)
    }
}

/// What a caller keeps between the applies of one session of the store.
#[derive(Debug, Clone, Default)]
pub struct Kept {
    /// Each source an import of this session made, with the state it was in as the import made it.
    as_imported: BTreeMap<String, String>,
}

/// What an envelope of [`PLACE`] or [`DELETE`] holds: the entity as a pick names it, and what to do to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    /// The logical path of the map file in the mounted install.
    file: String,
    /// The entity's place in that file as the store holds it.
    place: u32,
    /// The guid and the archetype the entity at that place states, held against the file.
    guid: u32,
    archetype: u32,
    change: Change,
}

/// What an envelope of [`OPERATIONS`] holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed {
    operations: Vec<Operation>,
}

fn envelope(
    kind: OperationId,
    at: &Addressed,
    archetype: u64,
    change: Change,
    guard: Guard,
) -> Envelope {
    let asked = Asked {
        file: at.file.clone(),
        place: at.place,
        guid: at.guid,
        // A GTA V archetype is named by a 32-bit hash: the low word is all of it.
        archetype: archetype as u32,
        change,
    };
    Envelope {
        kind,
        at: vec![(Address(at.file.clone()), guard)],
        // An `Asked` is plain data, which always has a JSON.
        body: serde_json::to_vec(&asked).unwrap_or_default().into(),
    }
}

/// The envelope that stands the entity `at` names, of `archetype`, at `pose`; `guard` is how the store holds its map file.
pub fn place(at: &Addressed, archetype: u64, pose: PoseData, guard: Guard) -> Envelope {
    envelope(PLACE, at, archetype, Change::Place { pose }, guard)
}

/// The envelope that stands the entity `at` names, of `archetype`, at `position`, turned and scaled as its file states.
pub fn move_to(at: &Addressed, archetype: u64, position: [f32; 3], guard: Guard) -> Envelope {
    envelope(PLACE, at, archetype, Change::Move { position }, guard)
}

/// The envelope that stands the entity `at` names, of `archetype`, at `position` turned by `rotation`, scaled as its file states.
// ⚠ What a screen with no field for a scale asks: a scale read back from where a thing is drawn is another scale in its last bits.
pub fn turn_to(
    at: &Addressed,
    archetype: u64,
    position: [f32; 3],
    rotation: [f32; 4],
    guard: Guard,
) -> Envelope {
    let change = Change::Turn { position, rotation };
    envelope(PLACE, at, archetype, change, guard)
}

/// The envelope that scales the entity `at` names, of `archetype`, by `scale_xy` across and `scale_z` up, standing and turned as its file states.
pub fn scale_to(
    at: &Addressed,
    archetype: u64,
    scale_xy: f32,
    scale_z: f32,
    guard: Guard,
) -> Envelope {
    let change = Change::Scale { scale_xy, scale_z };
    envelope(PLACE, at, archetype, change, guard)
}

/// The envelope that takes out the entity `at` names, of `archetype`, with its chain of far models.
pub fn delete(at: &Addressed, archetype: u64, guard: Guard) -> Envelope {
    envelope(DELETE, at, archetype, Change::Delete, guard)
}

/// What an apply came to, beside what the contract says of it.
pub struct Stepped {
    pub applied: Applied,
    /// The operations done, in order, and what takes them back, the last first, each stating the state of the session it applies to.
    pub operations: Vec<Operation>,
    pub undo: Vec<Operation>,
    /// The record of the edit, for a [`PLACE`] or a [`DELETE`]: what it imported and what a person is told.
    pub record: Option<Record>,
    /// What an operation of a list went without, a sentence each.
    pub notes: Vec<String>,
    /// The body of each map the apply changed, as the session now holds it.
    pub bodies: Vec<(MapId, Arc<dyn MapBody>)>,
}

/// The source of the content in `folder` that holds the map file at the logical path `file`, where one does.
fn source_of(world: &World<'_>, folder: &Path, file: &str) -> Result<Option<String>, EditError> {
    let model = Maps::read(folder).map_err(refused)?;
    Ok(first_edit::held_as(folder, &model, world, file))
}

/// What says the map file at `at` stands as it does now in the content `session` is over.
pub fn guard_in(world: &World<'_>, kept: &Kept, session: &mut Session, at: &Address) -> Guard {
    let folder = session.folder().to_path_buf();
    let Ok(Some(source)) = source_of(world, &folder, &at.0) else {
        return AS_THE_GAME_HOLDS_IT;
    };
    match session.state_of(&source) {
        Ok(state) if kept.as_imported.get(&source) == Some(&state) => AS_THE_GAME_HOLDS_IT,
        Ok(state) => Guard::Written(state.into_bytes().into()),
        // A source that does not read is in no state an operation was made for.
        Err(_) => Guard::Written(Box::default()),
    }
}

/// Whether the map file at `at` stands as `guard` says: by the token of the game's file, or in a state the session knows by that name.
// ⚠ By the session's own names of a state and not by the one name it gives now: a flush names the state it wrote by its digest,
// and a guard taken before it states the token, which is the same state.
fn guard_holds(
    world: &World<'_>,
    kept: &Kept,
    session: &mut Session,
    at: &Address,
    guard: &Guard,
) -> bool {
    let now = guard_in(world, kept, session, at);
    let (Guard::Written(name), Guard::Written(_)) = (guard, &now) else {
        return now == *guard;
    };
    let folder = session.folder().to_path_buf();
    let source = source_of(world, &folder, &at.0).ok().flatten();
    let name = std::str::from_utf8(name).ok();
    (source.zip(name)).is_some_and(|(source, name)| session.stands_as(&source, name))
}

/// The map file `source` cooks to as `session` holds it, as the body of its row, with that row and its logical path in the install.
fn held_body(
    world: &World<'_>,
    session: &mut Session,
    source: &str,
) -> Result<(MapId, String, Arc<dyn MapBody>), EditError> {
    let said = |refused: operation::Error| self::refused(refused);
    let map = session.map(source).map_err(said)?;
    let (row, file) = world.named(map.name.hash).ok_or_else(|| {
        refused(format!(
            "`{source}` cooks to a map the install does not load, so the world has no place to draw it at"
        ))
    })?;
    let bytes = map.to_bytes().map_err(refused)?;
    let body = world.install.body_from(world.index, row, &bytes)?;
    Ok((row, file, body))
}

/// The body of the map the source `source` cooks to, as `session` holds it, with its row.
pub fn body_in(
    world: &World<'_>,
    session: &mut Session,
    source: &str,
) -> Result<(MapId, Arc<dyn MapBody>), EditError> {
    held_body(world, session, source).map(|(row, _, body)| (row, body))
}

/// The body of each map file the content `session` is over holds as a source, with its row: what a world opened over the project draws in place of the install's.
// ⚠ Every source is read for it: a source that is no map file of the install gives none.
pub fn held_bodies(world: &World<'_>, session: &mut Session) -> Vec<(MapId, Arc<dyn MapBody>)> {
    let sources = session.sources();
    let bodies = sources
        .iter()
        .filter_map(|source| body_in(world, session, source).ok());
    bodies.collect()
}

fn of_operation(world: &World<'_>, session: &mut Session, refused: operation::Error) -> EditError {
    let stale = match &refused {
        operation::Error::Stale { at, .. } => Some(at.clone()),
        operation::Error::InList { refused, .. } => match &**refused {
            operation::Error::Stale { at, .. } => Some(at.clone()),
            _ => None,
        },
        _ => None,
    };
    let Some(source) = stale else {
        return self::refused(refused);
    };
    let file = held_body(world, session, &source).map(|(_, file, _)| file);
    EditError::Stale(Address(file.unwrap_or(source)))
}

/// Refuse an entity that is not the one `asked` names: another guid or archetype at its place, or no entity there.
fn same_entity(map: &CMapData, asked: &Asked) -> Result<(), EditError> {
    let there = map.entities.get(asked.place as usize);
    match there.map(|entity| (entity.guid, entity.archetype_name.hash)) {
        Some(stated) if stated == (asked.guid, asked.archetype) => Ok(()),
        _ => Err(EditError::Stale(Address(asked.file.clone()))),
    }
}

/// Apply `op` to the content of `project` through `session`, which holds it unwritten; refused where a guard is stale or the entity it names is no longer at its place.
pub fn apply_in(
    world: &World<'_>,
    project: &Project,
    kept: &mut Kept,
    session: &mut Session,
    op: &Envelope,
) -> Result<Stepped, EditError> {
    let folder = project.folder()?;
    for (at, guard) in &op.at {
        if !guard_holds(world, kept, session, at, guard) {
            return Err(EditError::Stale(at.clone()));
        }
    }
    let malformed = |e: serde_json::Error| EditError::Malformed(e.to_string());
    let (operations, undo, record, notes) = match op.kind {
        PLACE | DELETE => {
            let asked: Asked = serde_json::from_slice(&op.body).map_err(malformed)?;
            if (op.kind == DELETE) != (asked.change == Change::Delete) {
                return Err(EditError::Malformed(
                    "the envelope's kind is not what its body asks".into(),
                ));
            }
            // ⚠ The guards checked above are the envelope's own list: one that leaves out the file its body names guards nothing.
            if !op.at.iter().any(|(at, _)| at.0 == asked.file) {
                return Err(EditError::Malformed(
                    "the envelope states no guard of the map file its body names".into(),
                ));
            }
            let source = source_of(world, &folder, &asked.file)?;
            let map = match &source {
                Some(source) => {
                    same_entity(session.map(source).map_err(refused)?, &asked)?;
                    source.clone()
                }
                None => {
                    use first_edit::Game;
                    let no_such = || EditError::NoSuchAddress(Address(asked.file.clone()));
                    let bytes = world.read(&asked.file).ok_or_else(no_such)?;
                    same_entity(&CMapData::from_bytes(&bytes).map_err(refused)?, &asked)?;
                    asked.file.clone()
                }
            };
            let edit = Edit {
                map,
                entity: Which::Index(asked.place as usize),
                change: asked.change,
            };
            let (record, _) =
                first_edit::apply_in(&project.place(), world, &edit, session).map_err(refused)?;
            for made in &record.imported {
                // ⚠ Before the edit: the state the import left is the digest of the XML it wrote, which the disk still holds.
                let xml = folder
                    .join(made.source.replace('/', std::path::MAIN_SEPARATOR_STR))
                    .join(or_source::metadata::XML);
                if let Ok(xml) = std::fs::read(xml) {
                    kept.as_imported
                        .insert(made.source.clone(), operation::digest_of(&xml));
                }
            }
            let (operations, undo) = (record.operations.clone(), record.inverses.clone());
            (operations, undo, Some(record), Vec::new())
        }
        OPERATIONS => {
            let listed: Listed = serde_json::from_slice(&op.body).map_err(malformed)?;
            let done = match session.apply_all(&listed.operations) {
                Ok(done) => done,
                Err(refused) => return Err(of_operation(world, session, refused)),
            };
            let notes = done.iter().flat_map(|did| did.notes.clone()).collect();
            let undo = done.into_iter().rev().map(|did| did.inverse).collect();
            (listed.operations, undo, None, notes)
        }
        other => return Err(EditError::NoSuchOperation(other)),
    };
    let mut sources: Vec<&str> = operations.iter().map(Operation::source).collect();
    sources.sort_unstable();
    sources.dedup();
    let (mut bodies, mut at) = (Vec::new(), Vec::new());
    for source in sources {
        let (row, file, body) = held_body(world, session, source)?;
        let address = Address(file);
        at.push((address.clone(), guard_in(world, kept, session, &address)));
        bodies.push((row, body));
    }
    let listed = Listed {
        operations: undo.clone(),
    };
    let inverse = Envelope {
        kind: OPERATIONS,
        at,
        body: serde_json::to_vec(&listed).map_err(malformed)?.into(),
    };
    Ok(Stepped {
        applied: Applied {
            inverse,
            maps: bodies.iter().map(|(row, _)| *row).collect(),
        },
        operations,
        undo,
        record,
        notes,
        bodies,
    })
}

/// A session of GTA V's edit store: the maps content of one project, held open.
struct Edits<'w> {
    install: Arc<dyn WorldInstall + 'w>,
    index: Arc<Index>,
    project: Project,
    kept: Kept,
    /// `None` once the store is let go.
    // ⚠ Behind a cell: a guard is asked of a store that is not to change, and the session reads a source when it is first named.
    session: RefCell<Option<Session>>,
    bodies: BTreeMap<MapId, Arc<dyn MapBody>>,
}

impl Drop for Edits<'_> {
    // ⚠ A session of `crate::operation` that is dropped writes what it holds: a store let go without a flush writes nothing.
    fn drop(&mut self) {
        if let Some(session) = self.session.get_mut().take() {
            session.discard();
        }
    }
}

impl EditTitle for Gta5Edits {
    fn operations(&self) -> Vec<OperationKind> {
        vec![
            OperationKind {
                id: PLACE,
                label: EDIT_LABELS[0],
            },
            OperationKind {
                id: DELETE,
                label: EDIT_LABELS[1],
            },
            OperationKind {
                id: OPERATIONS,
                label: EDIT_LABELS[2],
            },
        ]
    }

    fn open<'w>(&self, place: &EditPlace<'_, 'w>) -> Result<Box<dyn EditSession + 'w>, EditError> {
        World::of(&**place.install, place.index)?;
        let folder = place.folder.ok_or_else(|| {
            refused("GTA V's edit store is a project: it is opened over the folder of one")
        })?;
        let project = Project::in_folder(folder)?;
        let session = Session::open(&project.folder()?).map_err(refused)?;
        Ok(Box::new(Edits {
            install: Arc::clone(place.install),
            index: Arc::clone(place.index),
            project,
            kept: Kept::default(),
            session: RefCell::new(Some(session)),
            bodies: BTreeMap::new(),
        }))
    }
}

fn let_go() -> EditError {
    refused("the store was let go")
}

impl EditSession for Edits<'_> {
    fn guard(&self, at: &Address) -> Guard {
        let world = World::of(&*self.install, &self.index);
        let mut session = self.session.borrow_mut();
        match (world, session.as_mut()) {
            (Ok(world), Some(session)) => guard_in(&world, &self.kept, session, at),
            _ => Guard::Written(Box::default()),
        }
    }

    fn apply(&mut self, op: &Envelope) -> Result<Applied, EditError> {
        let world = World::of(&*self.install, &self.index)?;
        let session = self.session.get_mut().as_mut().ok_or_else(let_go)?;
        let stepped = apply_in(&world, &self.project, &mut self.kept, session, op)?;
        self.bodies.extend(stepped.bodies);
        Ok(stepped.applied)
    }

    fn body(&self, map: MapId) -> Option<Arc<dyn MapBody>> {
        self.bodies.get(&map).cloned()
    }

    fn flush(&mut self) -> Result<Vec<Written>, EditError> {
        let world = World::of(&*self.install, &self.index)?;
        let session = self.session.get_mut().as_mut().ok_or_else(let_go)?;
        let flushed = session.flush().map_err(refused)?;
        let mut written = Vec::with_capacity(flushed.len());
        for wrote in flushed {
            let (_, file, _) = held_body(&world, session, &wrote.source)?;
            let bytes = std::fs::metadata(&wrote.file).map_or(0, |file| file.len());
            written.push(Written {
                at: Address(file),
                bytes,
            });
        }
        Ok(written)
    }

    fn base(&self, at: &Address) -> Option<Base> {
        use first_edit::Game;
        let world = World::of(&*self.install, &self.index).ok()?;
        world.read(&at.0).map(|bytes| Base(bytes.into()))
    }
}
