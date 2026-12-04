//! The edits of the World screen: the object selected there is placed or deleted in the open project, through GTA V's edit store
//! (`or_maps::store`) over the session the Map workspace holds the project's maps open in.
//!
//! ⚠ **One session, one stack.** An edit made here is a step of the Map workspace's Undo, and the maps it changed are shown on the
//! Map screen as that session holds them; what Undo and Redo do there is laid over the world in turn. The source is written when
//! the project is saved.
//!
//! ⚠ **The import is a step of the project's History.** The first edit of a map file of the game makes a source of it in the
//! project at once, which Undo of the edit leaves in place, holding the game's file again, and Undo import takes back.

use std::path::Path;

use glam::{Quat, Vec3};
use or_maps::first_edit::COLLISION_STAYS;
use or_maps::operation::Operation;
use or_maps::store::{self, World};
use or_source::game_import::Created;
use or_world::contract::{Address, EditError};
use or_world::model::MapId;
use or_world::pick::Picked;
use or_world::transform::Pose;

use super::maps::Step;
use crate::state::world_session::LaidMap;
use crate::state::AppState;

/// Why the World screen changes nothing of what is selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoWorldEdit {
    /// No project is open for the change to go into.
    NoProject,
    /// Anything else, as a sentence.
    Said(String),
}

/// What the World screen does to its selection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum WorldChange {
    /// Stood elsewhere, with the turn and the scales its file states.
    // ⚠ Not a pose read back from where it is drawn: a turn that went through a matrix is another turn in its last bits, and the
    // source would state a turn nobody made.
    Move(Vec3),
    /// Stood and turned, with the scales its file states: a scale read back from a drawn matrix is no longer the file's either.
    Turn(Vec3, Quat),
    /// Scaled across and up, standing and turned as its file states.
    Scale(f32, f32),
    /// Each part typed anew, the others as its file states them: what several fields typed before one Enter ask for.
    Typed(TypedPose),
    Delete,
}

/// The parts of a pose a person typed anew, where several were typed before one Enter.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TypedPose {
    pub position: Option<Vec3>,
    pub rotation: Option<Quat>,
    /// Across and up.
    pub scale: Option<(f32, f32)>,
}

impl TypedPose {
    /// The changes that state each typed part of `picked` and no other, in the order they are applied.
    // ⚠ Never one pose stated whole: a turn or a scale nobody typed would then be written as it reads back from what is drawn,
    // which is another number in its last bits than the one the map file states.
    // ⚠ The scale first: it is the part a value is refused for, and a part applied before a refusal stays applied.
    fn parts(&self, picked: &Picked) -> Vec<WorldChange> {
        let scaled = self
            .scale
            .map(|(across, up)| WorldChange::Scale(across, up));
        let stood = match (self.position, self.rotation) {
            (position, Some(turned)) => Some(WorldChange::Turn(
                position.unwrap_or(picked.position),
                turned,
            )),
            (Some(position), None) => Some(WorldChange::Move(position)),
            (None, None) => None,
        };
        scaled.into_iter().chain(stood).collect()
    }
}

/// The envelope that makes the one change `part` of the entity `at` names; none for a change of several parts, which is made part by part.
fn envelope_of(
    part: WorldChange,
    at: &or_world_gta5::Addressed,
    archetype: u64,
    guard: or_world::contract::Guard,
) -> Option<or_world::contract::Envelope> {
    Some(match part {
        WorldChange::Move(to) => store::move_to(at, archetype, to.to_array(), guard),
        WorldChange::Turn(to, turned) => {
            store::turn_to(at, archetype, to.to_array(), turned.to_array(), guard)
        }
        WorldChange::Scale(scale_xy, scale_z) => {
            store::scale_to(at, archetype, scale_xy, scale_z, guard)
        }
        WorldChange::Delete => store::delete(at, archetype, guard),
        WorldChange::Typed(_) => return None,
    })
}

