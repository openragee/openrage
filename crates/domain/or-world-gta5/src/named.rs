//! How GTA V names a node a pick met: the logical path of its map file with the entity's place
//! and guid there, in the words a search of an install prints a placement by, and for an entity
//! of an interior, those of the instance that places the interior and then its own place in it.
//!
//! A node of a map of a project's own, which no file of the install holds, is named by the word `project`, the source's path in
//! the project's maps content, and the entity's place and guid there.
//!
//! ⚠ An address is read back by its path and its places alone: the guid is carried for the edit
//! that takes it, which holds it against the file, and no map file is opened here to check it.

use std::any::Any;

use or_world::contract::{MapBody, NodeName, WorldError};
use or_world::model::{interior_key, interior_of_key, AssetKey, Index, MapId};
use or_world::sentence;
use or_world::sentence::Sentence;
use or_world::streaming::NodeId;

use crate::body::Body;
use crate::index::{linked, map_of, Holding, Linked};
use crate::models::held_at;
use crate::world_forest::read::{Placed, What};

/// What stands between the path and the entity's place, between that and its guid, and before a place inside an interior.
const WORDS: [&str; 3] = ["  entity ", "  guid ", "  interior entity "];

/// What an address of a map of a project's own begins with, before the source's path.
// ⚠ Two spaces end it, as they part every word of an address: a logical path of an install begins with a device and never so.
const PROJECT: &str = "project  ";

/// The name of the archetype `placed` names, where its model is a file of its own called by it.
// ⚠ A type file states an archetype's hash and never its name, and an entry of a dictionary has no file to be called by.
fn archetype_name(linked: &Linked, placed: &Placed) -> Option<String> {
    let What::Model(_) = placed.what else {
        return None;
    };
    named_by_its_file(linked, placed.archetype)
}

/// The name of the archetype `archetype`, where its model is a file of its own called by it.
fn named_by_its_file(linked: &Linked, archetype: u32) -> Option<String> {
    let held = held_at(linked, AssetKey(u64::from(archetype))).ok()?;
    if held.holding == Holding::Dictionary {
        return None;
    }
    let leaf = held.logical.rsplit(['/', '\\']).next()?;
    let stem = leaf.split('.').next()?.to_ascii_lowercase();
    (or_io::string_hash(stem.as_bytes()) == archetype).then_some(stem)
}

/// The names a search of the models of `index` reads: each archetype by the model file called by it.
// ⚠ Every archetype of the mount is looked up for it: made once a world and kept.
pub fn model_search(index: &Index) -> Result<crate::find::SearchNames, WorldError> {
    let linked = linked(index)?;
    Ok(crate::find::SearchNames::named_by(&linked.world, |hash| {
        named_by_its_file(linked, hash)
    }))
}

/// The address of the entity at `place` of the map file at `logical`, which states `guid` for it.
pub(crate) fn address(logical: &str, place: usize, guid: u32) -> String {
    let [entity, stated, _] = WORDS;
    format!("{logical}{entity}{place}{stated}{guid}")
}

