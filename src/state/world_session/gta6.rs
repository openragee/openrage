//! GTA VI's world session: a shell over the viewer of `gta6_worldview`, which streams and selects
//! with GTA VI's own streamer and is held per `AppState` in `gta6::world::WorldSession`.
//!
//! ⚠ The World screen and the bridge draw GTA VI through that viewer themselves: this shell
//! answers the seam's questions from it and hands the bridge no feed.
//!
//! ⚠ A click is answered on a thread of its own, started by the click, against the selection
//! the viewer held then: a later poll takes the answer, and tells the viewer what the bridge tints.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use or_renderer::FlyCamera;
use or_world::caps::{Capability, WorldCaps};
use or_world::pick::Ray;
use or_world::sentence;
use or_world::slots::OptionKind;

use super::{
    DocumentWorldEdit, LaidTree, Picking, Reason, Standing, Unread, Waiting, WorldFeed, WorldKey,
    WorldSession,
};
use crate::state::gta6_world::worldview::stream::pick::{restated, Found, Kind, PickError, Tinted};
use crate::state::gta6_world::worldview::stream::{Laid, LaidBody, Rows, World};
use crate::state::gta6_world::worldview::{viewer, Viewer};
use crate::state::rpf9_scan::{body_path, View};

/// What a click came to: what it met, nothing, or why what it met has no name.
type Answer = Result<Option<Found>, PickError>;

/// The session of a GTA VI build's folder.
pub struct Gta6Session {
    key: WorldKey,
    /// The viewer it is a shell over: the owning `AppState`'s world session.
    world: crate::state::gta6::world::WorldSession,
    picking: Picking,
    /// What the bridge tints, as the viewer is told at each poll.
    tinted: Option<Tinted>,
    /// What of its map is picked: what an edit of the map's document can change.
    kind: Option<Kind>,
    /// What the bridge draws what is picked through, a drag not yet applied, with the rows the instances it moves are placed by.
    shift: Option<(Rows, glam::Mat4)>,
    /// A drag was applied and the selection drawn still places what was dragged by the rows it had before.
    settling: bool,
    /// The archive that holds the map of what is picked, the offset of the map's body and the place of what is picked in it.
    body: Option<(PathBuf, u64, u32)>,
    /// How many times a click was asked or let go: an answer of another count is of a click no longer wanted.
    asked: u64,
    /// A click was asked and is not answered yet.
    open: bool,
    answer: Arc<Mutex<Option<(u64, Answer)>>>,
    /// The documents whose maps are drawn as their trees place them: the path, the map's name and the revision drawn.
    laid: Vec<(PathBuf, u32, u64)>,
    /// Each of those maps as its archive holds it, read once.
    bases: HashMap<u32, LaidBody>,
    /// The laid maps of the world the documents were last laid over: a world started in its place, after its thread died or its index was built again, holds none of them.
    laid_on: Option<Laid>,
    install: crate::state::gta6::install::InstallSession,
}

impl Gta6Session {
    pub(crate) fn new(
        key: WorldKey,
        install: crate::state::gta6::install::InstallSession,
        world: crate::state::gta6::world::WorldSession,
    ) -> Self {
        Self {
            install,
            ..Self::over(key, world)
        }
    }

    /// The session of `key` as a shell over the viewer of `world`.
    pub(crate) fn over(key: WorldKey, world: crate::state::gta6::world::WorldSession) -> Self {
        Self {
            key,
            world,
            picking: Picking::Nothing,
            tinted: None,
            kind: None,
            shift: None,
            settling: false,
            body: None,
            asked: 0,
            open: false,
            answer: Arc::default(),
            laid: Vec::new(),
            bases: HashMap::new(),
            laid_on: None,
            install: Default::default(),
        }
    }

    /// Take the answer of the last click, where its thread gave one.
    fn take_answer(&mut self) {
        let answer = (self.answer.lock().unwrap_or_else(|p| p.into_inner())).take();
        let Some((_, answer)) = answer.filter(|(asked, _)| *asked == self.asked && self.open)
        else {
            return;
        };
        self.open = false;
        (self.shift, self.settling) = (None, false);
        self.kind = answer
            .as_ref()
            .ok()
            .and_then(|found| Some(found.as_ref()?.kind));
        (self.picking, self.tinted, self.body) = match answer {
            Ok(Some(found)) => (
                Picking::Picked(Arc::new(found.picked)),
                Some(found.tinted),
                Some(found.body),
            ),
            Ok(None) => {
                let why = sentence!("Nothing the world draws stands under the click");
                (Picking::Missed(Reason::Said(why)), None, None)
            }
            Err(why) => (Picking::Missed(Reason::Told(why.to_string())), None, None),
        };
    }