/// `first` and then `then` as one apply: the operations of both in order, what takes them back the last first, and each map as it stands after both.
fn joined(first: store::Stepped, then: store::Stepped) -> store::Stepped {
    let mut bodies = then.bodies;
    for shown in first.bodies {
        if !bodies.iter().any(|later| later.map == shown.map) {
            bodies.push(shown);
        }
    }
    store::Stepped {
        applied: then.applied,
        operations: (first.operations.into_iter())
            .chain(then.operations)
            .collect(),
        undo: then.undo.into_iter().chain(first.undo).collect(),
        // The first part is the one that imports a map of the game, and says so.
        record: first.record.or(then.record),
        notes: first.notes.into_iter().chain(then.notes).collect(),
        bodies,
        added: None,
    }
}

/// The pose `picked` stands at, as an edit states one.
pub fn pose_of_picked(picked: &Picked) -> Pose {
    Pose {
        position: picked.position,
        rotation: picked.rotation,
        scale_xy: picked.scale.x,
        scale_z: picked.scale.z,
    }
}

/// What `picked` is called in a sentence: the name of its archetype, or its hash where the world knows no name.
fn called(picked: &Picked) -> String {
    let name = &picked.name;
    (name.archetype_name.clone()).unwrap_or_else(|| format!("0x{:08X}", name.archetype))
}

/// `shown` as a session draws it.
pub(super) fn laid(shown: store::Shown) -> (MapId, Option<LaidMap>) {
    let (body, own) = (shown.body, shown.own);
    (shown.map, Some(LaidMap { body, own }))
}

/// The file name a logical path ends in.
fn leaf(logical: &str) -> &str {
    logical.rsplit(['/', '\\']).next().unwrap_or(logical)
}

impl AppState {
    /// Why an edit of the World screen's selection would be refused before it is tried; `None` where one can be tried.
    pub fn world_edit_refused(&self) -> Option<NoWorldEdit> {
        // A GTA VI map's document takes the edit: no project is asked for, and only what has no record of its own is refused.
        if self.world_is_of_documents() {
            let refused = (self.world.peek())
                .and_then(|held| held.document_edits()?.picked_takes_edits().err());
            return refused.map(|why| NoWorldEdit::Said(crate::i18n::tr(why.key()).to_string()));
        }
        if self.project_path.is_none() {
            return Some(NoWorldEdit::NoProject);
        }
        if let Some(why) = self.read_only_reason() {
            return Some(NoWorldEdit::Said(why));
        }
        if !self.has_own_maps() {
            return Some(NoWorldEdit::Said(
                tr!("The project holds no maps: Project ▸ Add a map pack… adds some").to_string(),
            ));
        }
        None
    }

    /// Stand what the World screen has selected at `position`, turned and scaled as it is, as one step of Undo.
    pub fn move_world_selection(&mut self, position: Vec3) {
        self.edit_world_selection(WorldChange::Move(position));
    }

    /// Stand what the World screen has selected at `position` turned by `rotation`, scaled as it is, as one step of Undo.
    pub fn turn_world_selection(&mut self, position: Vec3, rotation: Quat) {
        self.edit_world_selection(WorldChange::Turn(position, rotation));
    }

    /// Scale what the World screen has selected by `scale_xy` across and `scale_z` up, where it stands, as one step of Undo.
    pub fn scale_world_selection(&mut self, scale_xy: f32, scale_z: f32) {
        self.edit_world_selection(WorldChange::Scale(scale_xy, scale_z));
    }

    /// Stand, turn and scale what the World screen has selected as `typed` states each, as one step of Undo.
    pub fn place_world_selection(&mut self, typed: TypedPose) {
        self.edit_world_selection(WorldChange::Typed(typed));
    }

    /// Take what the World screen has selected out of its map with the far models that stood for it alone, as one step of Undo.
    pub fn delete_world_selection(&mut self) {
        self.edit_world_selection(WorldChange::Delete);
    }

