//! Adding and copying on the World screen: an object of a model the game declares is put into the map of the open project that
//! added objects go to, through GTA V's edit store (`or_maps::store`), as one step of the Map workspace's Undo.
//!
//! An added object stands where the centre of the view meets what the world draws, else on the ground under a point
//! [`AHEAD`] metres ahead of the camera, else at that point, upright and at its own size. The session answers where that is a
//! turn or more after it is asked, so the add is held until it does ([`AppState::world_add_settles`]).
//!
//! ⚠ **The map added objects go to is made at the first add, on disk, as an import is**, and is a step of the project's History;
//! the objects put into it are held unwritten until the project is saved.
//!
//! ⚠ **A copy is a copy of the record only where its map is a source of the project**: a copy of an object of a game map the
//! project has not imported is a new object of the same model at the same turn and scale, which states no distance, flag or tint
//! of the one it was copied from.

use std::sync::Arc;

use glam::{Quat, Vec3};
use or_maps::operation::PoseData;
use or_maps::store::{self, World};
use or_source::game_import::Created;
use or_world::contract::{Address, EditError};
use or_world::streaming::Level;
use or_world::transform::Pose;
use or_world_gta5::find::SearchNames;
use or_world_gta5::map_types::ArchetypeKind;
use or_world_gta5::Addressed;

use super::maps::Step;
use super::world_edit::{laid, pose_of_picked, NoWorldEdit};
use crate::state::world_session::ray_through;
use crate::state::AppState;

/// How far ahead of the camera an added object stands where the centre of the view meets nothing, in metres.
pub const AHEAD: f32 = 10.0;
/// How far along X a copy stands from what it copies, in metres.
pub const COPY_ASIDE: f32 = 1.0;
/// How many models the Add field lists under what is typed.
pub const SUGGESTED: usize = 8;

/// A model as the Add field lists it: its hash, and its name where a file of the game gives it one.
pub type Suggested = (u32, Option<String>);

/// The Add field of the World screen and the add it waits to place.
#[derive(Default)]
pub struct WorldAdd {
    /// What is typed in the field.
    pub text: String,
    /// The place among the models listed that the keyboard chose.
    pub chosen: usize,
    /// The model asked for, until the session answers where the centre of the view meets the world.
    pending: Option<Suggested>,
    /// The names a search reads, with the count of the world they were read of.
    search: Option<(u64, Arc<SearchNames>)>,
}

impl WorldAdd {
    /// Whether an add waits for its place.
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }
}

/// What a model is called in a sentence: its name, or its hash where no file names it.
fn called((hash, name): &Suggested) -> String {
    name.clone().unwrap_or_else(|| format!("0x{hash:08X}"))
}

/// The name an operation states the archetype of `model` by.
fn stated((hash, name): &Suggested) -> String {
    name.clone().unwrap_or_else(|| format!("hash_{hash:08X}"))
}

impl AppState {
    /// The models the text of the Add field lists, best first; none while no GTA V world is open or the text names none.
    pub fn world_add_suggestions(&mut self) -> Vec<Suggested> {
        let text = self.workbench.maps.world_add.text.clone();
        if text.trim().is_empty() {
            return Vec::new();
        }
        let opened = self.world.opened;
        let Some((_, index)) = self
            .world
            .session()
            .and_then(|session| session.contract_session()?.opened())
        else {
            return Vec::new();
        };
        let Ok(linked) = or_world_gta5::linked(&index) else {
            return Vec::new();
        };
        let add = &mut self.workbench.maps.world_add;
        let kept = add.search.as_ref().filter(|(of, _)| *of == opened);
        let search = match kept {
            Some((_, search)) => Arc::clone(search),
            None => {
                let Ok(search) = or_world_gta5::model_search(&index) else {
                    return Vec::new();
                };
                let search = Arc::new(search);
                add.search = Some((opened, Arc::clone(&search)));
                search
            }
        };
        or_world_gta5::find::models_typed(&text, &linked.world, &search, SUGGESTED)
    }

    /// Ask for `model` to be added where the centre of a view `aspect` wide for its height meets the world: it is placed once the session answers.
    pub fn add_world_object(&mut self, model: Suggested, aspect: f32) {
        if let Some(refused) = self.world_add_refused() {
            return self.show_warning_toast(refused);
        }
        let Some(session) = self.world.session() else {
            return;
        };
        let Some(ray) = ray_through(&session.camera(), aspect, 0.5, 0.5) else {
            return;
        };
        let Some(driven) = session.contract_session_mut() else {
            return;
        };
        driven.probe(ray, AHEAD);
        self.workbench.maps.world_add.pending = Some(model);
    }

    /// Place the object an add waits with, once the session answered where the centre of the view meets the world.
    pub fn world_add_settles(&mut self) {
        if !self.workbench.maps.world_add.pending() {
            return;
        }
        let Some(session) = self.world.session() else {
            // The world that was asked is gone, and no other answers for it.
            self.workbench.maps.world_add.pending = None;
            return;
        };
        let Some(probed) = session
            .contract_session_mut()
            .and_then(|driven| driven.probed())
        else {
            return;
        };
        let Some(model) = self.workbench.maps.world_add.pending.take() else {
            return;
        };
        let pose = Pose {
            position: probed.at,
            rotation: Quat::IDENTITY,
            scale_xy: 1.0,
            scale_z: 1.0,
        };
        let label = tr!("Added {name}", name = called(&model));
        self.add_to_the_project(model, pose, None, label.to_string());
    }