    /// Whether the selection `viewer` holds still places what is picked by the rows a drag moved it from.
    fn drawn_as_before(&self, viewer: &Viewer) -> bool {
        let (Some((from, _)), Some(tinted)) = (self.shift, self.tinted) else {
            return false;
        };
        // Put back where the drag found it, as by an Undo: the shift would move it again.
        if tinted.rows == from {
            return false;
        }
        viewer.world().is_some_and(|world| {
            let selected = world.latest();
            let mut placed = selected.instances.iter();
            placed.any(|i| i.node == tinted.node && i.rows == from)
        })
    }
}

/// Leave `met` as the answer of the click counted `asked`, unless a later click's is held.
// ⚠ A slower thread of an earlier click ends after a later one's: over its answer, the later click would wait for ever.
fn answered(answer: &Mutex<Option<(u64, Answer)>>, asked: u64, met: Answer) {
    let mut held = answer.lock().unwrap_or_else(|p| p.into_inner());
    if held.as_ref().is_none_or(|(later, _)| *later < asked) {
        *held = Some((asked, met));
    }
}

/// The archive and the offset of the body a path [`body_path`] made names, by the path alone.
// ⚠ Not `scanned_body`, which reads the archive's head: the index says whether a map's body lies there.
fn body_of(path: &Path) -> Option<(&Path, u64)> {
    let stem = path.file_stem()?.to_str()?;
    let offset = u64::from_str_radix(stem.strip_prefix("0x")?, 16).ok()?;
    Some((path.parent()?, offset))
}

/// What a GTA VI world states it has: a height of the ground, from the install's height map, a name for what a click meets, and edits of what is picked, which its map's document holds.
// ⚠ Stated here, in the app's shell: GTA VI's world has no title behind the contract to state it.
pub const CAPS: WorldCaps = WorldCaps::none()
    .with(Capability::Ground)
    .with(Capability::Pick)
    .with(Capability::Edits);

impl WorldSession for Gta6Session {
    fn key(&self) -> &WorldKey {
        &self.key
    }

    fn poll(&mut self) {
        self.take_answer();
        let mut viewer = viewer(&self.world);
        viewer.open(self.key.game, &self.key.install);
        viewer.poll();
        // ⚠ After the open: a viewer opened on another install is made anew, with nothing picked.
        viewer.picked = self.tinted;
        // The drag applied is drawn by the selection itself now: its shift has nothing left to move.
        if self.settling && !self.drawn_as_before(&viewer) {
            self.settling = false;
        }
        viewer.picked_shift = self.shift;
        // ⚠ Another world draws each map as its archive has it: every document is laid afresh, over the bodies its archives hold now.
        let on = viewer.world().map(World::laid);
        let same = match (&on, &self.laid_on) {
            (Some(on), Some(was)) => on.is(was),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.laid_on = on;
            self.bases.clear();
            self.laid.iter_mut().for_each(|laid| laid.2 = u64::MAX);
        }
    }

    fn standing(&self) -> Standing {
        let viewer = viewer(&self.world);
        match (viewer.building(), &viewer.failed) {
            (Some(done), _) => Standing::Opening(done),
            (None, Some(why)) => Standing::Failed(why.clone()),
            (None, None) if viewer.index.is_some() => Standing::Open,
            (None, None) => Standing::Opening(0.0),
        }
    }

    fn caps(&self) -> WorldCaps {
        CAPS
    }

    fn option_kinds(&self) -> Vec<OptionKind> {
        Vec::new()
    }

    fn camera(&self) -> FlyCamera {
        viewer(&self.world).camera.clone()
    }

    fn set_camera(&mut self, camera: FlyCamera) {
        viewer(&self.world).camera = camera;
    }

    fn hour(&self) -> f32 {
        viewer(&self.world).hour
    }

    fn set_hour(&mut self, hour: f32) {
        viewer(&self.world).hour = hour;
    }

    fn waiting(&self) -> Waiting {
        let viewer = viewer(&self.world);
        Waiting {
            maps: viewer.streaming().maps_waiting,
            models: viewer.models_waiting,
            textures: viewer.textures_waiting,
        }
    }