    fn edit_world_selection(&mut self, change: WorldChange) {
        if self.world_is_of_documents() {
            return self.edit_gta6_world_selection(change);
        }
        match self.world_edit_refused() {
            Some(NoWorldEdit::NoProject) => {
                return self.show_warning_toast(tr!(
                    "A project is needed to change the world: open or make one first"
                ));
            }
            Some(NoWorldEdit::Said(why)) => return self.show_warning_toast(why),
            None => {}
        }
        let Some(session) = self.world.session() else {
            return;
        };
        let (Some(picked), Some((install, index))) = (
            session.picking().picked().cloned(),
            session
                .contract_session()
                .and_then(|driven| driven.opened()),
        ) else {
            return;
        };
        let Some(project) = self.project_path.clone() else {
            return;
        };
        let Some(at) = or_world_gta5::entity_of_address(&picked.name.address) else {
            return self.show_error_toast(tr!(
                "The world names what is selected in a way no edit reads: {address}",
                address = picked.name.address
            ));
        };
        if at.inside.is_some() {
            return self.show_warning_toast(tr!(
                "An object inside an interior is placed by the interior's type file, which the World screen does not change yet"
            ));
        }
        let parts = match change {
            WorldChange::Typed(typed) => typed.parts(&picked),
            one => vec![one],
        };
        let done = (|| {
            let world = World::of(&*install, &index)?;
            let project = store::Project::of(&project, self.project_carried.container.clone())?;
            let folder = project.folder()?;
            let maps = &mut self.workbench.maps;
            let open = maps.sessions.open(&folder).map_err(EditError::Refused)?;
            let address = Address(at.file.clone());
            let archetype = picked.name.archetype;
            // What the parts applied came to, and why a later part was refused where one was.
            let (mut whole, mut late) = (None::<store::Stepped>, None);
            for part in &parts {
                // ⚠ A guard a part: the part before it changed what the store holds of the map.
                let guard = store::guard_in(&world, &maps.world_kept, &mut open.session, &address);
                let Some(envelope) = envelope_of(*part, &at, archetype, guard) else {
                    continue;
                };
                let kept = &mut maps.world_kept;
                match store::apply_in(&world, &project, kept, &mut open.session, &envelope) {
                    Ok(stepped) => {
                        open.named(stepped.operations.iter().map(Operation::source));
                        whole = Some(match whole.take() {
                            Some(first) => joined(first, stepped),
                            None => stepped,
                        });
                    }
                    Err(refused) if whole.is_some() => {
                        late = Some(refused);
                        break;
                    }
                    Err(refused) => return Err(refused),
                }
            }
            Ok::<_, EditError>((whole, folder, late))
        })();
        let (stepped, folder, late) = match done {
            // A change of no part changes nothing, and says nothing.
            Ok((None, ..)) => return,
            Ok((Some(stepped), folder, late)) => (stepped, folder, late),
            Err(EditError::Stale(Address(file))) => {
                return self.show_error_toast(tr!(
                    "{file} changed since this object was selected, so nothing was changed: click the object again",
                    file = leaf(&file)
                ));
            }
            Err(refused) => return self.show_error_toast(refused.to_string()),
        };
        self.workbench.show_what_the_map_sessions_hold();

        let name = called(&picked);
        let label = match change {
            WorldChange::Move(_) | WorldChange::Turn(..) => tr!("Moved {name}", name = name),
            WorldChange::Scale(..) => tr!("Scaled {name}", name = name),
            // A part refused after the scale was applied leaves the scale alone done.
            WorldChange::Typed(typed) if typed.scale.is_none() || late.is_some() => {
                match typed.scale {
                    Some(_) => tr!("Scaled {name}", name = name),
                    None => tr!("Moved {name}", name = name),
                }
            }
            WorldChange::Typed(_) => tr!("Moved and scaled {name}", name = name),
            WorldChange::Delete => {
                let told = stepped
                    .record
                    .as_ref()
                    .and_then(|record| record.told.line.count);
                let gone = told.unwrap_or(1);
                tr_n!(
                    "Deleted {name}",
                    "Deleted {name} with its far models: {count} objects",
                    gone,
                    name = name
                )
            }
        };
        let record = stepped.record.as_ref();
        let imported = record.map_or(&[][..], |record| &record.imported);
        if let Some(first) = imported.first() {
            let said = match imported {
                [_] => tr!("{map} is now a map of this project", map = leaf(&first.map)),
                _ => tr_n!(
                    "{count} map of the game is now a map of this project",
                    "{count} maps of the game are now maps of this project",
                    imported.len()
                ),
            };
            let created: Vec<Created> = (imported.iter())
                .map(|made| Created {
                    path: folder.join(made.source.replace('/', std::path::MAIN_SEPARATOR_STR)),
                    digest: made.digest.clone(),
                })
                .collect();
            self.record_import_step(said.clone(), &created);
            self.workbench.want_scan();
            self.show_toast(said);
        }
        // ⚠ Not the note every edit of an entity carries: it is of the collision, which no edit of this screen changes.
        let notes = record.map_or(&[][..], |record| &record.notes);
        for note in notes.iter().filter(|note| *note != COLLISION_STAYS) {
            self.show_warning_toast(note.clone());
        }
        self.push_maps_step(Step {
            label: label.clone(),
            folder,
            undo: stepped.undo,
            redo: stepped.operations,
        });
        self.show_toast(label);
        if let Some(refused) = late {
            self.show_error_toast(refused.to_string());
        }
        let bodies = stepped.bodies.into_iter().map(laid).collect();
        self.show_in_the_world(bodies, change != WorldChange::Delete);
    }

