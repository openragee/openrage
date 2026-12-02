//! A click of GTA VI's world, answered by the core's pick: the instances a selection drew as the
//! core's columns, the ray tested against them, and what the map body says of the one it meets.
//!
//! ⚠ What is met is named by its map's node: an entity by its own place, an instance of a prop or
//! grass list by its list's place after the entities, and what an interior draws by the entity
//! that places the interior. A far stand-in draws as a card and is no instance: it is never met.

use std::collections::HashMap;
use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;

use glam::{Affine3A, Quat, Vec3, Vec3A};
use or_io::container::rpf::{read_rpf9_body, Rpf9BodyKind, Rpf9ZlibRun};
use or_io::gta6::map::stream::StreamMap;
use or_world::contract::NodeName;
use or_world::model::{AssetKey, Instance as Column, Instances, MapId};
use or_world::pick::{self, PickShape, Picked, Ray, RayHit, Shape};
use or_world::streaming::Level;

use super::read::link;
use super::{ModelRef, Rows, Selected, WorldIndex, BODY_LIMIT};

/// Why a click that met an instance names nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PickError {
    #[error("the index holds no map named {0:08X}")]
    NoMap(u32),
    #[error("the map body at {offset:#X} of {archive} does not read: {why}")]
    Unread {
        archive: String,
        offset: u64,
        why: String,
    },
    #[error("the map body at {offset:#X} of {archive} holds no node {place}")]
    NoNode {
        archive: String,
        offset: u64,
        place: u32,
    },
    #[error("the selection holds no instance {0}")]
    NoInstance(usize),
}

/// The map bodies of an index, read again by a map's name.
#[derive(Clone)]
pub struct Bodies {
    index: Arc<WorldIndex>,
    /// The maps an edit holds in place of an archive's.
    laid: super::Laid,
    /// The maps a made-up world holds in place of an archive's.
    #[cfg(any(test, feature = "made-up"))]
    made_up: Arc<Vec<StreamMap>>,
}

impl Bodies {
    /// The bodies of the maps of `index`, read from its archives.
    pub fn of(index: Arc<WorldIndex>) -> Self {
        Self {
            index,
            laid: super::Laid::default(),
            #[cfg(any(test, feature = "made-up"))]
            made_up: Arc::default(),
        }
    }

    /// The bodies of `index`, with `maps` in place of what its archives hold under their names.
    #[cfg(any(test, feature = "made-up"))]
    pub fn made_up(index: Arc<WorldIndex>, maps: Vec<StreamMap>) -> Self {
        Self {
            index,
            laid: super::Laid::default(),
            made_up: Arc::new(maps),
        }
    }

    /// These bodies, each read as `laid` holds it where an edit holds one.
    pub fn over(mut self, laid: super::Laid) -> Self {
        self.laid = laid;
        self
    }

    pub fn index(&self) -> &WorldIndex {
        &self.index
    }

    /// The archive that holds the map named `name` and the offset of its body there.
    pub fn place(&self, name: u32) -> Result<(PathBuf, u64), PickError> {
        let row = (self.index.map_named(name)).and_then(|at| self.index.maps.get(at));
        let row = row.ok_or(PickError::NoMap(name))?;
        let archive = self.index.archives.get(row.archive as usize);
        Ok((archive.ok_or(PickError::NoMap(name))?.clone(), row.offset))
    }

    /// The name of the map whose body lies at `offset` of `archive`.
    pub fn named_at(&self, archive: &std::path::Path, offset: u64) -> Option<u32> {
        let at = self.index.archives.iter().position(|a| a == archive)?;
        let row = |row: &&crate::index::MapRow| row.archive as usize == at && row.offset == offset;
        self.index.maps.iter().find(row).map(|row| row.name)
    }

    /// The body of the map named `name`, as the streamer reads it: the one an edit holds for it, else its archive's.
    pub fn read(&self, name: u32) -> Result<StreamMap, PickError> {
        match self.laid.get(name) {
            Some(held) => Ok(held.map.clone()),
            None => Ok(self.read_install(name)?.map),
        }
    }