    // ⚠ What GTA VI could not read is said by its own panel, from the viewer.
    fn unread(&self) -> Vec<Unread> {
        Vec::new()
    }

    fn feed(&mut self) -> Option<&mut dyn WorldFeed> {
        None
    }

    fn click(&mut self, ray: Ray) {
        self.asked += 1;
        // With no world selected yet there is nothing to click.
        let Some(standing) = viewer(&self.world).pick_standing() else {
            self.open = false;
            return;
        };
        self.open = true;
        let (asked, answer) = (self.asked, Arc::clone(&self.answer));
        let names = crate::state::gta6_names::vocabulary(&self.install);
        std::thread::spawn(move || {
            let named = |word: u64| names.name64(word).map(str::to_string);
            let met = || standing.pick(&ray, &named);
            let met = or_world::pool::or_on_panic("a click of the GTA VI world", met, Ok(None));
            answered(&answer, asked, met);
        });
    }

    // ⚠ Let go at once, for the bridge too: a click not answered yet is dropped with it.
    fn clear_pick(&mut self) {
        self.asked += 1;
        (self.picking, self.tinted, self.body, self.open) = (Picking::Nothing, None, None, false);
        (self.kind, self.shift, self.settling) = (None, None, false);
        let mut viewer = viewer(&self.world);
        (viewer.picked, viewer.picked_shift) = (None, None);
    }

    fn picking(&self) -> Picking {
        self.picking.clone()
    }

    // ⚠ Pending too while a drag that was applied is still drawn through its shift: the manipulator ends the shift once this says no.
    fn pick_pending(&self) -> bool {
        self.open || self.settling
    }

    fn shift_picked(&mut self, shift: Option<glam::Mat4>) {
        // The rows a drag began over stay the ones its shift moves, whatever the selection says of what is picked meanwhile.
        let from = (self.shift.map(|(from, _)| from)).or(self.tinted.map(|tinted| tinted.rows));
        self.shift = shift.zip(from).map(|(shift, from)| (from, shift));
        if self.shift.is_none() {
            self.settling = false;
        }
        viewer(&self.world).picked_shift = self.shift;
    }

    fn document_edits(&self) -> Option<&dyn DocumentWorldEdit> {
        Some(self)
    }

    fn document_edits_mut(&mut self) -> Option<&mut dyn DocumentWorldEdit> {
        Some(self)
    }
}

impl DocumentWorldEdit for Gta6Session {
    // ⚠ By what the click's own thread read of the map: nothing is read here, which is asked every frame.
    fn picked_takes_edits(&self) -> Result<(), or_world::sentence::Sentence> {
        match self.kind {
            Some(Kind::Listed) => Err(crate::state::gta6_world_edit::NO_RECORD),
            Some(Kind::Interior) => Err(crate::state::gta6_world_edit::OF_AN_INTERIOR),
            Some(Kind::Entity) | None => Ok(()),
        }
    }

    fn renumbered_with(&self, path: &Path, parent: Option<u32>) -> Option<Vec<PathBuf>> {
        let viewer = viewer(&self.world);
        let index = viewer.index.as_ref()?;
        let (archive, offset) = body_of(path)?;
        let at = index.archives.iter().position(|a| a == archive)?;
        let own = |row: &&or_world_gta6::index::MapRow| {
            row.archive as usize == at && row.offset == offset
        };
        let name = index.maps.iter().find(own)?.name;
        let named = index.maps.iter().filter(|row| {
            row.name != name && (Some(row.name) == parent || index.parents_of(row).contains(&name))
        });
        let paths = named.filter_map(|row| {
            let archive = index.archives.get(row.archive as usize)?;
            Some(body_path(archive, row.offset, View::Headerless))
        });
        Some(paths.collect())
    }

    fn laid_documents(&self) -> Vec<(PathBuf, u64)> {
        let each = self.laid.iter();
        each.map(|(path, _, revision)| (path.clone(), *revision))
            .collect()
    }