    /// Draw `bodies` in the World screen's session in place of the install's, and say its selection again, or let it go where it is gone.
    pub(super) fn show_in_the_world(&mut self, bodies: Vec<(MapId, Option<LaidMap>)>, keep: bool) {
        for (map, body) in &bodies {
            self.world.laid.retain(|laid| laid != map);
            if body.is_some() {
                self.world.laid.push(*map);
            }
        }
        let Some(session) = self.world.session() else {
            return;
        };
        if let Some(driven) = session.contract_session_mut() {
            driven.lay(bodies);
            if keep {
                driven.pick_again();
            }
        }
        if !keep {
            session.clear_pick();
        }
    }

    /// Lay the maps of the open project over the world the World screen shows, once a world and a project: what the project changed of the game is drawn, and what another project laid is drawn as the install has it again.
    pub fn world_follows_the_project(&mut self) {
        let Some((install, index)) = self
            .world
            .session()
            .and_then(|session| session.contract_session()?.opened())
        else {
            return;
        };
        let key = (self.world.opened, self.project_path.clone());
        if self.world.laid_for.as_ref() == Some(&key) {
            return;
        }
        self.world.laid_for = Some(key);
        let mut bodies: Vec<(MapId, Option<LaidMap>)> = (std::mem::take(&mut self.world.laid)
            .into_iter())
        .map(|map| (map, None))
        .collect();
        let held = (|| {
            let world = World::of(&*install, &index).ok()?;
            let project = self.project_path.as_ref()?;
            let stated = self.project_carried.container.clone();
            let folder = store::Project::of(project, stated).ok()?.folder().ok()?;
            let maps = &mut self.workbench.maps;
            let open = maps.sessions.open(&folder).ok()?;
            Some(store::held_bodies(
                &world,
                &mut maps.world_kept,
                &mut open.session,
            ))
        })();
        let held = held.unwrap_or_default();
        bodies.extend(held.into_iter().map(laid));
        if !bodies.is_empty() {
            self.show_in_the_world(bodies, true);
        }
    }

    /// Lay what the session of the pack in `folder` holds of each source `operations` name over the world the World screen shows, where one is open: an edit, an Undo or a Redo of the Map workspace changed them. Why a map among them no longer saves as a map file, where one does not: nothing of that map is laid.
    pub(super) fn lay_the_map_session_over_the_world(
        &mut self,
        folder: &Path,
        operations: &[Operation],
    ) -> Option<String> {
        let (install, index) = self
            .world
            .session()
            .and_then(|session| session.contract_session()?.opened())?;
        let world = World::of(&*install, &index).ok()?;
        let maps = &mut self.workbench.maps;
        let open = maps.sessions.open(folder).ok()?;
        let mut unsaved = None;
        let mut sources: Vec<&str> = operations.iter().map(Operation::source).collect();
        sources.sort_unstable();
        sources.dedup();
        let mut bodies = Vec::new();
        for source in sources {
            match store::body_in(&world, &mut maps.world_kept, &mut open.session, source) {
                Ok(shown) => bodies.push(laid(shown)),
                // A source of the project that is no map of the install has no place in its world.
                Err(why) => {
                    tracing::debug!(source, %why, "a map source is not laid over the world");
                    unsaved = unsaved.or_else(|| store::unsaved(&mut open.session, source));
                }
            }
        }
        if !bodies.is_empty() {
            self.show_in_the_world(bodies, true);
        }
        unsaved
    }
}
