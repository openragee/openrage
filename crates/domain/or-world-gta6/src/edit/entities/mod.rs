//! A GTA VI map's entities copied in, a new one of an archetype placed, or one removed, across the
//! maps that name it, with its extents following: the one edit `rpf map-entity`, the Map screen and
//! the World screen make, over the sections of each body.
//!
//! ⚠ A copy goes at the end of the entities, so no index of an entity before it moves, and the
//! indices past them into the map's prop and grass lists are raised in its own map and in each map
//! that names it; a
//! removal lowers every index past the entity that goes, in its map and in each map that names it.
//! No light, occluder or entity set of a map body names a map's entity by its position: an entity's
//! lights are among its own extensions, which a copy does not take, and an entity set lists the
//! entities of its interior archetype.

use std::collections::{BTreeSet, HashMap};

use glam::{Quat, Vec3};
use or_io::container::rpf::Rpf9Sections;
use or_io::gta6::hash::{name_hash32, name_hash64};
use or_io::gta6::map::grow::{
    add_entity_across, child_count_changed, entities_union, remove_entity_across,
    set_entities_extents,
};
use or_io::gta6::map::links::{self, Links};
use or_io::gta6::map::{self, Aabb, Archetype, ArchetypeClass, Entity, MapBody, MapData};
use or_io::meta::binary::rbm::gta6::read_model;
use or_io::meta::binary::rbm::schema::RbmModel;
use or_world::transform::{placed_corners, scale_of};

/// `LODTYPES_DEPTH_HD` and `LODTYPES_DEPTH_ORPHANHD`.
const HD: u8 = 0;
const ORPHAN_HD: u8 = 5;
/// `CMapData`'s `entities`, and its `streamingExtentsMin` and `entitiesExtentsMin`, each max 16
/// bytes after its min, at the offsets the map reader checks every body's class table for.
const ENTITIES: usize = 0xD0;
const STREAMING_EXTENTS: usize = 0x90;
const ENTITIES_EXTENTS: usize = 0xB0;
/// The `CEntityDef` members written here, at the offsets the map reader checks.
const ROTATION: usize = 0x10;
const ARCHETYPE_WORD: usize = 0x20;
const POSITION: usize = 0x38;
const ARCHETYPE_NAME: usize = 0x44;
const SCALE_XY: usize = 0x54;
const SCALE_Z: usize = 0x58;
const LOD_DIST: usize = 0x60;
const TINT: usize = 0x70;

/// Why an edit of a GTA VI map's entities was refused.
#[derive(Debug, thiserror::Error)]
pub enum EditEntitiesError {
    #[error(transparent)]
    Map(#[from] map::MapError),
    #[error(transparent)]
    Meta(#[from] or_io::meta::MetaError),
    #[error(transparent)]
    Grow(#[from] or_io::gta6::map::grow::MapGrowError),
    #[error("the body is a CMapTypes, which places no entity")]
    NotMapData,
    #[error("no entity is chosen to copy")]
    EmptyCopy,
    #[error(
        "a placement whose numbers are not all finite, or whose turn is no rotation, is not written"
    )]
    NotFinite,
    #[error("entity {index} is past the map's {count}")]
    EntityOutOfRange { index: usize, count: usize },
    #[error("the archetype {name:#010X} is an interior's, which a CMloInstanceDef places with its entity sets and portals, and a CEntityDef copied in does not")]
    InteriorArchetype { name: u32 },
    #[error("an archetype's name is never 0")]
    ZeroArchetypeName,
    #[error("the edited map holds no entity {0}")]
    MissingEditedEntity(usize),
    #[error("the edited map does not read back as written")]
    ReadbackMismatch,
    #[error("the edited map does not read back: {0}")]
    ReadbackFailed(#[source] Box<EditEntitiesError>),
    #[error("entity {0}'s record is not where its pointer names")]
    RecordPointer(usize),
    #[error("block {block} holds no {len} bytes at {at:#X}")]
    BlockOutOfBounds { block: u32, len: usize, at: usize },
}

/// The archetypes the map types bodies at hand state, by the word an entity names each by.
pub type Gta6Archetypes = HashMap<u64, Archetype>;

/// Where a new entity stands: its position, the quaternion that turns its model, and its scales.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gta6Placement {
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub scale_xy: f32,
    pub scale_z: f32,
}

/// An edit of a GTA VI map's entities.
#[derive(Debug, Clone, PartialEq)]
pub enum Gta6EntityEdit {
    /// A copy of each entity of `from`, once each, `offset` from its source; an orphan where `orphan` or its source is above HD.
    Copies {
        from: Vec<usize>,
        orphan: bool,
        offset: [f32; 3],
    },
    /// An orphan of the archetype `name` (word `word`) at `at`, its other fields `template`'s but `lodDist` −1 and tint 0.
    New {
        template: usize,
        name: u32,
        word: u64,
        at: Gta6Placement,
    },
    Remove(usize),
}

/// What became of the map's stored extents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gta6Extents {
    /// They already held the edit.
    Kept,
    /// Grown over each entity added, by its archetype's box and stream distance.
    Grown,
    /// Grown, over the position alone of an entity whose archetype's box or distance is not known.
    PositionOnly,
    /// `entitiesExtents` recomputed over the boxes left.
    Recomputed,
    /// `entitiesExtents` kept, as the box of an entity left is not known.
    BoxNotKnown,
}