/// How node `node` of `body`, which stands under `key`, is named.
pub(crate) fn name_of(
    index: &Index,
    key: u64,
    body: &dyn MapBody,
    node: u32,
) -> Result<NodeName, WorldError> {
    let (map, within) = match interior_of_key(key) {
        Some((map, instance)) => (map, Some(instance)),
        None => (
            MapId::of_key(key).ok_or(WorldError::Lacks("map of that key"))?,
            None,
        ),
    };
    let body: &dyn Any = body;
    let body =
        (body.downcast_ref::<Body>()).ok_or(WorldError::Lacks("body of GTA V's under that key"))?;
    let placed = (body.placed(node)).ok_or(WorldError::Lacks("such entity in the body"))?;
    let [entity, guid, inside] = WORDS;
    // A map of a project's own is no row: its body says which source it is.
    if let Some(source) = body.own() {
        return Ok(NodeName {
            file: source.to_owned(),
            place: node,
            address: format!("{PROJECT}{source}{entity}{node}{guid}{}", placed.guid),
            archetype: u64::from(placed.archetype),
            archetype_name: archetype_name(linked(index)?, placed),
        });
    }
    let (linked, of) = map_of(index, map)?;
    let address = match (within, body.placed_by) {
        (None, _) => address(&of.logical, node as usize, placed.guid),
        (Some(instance), Some(by)) => {
            format!("{}{entity}{instance}{guid}{by}{inside}{node}", of.logical)
        }
        (Some(_), None) => return Err(WorldError::Lacks("instance for the interior's body")),
    };
    Ok(NodeName {
        file: of.logical.clone(),
        place: node,
        address,
        archetype: u64::from(placed.archetype),
        archetype_name: archetype_name(linked, placed),
    })
}

/// What GTA V's edit store calls its operations, a place, a deletion, a list taken back or made again and an addition: stated in the adapter, whose sentences the language gate reads.
pub const EDIT_LABELS: [Sentence; 4] = [
    sentence!("Place an object"),
    sentence!("Delete an object with its far models"),
    sentence!("Take a change of a map back or make it again"),
    sentence!("Add an object to a map of the project's own"),
];

/// What an address states, as [`name_of`] wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Addressed {
    /// The logical path of the map file, or the path of the source in the project's maps content where [`Self::project`] is set.
    pub file: String,
    /// The map is a project's own, which no file of the install holds.
    pub project: bool,
    /// The entity's place in that file, or the place of the instance that places the interior.
    pub place: u32,
    /// The guid of that entity.
    pub guid: u32,
    /// The place inside the interior, for an entity of one.
    pub inside: Option<u32>,
}

/// What `address` states; `None` where it is no map file's path with a place and a guid after it.
pub fn entity_of_address(address: &str) -> Option<Addressed> {
    let [entity, guid, inside] = WORDS;
    let (rest, within) = match address.rsplit_once(inside) {
        Some((rest, place)) => (rest, Some(place.parse::<u32>().ok()?)),
        None => (address, None),
    };
    let (logical, placed) = rest.rsplit_once(entity)?;
    let (place, stated) = placed.split_once(guid)?;
    let (logical, project) = match logical.strip_prefix(PROJECT) {
        Some(source) => (source, true),
        None => (logical, false),
    };
    Some(Addressed {
        file: logical.to_owned(),
        project,
        place: place.parse().ok()?,
        guid: stated.parse().ok()?,
        inside: within,
    })
}

/// The node of `body`, the body of a map of a project's own, that `address` names.
pub(crate) fn node_in(body: &dyn MapBody, address: &str) -> Option<u32> {
    let body: &dyn Any = body;
    let body = body.downcast_ref::<Body>()?;
    let stated = entity_of_address(address).filter(|stated| stated.project)?;
    let held = body.own() == Some(stated.file.as_str()) && stated.inside.is_none();
    (held && body.placed(stated.place).is_some()).then_some(stated.place)
}

/// The node `address` names, as [`name_of`] wrote it.
pub(crate) fn node_at(index: &Index, address: &str) -> Result<NodeId, WorldError> {
    let unread = || WorldError::Unread {
        what: address.to_owned(),
        why: "it is no map file's path with `entity <place>  guid <guid>` after it".to_owned(),
    };
    let stated =
        (entity_of_address(address).filter(|stated| !stated.project)).ok_or_else(unread)?;
    let maps = linked(index)?.world.maps();
    let row = maps.iter().position(|map| map.logical == stated.file);
    let map = MapId(
        row.and_then(|row| u32::try_from(row).ok())
            .ok_or_else(unread)?,
    );
    Ok(match stated.inside {
        Some(node) => (interior_key(map, stated.place), node),
        None => (map.key(), stated.place),
    })
}
