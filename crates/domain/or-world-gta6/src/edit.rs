//! GTA VI's edits of a map body as pure functions: an entity stood, turned and scaled in the
//! metadata tree its body reads to, with the map's extents grown to hold it, each giving back what
//! undoes it. They hold no document and write no file: the app's document owns the tree.
//!
//! ⚠ An entity is taken out, copied or added over the sections of its body and of the maps that
//! name it, not over a tree: that edit is [`entities`].

use or_io::gta6::map::stream::StreamMap;
use or_io::gta6::map::{Archetype, Entity};
use or_io::hash::literal_string_hash as lit;
use or_io::meta::binary::hash_index::default_hash_index;
use or_io::meta::{MetaInstance, Value};
use or_world::transform::Pose;

#[path = "edit_entities.rs"]
pub mod entities;
#[path = "edit_extents.rs"]
pub mod extents;

pub const ENTITIES: u32 = lit(b"entities");
pub const POSITION: u32 = lit(b"position");
pub const ROTATION: u32 = lit(b"rotation");
pub const SCALE_XY: u32 = lit(b"scaleXY");
pub const SCALE_Z: u32 = lit(b"scaleZ");

/// Why a map's tree does not take an edit; nothing of the tree changed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("a placement whose numbers are not all finite is not written")]
    NotFinite,
    #[error("entity {index} of the map's tree holds no value {member}")]
    NoValue { index: usize, member: String },
}

/// One value of a map's tree: a member of the entity `entity`, or of the map itself for `None`.
#[derive(Debug, Clone, PartialEq)]
pub struct Set {
    pub entity: Option<usize>,
    pub member: u32,
    pub value: Value,
}

/// What a placement did beyond the tree it changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    /// The values the tree held where it changed: set again, they undo the placement.
    pub undo: Vec<Set>,
    /// An extent grew to hold the entity's position only: its archetype's box or stream distance is not known.
    pub position_only: bool,
}

/// A member's name as the tree reader names it.
pub fn name(hash: u32) -> String {
    let _names = or_io::meta::binary::hash_index::title_names();
    default_hash_index().name_or_literal(hash)
}

/// The values a placement stores: a `CEntityDef` keeps the conjugate of the quaternion that turns
/// its model, an interior the quaternion itself.
pub fn placement(interior: bool, pose: Pose) -> Result<[(u32, Value); 4], Refused> {
    let q = pose.rotation.normalize();
    let finite = pose.position.is_finite()
        && q.is_finite()
        && pose.scale_xy.is_finite()
        && pose.scale_z.is_finite();
    if !finite {
        return Err(Refused::NotFinite);
    }
    let rotation = match interior {
        true => [q.x, q.y, q.z, q.w],
        false => [-q.x, -q.y, -q.z, q.w],
    };
    Ok([
        (POSITION, Value::Vec3(pose.position.to_array())),
        (ROTATION, Value::Vec4(rotation)),
        (SCALE_XY, Value::Float(f64::from(pose.scale_xy))),
        (SCALE_Z, Value::Float(f64::from(pose.scale_z))),
    ])
}

/// The value `set` names in `tree`.
fn slot<'a>(tree: &'a mut MetaInstance, set: &Set) -> Option<&'a mut Value> {
    let member = name(set.member);
    let Some(index) = set.entity else {
        return tree.get_mut(&member);
    };
    let Value::Array(items) = tree.get_mut(&name(ENTITIES))? else {
        return None;
    };
    match items.get_mut(index)? {
        Value::Struct(inst) | Value::Pointer(Some(inst)) => inst.get_mut(&member),
        _ => None,
    }
}

/// Set each of `sets` in `tree` and give back what sets the tree as it was, the values that changed alone; nothing is set where one is not found.
// A value is never a structure; an array only replaces an array.
pub fn set(tree: &mut MetaInstance, sets: &[Set]) -> Result<Vec<Set>, Refused> {
    // Every member is found, and holds a value of its own and no structure, before any is set.
    for set in sets {
        let scalar = match (slot(tree, set), &set.value) {
            // A list of names is set whole.
            (Some(Value::Array(_)), Value::Array(_)) => true,
            (Some(Value::Struct(_) | Value::Pointer(_) | Value::Array(_) | Value::Map(_)), _) => {
                false
            }
            (Some(_), _) => true,
            (None, _) => false,
        };
        if !scalar {
            return Err(Refused::NoValue {
                index: set.entity.unwrap_or_default(),
                member: name(set.member),
            });
        }
    }
    let mut undo = Vec::new();
    for set in sets {
        if let Some(slot) = slot(tree, set).filter(|slot| **slot != set.value) {
            let value = std::mem::replace(slot, set.value.clone());
            undo.push(Set { value, ..*set });
        }
    }
    Ok(undo)
}

/// What stands entity `index` of a map at `pose`: its four values, and the corners of the extents `tree` holds that grow to hold `e` of archetype `archetype` there.
pub fn placing(
    tree: &MetaInstance,
    index: usize,
    e: &Entity,
    archetype: Option<&Archetype>,
    pose: Pose,
) -> Result<(Vec<Set>, bool), Refused> {
    let values = placement(e.interior, pose)?;
    let (root, position_only) = (extents::extents_of(tree)).map_or_else(Default::default, |held| {
        extents::grown(held, e, archetype, pose)
    });
    let entity = Some(index);
    let sets = (values.into_iter())
        .map(|(member, value)| Set {
            entity,
            member,
            value,
        })
        .chain(root.into_iter().map(|(member, value)| Set {
            entity: None,
            member,
            value,
        }))
        .collect();
    Ok((sets, position_only))
}

/// Stand entity `index` of the map `tree` reads at `pose`, the map's extents grown to hold it: `e` is its record and `archetype` its archetype where one is known.
pub fn place(
    tree: &mut MetaInstance,
    index: usize,
    e: &Entity,
    archetype: Option<&Archetype>,
    pose: Pose,
) -> Result<Placed, Refused> {
    let (sets, position_only) = placing(tree, index, e, archetype, pose)?;
    let undo = set(tree, &sets)?;
    Ok(Placed {
        undo,
        position_only,
    })
}

/// `map` with each entity standing, turned and scaled as `tree` holds it: what a world draws of a map whose document was edited. `None` where the tree does not hold the entities the map read, one for one: one was added or taken out.
pub fn over(map: &StreamMap, tree: &MetaInstance) -> Option<StreamMap> {
    let Some(Value::Array(items)) = tree.get(&name(ENTITIES)) else {
        return None;
    };
    if items.len() != map.entities.len() {
        return None;
    }
    let names = [POSITION, ROTATION, SCALE_XY, SCALE_Z].map(name);
    let mut map = map.clone();
    for (e, item) in map.entities.iter_mut().zip(items) {
        let (Value::Struct(inst) | Value::Pointer(Some(inst))) = item else {
            return None;
        };
        if let Some(Value::Vec3(p)) = inst.get(&names[0]) {
            e.position = *p;
        }
        if let Some(Value::Vec4([x, y, z, w])) = inst.get(&names[1]) {
            // The tree holds a `CEntityDef`'s turn as its conjugate, and the streamer the turn of the model.
            e.rotation = match e.interior {
                true => [*x, *y, *z, *w],
                false => [-x, -y, -z, *w],
            };
        }
        if let Some(Value::Float(s)) = inst.get(&names[2]) {
            e.scale_xy = *s as f32;
        }
        if let Some(Value::Float(s)) = inst.get(&names[3]) {
            e.scale_z = *s as f32;
        }
    }
    Some(map)
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