/// What an edit made of the map and of the maps it renumbered.
#[derive(Debug)]
pub struct Gta6EntityEdited {
    pub map: Rpf9Sections,
    /// Each map of those given that changed, by its index there.
    pub others: Vec<(usize, Rpf9Sections)>,
    /// The entities added, in order.
    pub added: Vec<usize>,
    pub extents: Gta6Extents,
    /// The bytes of the map's two sections together, before and after.
    pub bytes: (usize, usize),
}

/// `edit` made on `map` across `others`, the maps that name it as a parent and its own parent map; nothing given changes.
// A refusal says why by name; where a body has no room, map_grow names the block that has none.
pub fn gta6_entity_edit(
    map: &Rpf9Sections,
    others: &[Rpf9Sections],
    edit: &Gta6EntityEdit,
    archetypes: &Gta6Archetypes,
) -> Result<Gta6EntityEdited, EditEntitiesError> {
    let first = read(map)?;
    let mut m = map.clone();
    let mut work = others.to_vec();
    let mut changed = BTreeSet::new();
    let mut added = Vec::new();
    match edit {
        Gta6EntityEdit::Copies {
            from,
            orphan,
            offset,
        } => {
            if from.is_empty() {
                return Err(EditEntitiesError::EmptyCopy);
            }
            if !offset.iter().all(|v| v.is_finite()) {
                return Err(EditEntitiesError::NotFinite);
            }
            let mut seen = BTreeSet::new();
            for &k in from.iter().filter(|k| seen.insert(**k)) {
                let count = first.entities.len();
                let source = (first.entities.get(k))
                    .ok_or(EditEntitiesError::EntityOutOfRange { index: k, count })?;
                let alone = *orphan || !matches!(source.lod_level, HD | ORPHAN_HD);
                let in_map = match alone {
                    true => None,
                    false => in_map_parent(&m, k)?,
                };
                let (at, by) = add_entity_across(&mut m, &mut work, k, alone)?;
                // A parent in the copy's own map counts it here; one in another map was counted there.
                if let Some(p) = in_map {
                    child_count_changed(&mut m, p, 1)?;
                }
                if *offset != [0.0; 3] {
                    let mut e = entity_of(&m, at)?;
                    e.position = std::array::from_fn(|a| source.position[a] + offset[a]);
                    write_entity(&mut m, at, &e)?;
                }
                changed.extend(by);
                added.push(at);
            }
        }
        Gta6EntityEdit::New {
            template,
            name,
            word,
            at,
        } => {
            if archetypes
                .get(word)
                .is_some_and(|a| a.class == ArchetypeClass::Interior)
            {
                return Err(EditEntitiesError::InteriorArchetype { name: *name });
            }
            if *name == 0 {
                return Err(EditEntitiesError::ZeroArchetypeName);
            }
            let finite = (at.position.iter())
                .chain(&at.rotation)
                .chain([&at.scale_xy, &at.scale_z])
                .all(|v| v.is_finite());
            let turn = Quat::from_array(at.rotation);
            if !finite || turn.length() < 1e-6 {
                return Err(EditEntitiesError::NotFinite);
            }
            let q = turn.normalize();
            let (k, by) = add_entity_across(&mut m, &mut work, *template, true)?;
            let mut e = entity_of(&m, k)?;
            // A `CEntityDef` stores the conjugate of the quaternion that turns its model.
            e.rotation = [-q.x, -q.y, -q.z, q.w];
            (e.archetype_word, e.archetype_name) = (*word, *name);
            e.position = at.position;
            (e.scale_xy, e.scale_z) = (at.scale_xy, at.scale_z);
            // −1 is where the archetype's distance applies.
            (e.lod_dist, e.tint_value) = (-1.0, 0);
            write_entity(&mut m, k, &e)?;
            changed.extend(by);
            added.push(k);
        }
        Gta6EntityEdit::Remove(index) => {
            changed.extend(remove_entity_across(&mut m, &mut work, *index)?);
        }
    }
    let extents = match edit {
        Gta6EntityEdit::Remove(_) => recompute(&mut m, archetypes)?,
        _ => grow(&mut m, &added, archetypes)?,
    };
    let others = (changed.into_iter())
        .filter_map(|k| Some((k, work.get(k)?.clone())))
        .collect();
    Ok(Gta6EntityEdited {
        bytes: (length(map), length(&m)),
        map: m,
        others,
        added,
        extents,
    })
}