    /// The body of the map named `name` as its archive holds it, whatever an edit holds for it, with its two sections.
    pub fn read_install(&self, name: u32) -> Result<super::LaidBody, PickError> {
        #[cfg(any(test, feature = "made-up"))]
        if let Some(map) = self.made_up.iter().find(|map| map.name == name) {
            return Ok(super::LaidBody {
                map: map.clone(),
                sections: None,
            });
        }
        let (archive, offset) = self.place(name)?;
        let unread = |why: String| PickError::Unread {
            archive: archive.display().to_string(),
            offset,
            why,
        };
        let file = File::open(&archive).map_err(|e| unread(e.to_string()))?;
        let (find, bytes) =
            read_rpf9_body(&file, offset, BODY_LIMIT).map_err(|e| unread(e.to_string()))?;
        let Rpf9BodyKind::Zlib(Rpf9ZlibRun {
            resource: Some(resource),
            ..
        }) = find.kind
        else {
            return Err(unread("it is no resource".to_owned()));
        };
        let (virtual_section, physical) = resource.sections(&bytes);
        let map = or_io::gta6::map::stream::open(virtual_section, physical)
            .map_err(|e| unread(e.to_string()))?;
        Ok(super::LaidBody {
            map,
            sections: Some(Arc::new((virtual_section.to_vec(), physical.to_vec()))),
        })
    }
}

/// What of a map a click met: what its map holds a record of, and so what an edit of the map can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// An entity, which has a record of its own.
    Entity,
    /// What an interior draws: the record is the entity's that places the interior.
    Interior,
    /// An instance of a list of props or of grass, which has no record of its own.
    Listed,
}

/// What a click met, with what the bridge tints it by.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub picked: Picked,
    /// The archive that holds its map, the offset of the map's body there, and its node's place in the body.
    pub body: (PathBuf, u64, u32),
    pub tinted: Tinted,
    pub kind: Kind,
}

/// The instances a frame draws apart from the rest: what was picked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tinted {
    /// The map, by name, and the node's place in it.
    pub node: (u32, u32),
    /// Whether everything its node draws is picked with it: the contents of an interior.
    pub whole: bool,
    pub model: ModelRef,
    pub rows: Rows,
}

impl Tinted {
    /// Whether `instance`, drawn with `model`, is what was picked: the same model placed by the same rows, which holds an instance drawn twice while its parent is held, or anything of a node picked whole.
    pub fn holds(&self, instance: &super::Instance, model: ModelRef) -> bool {
        (self.whole && instance.node == self.node)
            || (model == self.model && instance.rows == self.rows)
    }
}

/// `found` as the map `map` stands its entity now: its position, turn and scales, and the rows the frame tints it by; `None` where the map no longer holds that entity, or holds another archetype there.
// What is no entity (an instance of a list) and what an interior draws are given back as they were found.
pub fn restated(found: &Found, map: &StreamMap) -> Option<Found> {
    let at = found.tinted.node.1 as usize;
    let Some(e) = map.entities.get(at) else {
        let nodes = map.entities.len() + map.prop_lists.len() + map.grass.len();
        return (at < nodes).then(|| found.clone());
    };
    if e.archetype_word != found.picked.name.archetype {
        return None;
    }
    if found.tinted.whole {
        return Some(found.clone());
    }
    let rows = super::read::entity_rows(e);
    let (was, now) = (affine_of(&found.tinted.rows), affine_of(&rows));
    let (scale, rotation, position) = now.to_scale_rotation_translation();
    let [x, y, z, radius] = found.picked.sphere;
    let centre = now.transform_point3(was.inverse().transform_point3(Vec3::new(x, y, z)));
    let grown = super::stretch(&rows) / super::stretch(&found.tinted.rows).max(f32::MIN_POSITIVE);
    let mut found = found.clone();
    found.tinted.rows = rows;
    (
        found.picked.position,
        found.picked.rotation,
        found.picked.scale,
    ) = (position, rotation, scale);
    found.picked.sphere = [centre.x, centre.y, centre.z, radius * grown];
    Some(found)
}

/// The rows of an instance as a transform.
fn affine_of(rows: &Rows) -> Affine3A {
    let column = |at: usize| Vec3A::new(rows[0][at], rows[1][at], rows[2][at]);
    Affine3A::from_cols(column(0), column(1), column(2), column(3))
}

