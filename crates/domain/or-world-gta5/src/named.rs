//! How GTA V names a node a pick met: the logical path of its map file with the entity's place
//! and guid there, in the words a search of an install prints a placement by, and for an entity
//! of an interior, those of the instance that places the interior and then its own place in it.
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

/// The name of the archetype `placed` names, where its model is a file of its own called by it.
// ⚠ A type file states an archetype's hash and never its name, and an entry of a dictionary has no file to be called by.
fn archetype_name(linked: &Linked, placed: &Placed) -> Option<String> {
    let What::Model(_) = placed.what else {
        return None;
    };
    let held = held_at(linked, AssetKey(u64::from(placed.archetype))).ok()?;
    if held.holding == Holding::Dictionary {
        return None;
    }
    let leaf = held.logical.rsplit(['/', '\\']).next()?;
    let stem = leaf.split('.').next()?.to_ascii_lowercase();
    (or_io::string_hash(stem.as_bytes()) == placed.archetype).then_some(stem)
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
    let (linked, of) = map_of(index, map)?;
    let body: &dyn Any = body;
    let body =
        (body.downcast_ref::<Body>()).ok_or(WorldError::Lacks("body of GTA V's under that key"))?;
    let placed = (body.placed(node)).ok_or(WorldError::Lacks("such entity in the body"))?;
    let [entity, guid, inside] = WORDS;
    let address = match (within, body.placed_by) {
        (None, _) => format!("{}{entity}{node}{guid}{}", of.logical, placed.guid),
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

/// What GTA V's edit store calls its operations, a place, a deletion and a list taken back or made again: stated in the adapter, whose sentences the language gate reads.
pub const EDIT_LABELS: [Sentence; 3] = [
    sentence!("Place an object"),
    sentence!("Delete an object with its far models"),
    sentence!("Take a change of a map back or make it again"),
];

/// What an address states, as [`name_of`] wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Addressed {
    /// The logical path of the map file.
    pub file: String,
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
    Some(Addressed {
        file: logical.to_owned(),
        place: place.parse().ok()?,
        guid: stated.parse().ok()?,
        inside: within,
    })
}

/// The node `address` names, as [`name_of`] wrote it.
pub(crate) fn node_at(index: &Index, address: &str) -> Result<NodeId, WorldError> {
    let unread = || WorldError::Unread {
        what: address.to_owned(),
        why: "it is no map file's path with `entity <place>  guid <guid>` after it".to_owned(),
    };
    let stated = entity_of_address(address).ok_or_else(unread)?;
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