/// The bytes of a body's two sections together.
fn length(s: &Rpf9Sections) -> usize {
    s.virtual_section.len() + s.physical.len()
}

fn read(s: &Rpf9Sections) -> Result<MapData, EditEntitiesError> {
    match map::open(&s.virtual_section, &s.physical)? {
        MapBody::Data(m) => Ok(m),
        MapBody::Types(_) => Err(EditEntitiesError::NotMapData),
    }
}

fn entity_of(s: &Rpf9Sections, k: usize) -> Result<Entity, EditEntitiesError> {
    (read(s)?.entities.get(k).cloned()).ok_or(EditEntitiesError::MissingEditedEntity(k))
}

/// The `parentIndex` of entity `k` where it names an entity of its own map (selector −1).
fn in_map_parent(s: &Rpf9Sections, k: usize) -> Result<Option<i16>, EditEntitiesError> {
    match links::open(&s.virtual_section, &s.physical)? {
        (_, Ok(Links::Data(l))) => Ok((l.entities.get(k))
            .filter(|link| link.map.is_none() && link.parent_index >= 0)
            .map(|link| link.parent_index)),
        (_, Ok(Links::Types(_))) => Err(EditEntitiesError::NotMapData),
        (_, Err(e)) => Err(e.into()),
    }
}

/// `e`'s archetype box of `archetypes` scaled, turned and placed, as a map's extents hold it.
fn placed(archetypes: &Gta6Archetypes, e: &Entity) -> Option<Aabb> {
    let a = archetypes.get(&e.archetype_word)?;
    let scale = scale_of(e.scale_xy, e.scale_z);
    let turn = Quat::from_array(e.model_rotation()).normalize();
    let (lo, hi) = (Vec3::from(a.bb_min) * scale, Vec3::from(a.bb_max) * scale);
    let corners = placed_corners(lo, hi, turn, Vec3::from(e.position));
    let (min, max) = (corners.iter()).fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(a, b), c| {
        (a.min(*c), b.max(*c))
    });
    Some(Aabb {
        min: min.to_array(),
        max: max.to_array(),
    })
}

fn union(a: Aabb, b: Aabb) -> Aabb {
    Aabb {
        min: std::array::from_fn(|k| a.min[k].min(b.min[k])),
        max: std::array::from_fn(|k| a.max[k].max(b.max[k])),
    }
}

/// `held` grown to hold `p`; whether it moved.
fn hold(held: &mut Aabb, p: Vec3) -> bool {
    let point = Aabb {
        min: p.to_array(),
        max: p.to_array(),
    };
    let now = union(*held, point);
    let moved = now != *held;
    *held = now;
    moved
}