/// Which instances of `selected` a frame draws where `ready` says which models are on the device or never will be: one of a chunk gated by a swap draws on its side of the swap alone, and one that only casts a shadow is not seen.
fn shown(selected: &Selected, ready: &dyn Fn(ModelRef) -> bool) -> Vec<bool> {
    let mut shown: Vec<bool> = (selected.instances.iter())
        .map(|instance| !instance.cast_only)
        .collect();
    for chunk in &selected.chunks {
        let Some((swap, after)) = chunk.gate else {
            continue;
        };
        let open = (selected.swaps.get(swap as usize))
            .is_some_and(|swap| swap.waits.iter().all(|model| ready(*model)));
        if open != after {
            let run = shown.get_mut(chunk.from as usize..chunk.to as usize);
            run.into_iter().flatten().for_each(|shown| *shown = false);
        }
    }
    shown
}

/// The instances of `selected` as the core's columns, in their order, each model named by its place among the selection's; one a frame does not draw is wholly faded out.
pub fn columns(selected: &Selected, ready: &dyn Fn(ModelRef) -> bool) -> Instances {
    let shown = shown(selected, ready);
    let mut out = Instances::of_width(0);
    for (instance, shown) in selected.instances.iter().zip(shown) {
        let c = instance.centre;
        out.push(Column {
            node: (u64::from(instance.node.0), instance.node.1),
            model: AssetKey(u64::from(instance.model)),
            rows: instance.rows,
            sphere: [c.x, c.y, c.z, instance.radius],
            fade: if shown { instance.fade } else { 0.0 },
            words: &[],
        });
    }
    out
}

/// What a map's body says of one of its nodes.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stated {
    /// Its archetype's word.
    word: u64,
    level: Level,
    /// The map, by name, and the place of the node that draws for it from afar.
    parent: Option<(u32, u32)>,
    /// Where it stands, how it is turned and its scales, for an entity that places an interior.
    interior: Option<(Vec3, Quat, Vec3)>,
    /// Whether it is an entity, and no list.
    entity: bool,
}

/// What `map` says of its node `place`: an entity, then a prop list, then a grass list; `None` past the last.
fn node_of(map: &StreamMap, place: u32) -> Option<Stated> {
    let at = place as usize;
    let lists = at.checked_sub(map.entities.len());
    let (word, level, parent, interior) = match (map.entities.get(at), lists) {
        (Some(e), _) => {
            let stands = e.interior.then(|| {
                let turned = Quat::from_array(e.rotation).normalize();
                let scale = Vec3::new(e.scale_xy, e.scale_xy, e.scale_z);
                (Vec3::from(e.position), turned, scale)
            });
            (e.archetype_word, e.lod_level, e.parent, stands)
        }
        (None, Some(k)) => match (map.prop_lists.get(k), k.checked_sub(map.prop_lists.len())) {
            (Some(list), _) => (list.archetype_word, list.lod_level, list.parent, None),
            (None, Some(g)) => {
                let list = map.grass.get(g)?;
                (list.archetype_word, list.lod_level, None, None)
            }
            (None, None) => return None,
        },
        (None, None) => return None,
    };
    let (parent, _) = link(map, map.name, parent);
    let parent = parent.and_then(|parent| Some((u32::try_from(parent.map).ok()?, parent.node)));
    Some(Stated {
        word,
        level: Level::from_raw(level),
        parent,
        interior,
        entity: at < map.entities.len(),
    })
}

/// The map bodies a pick read, each once.
struct Read<'a> {
    bodies: &'a Bodies,
    held: HashMap<u32, Result<StreamMap, PickError>>,
    named: &'a dyn Fn(u64) -> Option<String>,
}

impl Read<'_> {
    /// The name of the node `place` of the map named `map`, with what its body says of it.
    fn name(&mut self, (map, place): (u32, u32)) -> Result<(NodeName, Stated), PickError> {
        let (archive, offset) = self.bodies.place(map)?;
        let body = (self.held.entry(map)).or_insert_with(|| self.bodies.read(map));
        let body = body.as_ref().map_err(Clone::clone)?;
        let archive = archive.display().to_string();
        let Some(stated) = node_of(body, place) else {
            return Err(PickError::NoNode {
                archive,
                offset,
                place,
            });
        };
        // ⚠ The words `rpf map-entity` takes after its verb, in their order: the archive, the offset of the map's body, the entity.
        let file = format!("{archive} {offset:#X}");
        // ⚠ A path that holds a space is one word of a command only between quotes.
        let word = match archive.contains(char::is_whitespace) {
            true => format!("\"{archive}\""),
            false => archive.clone(),
        };
        let name = NodeName {
            address: format!("{word} {offset:#X} {place}"),
            file,
            place,
            archetype: stated.word,
            archetype_name: (self.named)(stated.word),
        };
        Ok((name, stated))
    }
}