    /// Put a copy of what the World screen has selected beside it, into the map added objects go to, as one step of Undo, and select the copy.
    pub fn duplicate_world_selection(&mut self) {
        let Some(picked) = (self.world.session()).and_then(|s| s.picking().picked().cloned())
        else {
            return;
        };
        let Some(at) = or_world_gta5::entity_of_address(&picked.name.address) else {
            return;
        };
        let stood = pose_of_picked(&picked);
        let pose = Pose {
            position: stood.position + Vec3::X * COPY_ASIDE,
            ..stood
        };
        // A GTA V archetype is named by a 32-bit hash: the low word is all of it.
        let model = (
            picked.name.archetype as u32,
            picked.name.archetype_name.clone(),
        );
        let highest = matches!(picked.level, Level::Hd | Level::OrphanHd);
        let donor = (highest && at.inside.is_none()).then_some(at);
        let label = tr!("Copied {name}", name = called(&model));
        self.add_to_the_project(model, pose, donor, label.to_string());
    }

    /// Why nothing can be added to the world now, as a sentence; `None` where an add can be tried.
    pub fn world_add_refused(&self) -> Option<String> {
        match self.world_edit_refused() {
            Some(NoWorldEdit::NoProject) => Some(
                tr!("A project is needed to change the world: open or make one first").to_string(),
            ),
            Some(NoWorldEdit::Said(why)) => Some(why),
            None => None,
        }
    }

    fn add_to_the_project(
        &mut self,
        model: Suggested,
        pose: Pose,
        copied: Option<Addressed>,
        label: String,
    ) {
        if let Some(refused) = self.world_add_refused() {
            return self.show_warning_toast(refused);
        }
        let Some((install, index)) = self
            .world
            .session()
            .and_then(|session| session.contract_session()?.opened())
        else {
            return;
        };
        let Some(project) = self.project_path.clone() else {
            return;
        };
        let declared = (or_world_gta5::linked(&index).ok()).and_then(|linked| {
            linked
                .world
                .archetype(model.0)
                .map(|archetype| archetype.kind)
        });
        match declared {
            None => {
                return self.show_error_toast(tr!(
                    "No type file of the game declares {name}, so the world has nothing to draw it with and it is not added",
                    name = called(&model)
                ));
            }
            Some(ArchetypeKind::Mlo) => {
                return self.show_warning_toast(tr!(
                    "{name} is an interior, which the World screen does not add yet",
                    name = called(&model)
                ));
            }
            Some(_) => {}
        }
        let done = (|| {
            let world = World::of(&*install, &index)?;
            let project = store::Project::of(&project, self.project_carried.container.clone())?;
            let folder = project.folder()?;
            let maps = &mut self.workbench.maps;
            let open = maps.sessions.open(&folder).map_err(EditError::Refused)?;
            let into = store::added_map(&world, &project, &mut open.session)?;
            let donor = copied.and_then(|at| store::donor_of(&world, &mut open.session, &at));
            let address = Address(into.source.clone());
            let guard = store::guard_in(&world, &maps.world_kept, &mut open.session, &address);
            let envelope = store::add(
                &into.source,
                &stated(&model),
                PoseData::from(pose),
                donor,
                guard,
            );
            let stepped = store::apply_in(
                &world,
                &project,
                &mut maps.world_kept,
                &mut open.session,
                &envelope,
            );
            open.named([into.source.as_str()].into_iter());
            Ok::<_, EditError>((stepped, into, folder))
        })();
        let (stepped, into, folder) = match done {
            Ok(done) => done,
            Err(refused) => return self.show_error_toast(refused.to_string()),
        };
        self.workbench.show_what_the_map_sessions_hold();
        // The map was made whether or not the object went into it.
        if let Some(made) = &into.made {
            let name = made.file_name().map(|name| name.to_string_lossy());
            let said = tr!(
                "{map} is a new map of this project, where added objects go",
                map = name.unwrap_or_default()
            );
            let digest = or_source::game_import::tree_digest(made).unwrap_or_default();
            let created = [Created {
                path: made.clone(),
                digest,
            }];
            self.record_import_step(said.clone(), &created);
            self.workbench.want_scan();
            self.show_toast(said);
        }
        let stepped = match stepped {
            Ok(stepped) => stepped,
            Err(refused) => return self.show_error_toast(refused.to_string()),
        };
        for note in &stepped.notes {
            self.show_warning_toast(note.clone());
        }
        self.push_maps_step(Step {
            label: label.clone(),
            folder,
            undo: stepped.undo,
            redo: stepped.operations,
        });
        self.show_toast(label);
        let added = (stepped.bodies.iter())
            .find(|shown| shown.own.is_some())
            .zip(stepped.added)
            .map(|(shown, place)| (shown.map.key(), place));
        let bodies = stepped.bodies.into_iter().map(laid).collect();
        self.show_in_the_world(bodies, true);
        if let (Some(node), Some(driven)) = (
            added,
            self.world
                .session()
                .and_then(|session| session.contract_session_mut()),
        ) {
            driven.pick_node(node);
        }
    }
}