/// The extents grown over each entity of `added`, as GTA V's placement grows its map's:
/// `entitiesExtents` over the archetype's box as placed, `streamingExtents` over the position give
/// or take the stream distance, each over the position alone where its measure is not known.
fn grow(
    s: &mut Rpf9Sections,
    added: &[usize],
    archetypes: &Gta6Archetypes,
) -> Result<Gta6Extents, EditEntitiesError> {
    let m = read(s)?;
    let (mut entities, mut streaming) = (m.entities_extents, m.streaming_extents);
    let mut position_only = false;
    for e in added.iter().filter_map(|k| m.entities.get(*k)) {
        let p = Vec3::from(e.position);
        match placed(archetypes, e) {
            Some(b) => entities = union(entities, b),
            None => position_only |= hold(&mut entities, p),
        }
        let reach = match e.lod_dist >= 0.0 {
            true => Some(e.lod_dist),
            false => archetypes.get(&e.archetype_word).map(|a| a.lod_dist),
        };
        match reach.filter(|d| d.is_finite() && *d >= 0.0) {
            Some(d) => {
                let d = Vec3::splat(d);
                let reached = Aabb {
                    min: (p - d).to_array(),
                    max: (p + d).to_array(),
                };
                streaming = union(streaming, reached);
            }
            None => position_only |= hold(&mut streaming, p),
        }
    }
    if (entities, streaming) == (m.entities_extents, m.streaming_extents) {
        return Ok(Gta6Extents::Kept);
    }
    let mut expected = m.clone();
    (expected.entities_extents, expected.streaming_extents) = (entities, streaming);
    let model = model_of(s)?;
    let mut work = s.clone();
    for (at, corner) in [
        (STREAMING_EXTENTS, streaming.min),
        (STREAMING_EXTENTS + 0x10, streaming.max),
        (ENTITIES_EXTENTS, entities.min),
        (ENTITIES_EXTENTS + 0x10, entities.max),
    ] {
        // Each corner's fourth lane is kept as read.
        put(&mut work, &model, model.root_block_id, at, &floats(&corner))?;
    }
    held(&work, &expected)?;
    *s = work;
    Ok(match position_only {
        true => Gta6Extents::PositionOnly,
        false => Gta6Extents::Grown,
    })
}

/// `entitiesExtents` recomputed as the union of the boxes left where every one is known; the
/// streaming extents are kept, a box that still holds every entity left.
fn recompute(
    s: &mut Rpf9Sections,
    archetypes: &Gta6Archetypes,
) -> Result<Gta6Extents, EditEntitiesError> {
    let left = read(s)?;
    let empty =
        left.entities.is_empty() && left.prop_lists.is_empty() && left.grass_lists.is_empty();
    match entities_union(&left, |e| placed(archetypes, e)) {
        None if empty => Ok(Gta6Extents::Kept),
        None => Ok(Gta6Extents::BoxNotKnown),
        Some(union) if union == left.entities_extents => Ok(Gta6Extents::Kept),
        Some(union) => {
            set_entities_extents(s, union)?;
            Ok(Gta6Extents::Recomputed)
        }
    }
}

fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn model_of(s: &Rpf9Sections) -> Result<RbmModel, EditEntitiesError> {
    Ok(read_model(&s.virtual_section, &s.physical)?)
}

/// Entity `k`'s record given `e`'s turn, archetype, position, scales, stream distance and tint,
/// kept only once the map reads back as the one it read with entity `k` as `e`.
fn write_entity(s: &mut Rpf9Sections, k: usize, e: &Entity) -> Result<(), EditEntitiesError> {
    let model = model_of(s)?;
    let mut expected = read(s)?;
    let slot = (expected.entities.get_mut(k)).ok_or(EditEntitiesError::MissingEditedEntity(k))?;
    *slot = e.clone();
    let (block, at) = record(&model, k)?;
    let fields: [(usize, Vec<u8>); 8] = [
        (ROTATION, floats(&e.rotation)),
        (ARCHETYPE_WORD, e.archetype_word.to_le_bytes().to_vec()),
        (POSITION, floats(&e.position)),
        (ARCHETYPE_NAME, e.archetype_name.to_le_bytes().to_vec()),
        (SCALE_XY, e.scale_xy.to_le_bytes().to_vec()),
        (SCALE_Z, e.scale_z.to_le_bytes().to_vec()),
        (LOD_DIST, e.lod_dist.to_le_bytes().to_vec()),
        (TINT, e.tint_value.to_le_bytes().to_vec()),
    ];
    let mut work = s.clone();
    for (member, bytes) in fields {
        put(&mut work, &model, block, at + member, &bytes)?;
    }
    held(&work, &expected)?;
    *s = work;
    Ok(())
}

fn held(s: &Rpf9Sections, expected: &MapData) -> Result<(), EditEntitiesError> {
    match read(s) {
        Ok(again) if again == *expected => Ok(()),
        Ok(_) => Err(EditEntitiesError::ReadbackMismatch),
        Err(e) => Err(EditEntitiesError::ReadbackFailed(Box::new(e))),
    }
}