/// What `ray` meets first of what `selected` draws, each instance tested by the shape `shapes` holds of its model and one of a model it does not hold never met; `Ok(None)` where the ray meets nothing.
// ⚠ A model the device does not hold is not drawn: a click cannot mean what a person does not see.
pub fn pick(
    ray: &Ray,
    selected: &Selected,
    shapes: &HashMap<ModelRef, Arc<Shape>>,
    ready: &dyn Fn(ModelRef) -> bool,
    bodies: &Bodies,
    named: &dyn Fn(u64) -> Option<String>,
) -> Result<Option<Found>, PickError> {
    let columns = columns(selected, ready);
    let model_at = |key: AssetKey| selected.models.get(key.0 as usize).copied();
    let shaped = |key: AssetKey| match model_at(key).and_then(|model| shapes.get(&model)) {
        Some(shape) => PickShape::Mesh(shape),
        None => PickShape::Unseen,
    };
    let Some(met) = pick::pick(ray, &columns, shaped) else {
        return Ok(None);
    };
    describe(selected, &columns, &met, bodies, named).map(Some)
}

/// What the map bodies say of the instance `met` of `selected`, whose columns are `columns`.
fn describe(
    selected: &Selected,
    columns: &Instances,
    met: &RayHit,
    bodies: &Bodies,
    named: &dyn Fn(u64) -> Option<String>,
) -> Result<Found, PickError> {
    let gone = PickError::NoInstance(met.at);
    let instance = selected.instances.get(met.at).ok_or(gone.clone())?;
    let model = (selected.models.get(instance.model as usize)).ok_or(gone)?;
    let node = instance.node;
    let mut read = Read {
        bodies,
        held: HashMap::new(),
        named,
    };
    let (name, stated) = read.name(node)?;
    let parent = stated.parent.map(|parent| {
        let id = (u64::from(parent.0), parent.1);
        (id, read.name(parent).ok().map(|(name, _)| name))
    });
    // ⚠ By the rows as they are stored: two files that state one placement state the same numbers.
    let same = |other: &usize| {
        let twin = &selected.instances[*other];
        twin.node != node && twin.model == instance.model && twin.rows == instance.rows
    };
    let mut twins: Vec<NodeName> = Vec::new();
    for other in (0..selected.instances.len()).filter(same) {
        if columns.fade[other] == 0.0 {
            continue;
        }
        if let Ok((twin, _)) = read.name(selected.instances[other].node) {
            if !twins.contains(&twin) {
                twins.push(twin);
            }
        }
    }
    // What an interior draws selects the entity that places the interior, which stands where its record says.
    let (scale, rotation, position) = match stated.interior {
        Some((position, rotation, scale)) => (scale, rotation, position),
        None => affine_of(&instance.rows).to_scale_rotation_translation(),
    };
    let centre: Vec3 = instance.centre;
    let (archive, offset) = bodies.place(node.0)?;
    let row = bodies.index().map_named(node.0).unwrap_or_default();
    let picked = Picked {
        node: (u64::from(node.0), node.1),
        map: MapId(row as u32),
        name,
        model: AssetKey(u64::from(instance.model)),
        position,
        rotation,
        scale,
        sphere: [centre.x, centre.y, centre.z, instance.radius],
        level: stated.level,
        fade: instance.fade,
        parent,
        distance: met.distance,
        by: met.by,
        twins,
    };
    Ok(Found {
        picked,
        body: (archive, offset, node.1),
        tinted: Tinted {
            node,
            whole: stated.interior.is_some(),
            model: *model,
            rows: instance.rows,
        },
        kind: match (stated.interior.is_some(), stated.entity) {
            (true, _) => Kind::Interior,
            (false, true) => Kind::Entity,
            (false, false) => Kind::Listed,
        },
    })
}

#[cfg(test)]
#[path = "stream_pick_tests.rs"]
mod tests;