    fn lay_document(&mut self, path: &Path, tree: Option<LaidTree<'_>>) -> Result<(), String> {
        let no_map = || tr!("The world holds no map of this document").to_string();
        let mut viewer = viewer(&self.world);
        // ⚠ With no world yet, as while its index is built, nothing is laid and nothing forgotten: the world that comes is laid afresh.
        let Some(world) = viewer.world() else {
            return Ok(());
        };
        let was = self.laid.iter().position(|(laid, ..)| laid == path);
        let was = was.map(|at| self.laid.swap_remove(at).1);
        let bodies = world.bodies();
        let name = match (body_of(path), was) {
            (_, Some(name)) => name,
            (Some((archive, offset)), None) => {
                bodies.named_at(archive, offset).ok_or_else(no_map)?
            }
            (None, None) => return Err(no_map()),
        };
        let mut drawn = Ok(());
        let stands = match tree {
            Some(LaidTree {
                revision,
                tree,
                sections,
            }) => {
                // ⚠ Counted as drawn whatever comes of it: a tree that cannot be drawn is not tried again each frame.
                self.laid.push((path.to_path_buf(), name, revision));
                let base = match self.bases.entry(name) {
                    std::collections::hash_map::Entry::Occupied(read) => read.into_mut(),
                    std::collections::hash_map::Entry::Vacant(slot) => {
                        slot.insert(bodies.read_install(name).map_err(|e| e.to_string())?)
                    }
                };
                // ⚠ The body the document writes first, read as the streamer reads an archive's: an entity taken out, and an index another map's removal lowered, are in it and in no placement of the tree.
                let written = sections().and_then(|(virtual_section, physical)| {
                    let read = or_io::gta6::map::stream::open(&virtual_section, &physical);
                    let map = read.ok().filter(|map| map.name == name)?;
                    Some(LaidBody {
                        map,
                        sections: Some(Arc::new((virtual_section, physical))),
                    })
                });
                let placed = || {
                    let map = or_world_gta6::edit::over(&base.map, tree)?;
                    Some(LaidBody {
                        map,
                        sections: base.sections.clone(),
                    })
                };
                match written.or_else(placed) {
                    Some(body) => {
                        let map = body.map.clone();
                        world.lay(body);
                        Some(map)
                    }
                    None => {
                        world.unlay(name);
                        drawn = Err(tr!("An entity was added to or taken out of this map, which the World screen does not draw yet: it draws the map as the build has it").to_string());
                        Some(base.map.clone())
                    }
                }
            }
            None => {
                world.unlay(name);
                self.bases.remove(&name).map(|base| base.map)
            }
        };
        // What is picked of that map is said again as it stands now, or let go where the map no longer holds it.
        let picked = (self.picking.picked().cloned()).zip(self.tinted.zip(self.body.clone()));
        if let (Some(map), Some((picked, (tinted, body)))) = (stands, picked) {
            if tinted.node.0 == name {
                let found = Found {
                    picked,
                    body,
                    tinted,
                    kind: self.kind.unwrap_or(Kind::Entity),
                };
                let was = tinted.rows;
                (self.picking, self.tinted, self.body) = match restated(&found, &map) {
                    Some(found) => (
                        Picking::Picked(Arc::new(found.picked)),
                        Some(found.tinted),
                        Some(found.body),
                    ),
                    None => (Picking::Nothing, None, None),
                };
                if self.tinted.is_none() {
                    (self.kind, self.shift) = (None, None);
                }
                // A drag applied: its shift stands until the selection drawn places what was dragged by its new rows.
                let moved = self.tinted.is_some_and(|now| now.rows != was);
                self.settling = moved && self.shift.is_some_and(|(from, _)| from == was);
                (viewer.picked, viewer.picked_shift) = (self.tinted, self.shift);
            }
        }
        drawn
    }

    fn picked_document(&self) -> Option<(PathBuf, usize)> {
        let (archive, offset, place) = self.body.as_ref()?;
        // A map body opens as the scan of its archive opens it: headerless, by its offset.
        Some((
            body_path(archive, *offset, View::Headerless),
            *place as usize,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::prefs::Game;

    #[test]
    fn the_answer_of_an_earlier_click_that_ends_last_does_not_take_the_place_of_a_later_clicks() {
        let key = WorldKey {
            game: Game::GtaVI,
            install: PathBuf::from("a-build"),
            options: Vec::new(),
        };
        let mut session = Gta6Session::over(key, Default::default());
        // Two clicks, the second still open; its thread ends first, then the first's.
        (session.asked, session.open) = (2, true);
        answered(&session.answer, 2, Ok(None));
        answered(&session.answer, 1, Err(PickError::NoMap(7)));
        session.take_answer();
        assert!(!session.pick_pending(), "the later click is answered");
        assert!(
            matches!(session.picking(), Picking::Missed(Reason::Said(_))),
            "by its own answer"
        );
    }
}