fn data(model: &RbmModel, block: u32) -> Option<&[u8]> {
    model
        .block(i32::try_from(block).ok()?)
        .map(|b| b.data.as_slice())
}

fn word(bytes: &[u8], at: usize) -> Option<u64> {
    let held: [u8; 8] = bytes.get(at..at.checked_add(8)?)?.try_into().ok()?;
    Some(u64::from_le_bytes(held))
}

/// The block and offset of entity `k`'s record.
fn record(model: &RbmModel, k: usize) -> Result<(u32, usize), EditEntitiesError> {
    let missing = || EditEntitiesError::RecordPointer(k);
    let root = data(model, model.root_block_id).ok_or_else(missing)?;
    let array = word(root, ENTITIES).ok_or_else(missing)?;
    let pointers = data(model, (array & 0xFFF) as u32).ok_or_else(missing)?;
    let at = (usize::try_from(array >> 20).ok())
        .and_then(|first| first.checked_add(8 * k))
        .ok_or_else(missing)?;
    let raw = word(pointers, at).ok_or_else(missing)?;
    let offset = usize::try_from(raw >> 20).map_err(|_| missing())?;
    Ok(((raw & 0xFFF) as u32, offset))
}

/// `bytes` written at `at` of block `block`, in the section its address names.
fn put(
    s: &mut Rpf9Sections,
    model: &RbmModel,
    block: u32,
    at: usize,
    bytes: &[u8],
) -> Result<(), EditEntitiesError> {
    let outside = || EditEntitiesError::BlockOutOfBounds {
        block,
        len: bytes.len(),
        at,
    };
    let b = (i32::try_from(block).ok())
        .and_then(|id| model.block(id))
        .ok_or_else(outside)?;
    let end = (at.checked_add(bytes.len()))
        .filter(|end| *end <= b.data.len())
        .ok_or_else(outside)?;
    let section = match b.data_addr >> 28 {
        5 => &mut s.virtual_section,
        6 => &mut s.physical,
        _ => return Err(outside()),
    };
    let from = (b.data_addr & 0x0FFF_FFFF) as usize;
    let dst = section.get_mut(from + at..from + end).ok_or_else(outside)?;
    dst.copy_from_slice(bytes);
    Ok(())
}

/// The archetype `typed` names: its 32-bit name, the word an entity names it by, and whether `archetypes` states it.
// Text is hashed, and a `0x` name is looked up.
pub fn archetype_named(
    typed: &str,
    m: &MapData,
    archetypes: &Gta6Archetypes,
) -> Result<(u32, u64, bool), String> {
    let stated = |word: u64| archetypes.contains_key(&word);
    if let Some(hex) = typed
        .strip_prefix("0x")
        .or_else(|| typed.strip_prefix("0X"))
    {
        let name = u32::from_str_radix(hex, 16)
            .map_err(|_| format!("'{typed}' is not a 32-bit archetype name"))?;
        let word = (archetypes.values().find(|a| a.name == name).map(|a| a.name_word))
            .or_else(|| (m.entities.iter().find(|e| e.archetype_name == name)).map(|e| e.archetype_word))
            .ok_or_else(|| format!("the archetype {name:#010X} is in no map types body of the archive and no entity of the map names it, so the 64-bit word an entity names it by is not known: give its name as text"))?;
        return Ok((name, word, stated(word)));
    }
    let text = typed.trim().to_ascii_lowercase();
    if text.is_empty() {
        return Err("the archetype's name is empty".to_string());
    }
    let word = name_hash64(text.as_bytes());
    Ok((name_hash32(text.as_bytes()), word, stated(word)))
}

/// The entity whose record a new one of the archetype `word` starts from.
// The first that is no interior and places that archetype, else the first HD or ORPHANHD one, else
// the first that is no interior.
pub fn template(m: &MapData, word: u64) -> Result<usize, String> {
    let entities = &m.entities;
    (entities.iter().position(|e| !e.interior && e.archetype_word == word))
        .or_else(|| (entities.iter()).position(|e| !e.interior && matches!(e.lod_level, 0 | 5)))
        .or_else(|| entities.iter().position(|e| !e.interior))
        .ok_or_else(|| "the map places no CEntityDef to start a new entity from: an entity is added as a copy of a record the map holds".to_string())
}

#[cfg(any(test, feature = "made-up"))]
pub mod made_up;

#[cfg(test)]
mod tests;
