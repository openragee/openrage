//! A map and an interior of GTA V as bodies of the contract: the nodes `world_forest` reads, a
//! parent named by its map's row where the reader names it by the map's name, beside each node
//! what it places, and what the map states beside its entities.
//!
//! ⚠ A map's grass lists are nodes after its entities: node `placed.len() + i` is the box of grass
//! list `i`, which draws within the list's distance of the box's centre grown by half the box's
//! diagonal, every instance at once.

use std::any::Any;
use std::sync::Arc;

use crate::world_forest::read::{self, Placed, ReadMap, What};
use crate::world_forest::{self, NoModel, Unread};
use crate::world_index::{self, Map};
use crate::MapData;
use crate::WorldSource;
use or_world::contract::{MapBody, MapReader, OwnMap, Worker, WorldError};
use or_world::model::{
    interior_key, signed_fade, skipped_of, AssetKey, Drawn, Draws, Gate, Index, Instance,
    Instances, InteriorPlaced, Light, MapId, Moment, Occluders,
};
use or_world::streaming::{Category, Extent, Kind, Level, Node, ParentRef};

use crate::beside::{beside, Beside};
use crate::index::{linked, map_of};
use crate::install::Gta5World;
use crate::models::BOX;

/// How many words of its own GTA V gives an instance: the name of its archetype, then its level in the low byte and above it why it stands as a box, then what the game's programs are told of it for a draw ([`crate::profile::EntityWord`]).
pub const WORDS: usize = 3;
/// The third word of an instance of a grass list: a list states no ambient byte, no tint row and no interior, so it is drawn as an entity that states none.
const GRASS_DRAWN: u32 = crate::profile::EntityWord::UNSTATED.packed();
/// The second word's bits above the level for an instance whose entity names no archetype.
pub const BOXED_UNNAMED: u32 = 1 << 8;
/// The second word's bits above the level for an instance whose archetype no type file declares.
pub const BOXED_UNDECLARED: u32 = 2 << 8;

/// A map or an interior, read.
pub struct Body {
    nodes: Vec<Node>,
    placed: Vec<Placed>,
    interiors: Vec<InteriorPlaced>,
    /// Entities that state no level, or one that is none.
    pub unleveled: u32,
    /// Entities that name a parent in a parent map the mount lacks.
    pub links_lost: u32,
    bytes: u64,
    /// What the map states beside its entities; nothing for an interior.
    pub beside: Beside,
    /// The guid of the instance that places it, for an interior.
    pub(crate) placed_by: Option<u32>,
    /// The radius of the sphere about the model of each grass list of [`Beside::grass`], before an instance's scale.
    grass_radius: Vec<f32>,
    /// The source of the project it was cooked from, for a map no file of the install holds.
    pub(crate) own: Option<String>,
}

/// The node of the grass list `list`: its box, drawn within its distance of the box's centre grown by half the box's diagonal.
fn grass_node(list: &crate::grass::GrassList) -> Node {
    let radius = (list.max - list.min).length() / 2.0;
    Node {
        position: (list.min + list.max) / 2.0,
        extent: Extent::Box(list.min, list.max),
        lod_dist: list.lod_dist.max(0.0) + radius,
        child_lod_dist: 0.0,
        parent: None,
        instance: None,
        level: Level::OrphanHd,
        kind: Kind::Grass,
        category: Category::Other,
        radius,
        num_children: 0,
        batch: false,
    }
}

/// The radius of the sphere about a model's own origin that holds its box from `min` to `max`.
// ⚠ An instance of a list states its sphere about where it stands, and a tuft stands on its origin: half the box's diagonal leaves its top outside.
fn reach((min, max): (glam::Vec3, glam::Vec3)) -> f32 {
    min.abs().max(max.abs()).length()
}

/// Keeps the grass lists of `beside` that a model draws, and answers the radius about the model of each kept.
// ⚠ A grass list whose archetype no model draws is counted with the lists not laid out, and is no node.
fn grass_drawn(world: &world_index::WorldIndex, beside: &mut Beside) -> Vec<f32> {
    let stated = beside.grass.len();
    let draws = |list: &crate::grass::GrassList| {
        let what = read::what_of(world, list.archetype, false);
        matches!(what, What::Model(_)) && list.archetype != 0
    };
    beside.grass.retain(draws);
    beside.lists += (stated - beside.grass.len()) as u32;
    let radius = |list: &crate::grass::GrassList| {
        let span = world.archetype(list.archetype).and_then(|a| a.span);
        span.map_or(0.0, reach)
    };
    beside.grass.iter().map(radius).collect()
}

impl Body {
    /// `read` as a body, each parent's key turned by `key_of` from the reader's to the forest's.
    fn of(mut read: ReadMap, beside: Beside, key_of: impl Fn(u64) -> Option<u64>) -> Self {
        let bytes = read.bytes() + beside.bytes();
        for node in &mut read.nodes {
            let Some(parent) = node.parent else { continue };
            node.parent = key_of(parent.map).map(|map| ParentRef { map, ..parent });
            if node.parent.is_none() {
                // What stood under an instance stands alone with its parent.
                node.instance = None;
                read.links_lost += 1;
            }
        }
        let interiors = (read.interiors.iter())
            .filter_map(|at| {
                Some(InteriorPlaced {
                    node: *at,
                    interior: u64::from(read.placed.get(*at as usize)?.archetype),
                })
            })
            .collect();
        let mut nodes = read.nodes;
        nodes.extend(beside.grass.iter().map(grass_node));
        Self {
            nodes,
            placed: read.placed,
            interiors,
            unleveled: read.unleveled,
            links_lost: read.links_lost,
            bytes,
            grass_radius: vec![0.0; beside.grass.len()],
            beside,
            placed_by: None,
            own: None,
        }
    }

    /// The source of a project the body was cooked from, where it is a map of a project's own and no file of the install.
    pub fn own(&self) -> Option<&str> {
        self.own.as_deref()
    }

    /// What node `at` places.
    pub fn placed(&self, at: u32) -> Option<&Placed> {
        self.placed.get(at as usize)
    }
}

/// What draws an entity that is `what`, named `archetype`.
fn draws_of(what: &What, archetype: u32) -> Draws {
    match what {
        What::Model(_) => Draws::Model(AssetKey(u64::from(archetype))),
        What::Box(_) => Draws::StandIn,
        What::Interior | What::Nothing => Draws::Nothing,
    }
}

impl Body {
    /// The grass lists it lays out, in the order of their nodes, and the number of the node of the first: a list's instances are laid under that node.
    pub fn grass(&self) -> (u32, &[crate::grass::GrassList]) {
        (self.placed.len() as u32, &self.beside.grass)
    }

    /// `body` where it is a body of GTA V's.
    pub fn of_gta5(body: &dyn MapBody) -> Option<&Self> {
        let body: &dyn Any = body;
        body.downcast_ref::<Self>()
    }
}

impl MapBody for Body {
    fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    // A time archetype outside its hours draws nothing for the while, is not waited for and holds nothing back.
    fn draws(&self, at: &Moment, out: &mut Vec<Draws>) {
        let (placed, hour) = (self.placed.iter(), at.hour_of_day());
        out.extend(placed.map(|placed| draws_of(&placed.what_at(hour), placed.archetype)));
        // A grass list the body holds is one whose archetype a model draws.
        let grass = self.beside.grass.iter();
        out.extend(grass.map(|list| Draws::Model(AssetKey(u64::from(list.archetype)))));
    }

    fn lights(&self) -> &[Light] {
        &self.beside.lights
    }

    fn occluders(&self) -> &Occluders {
        &self.beside.occluders
    }

    fn unlaid_lists(&self) -> u32 {
        self.beside.lists
    }

    fn interiors(&self) -> &[InteriorPlaced] {
        &self.interiors
    }

    fn lay(&self, drawn: &Drawn<'_>, _at: &Moment, out: &mut Instances) {
        for draw in drawn.nodes {
            let at = draw.node.1 as usize;
            let (Some(placed), Some(node)) = (self.placed.get(at), self.nodes.get(at)) else {
                continue;
            };
            let (model, boxed) = match placed.what {
                What::Model(_) => (AssetKey(u64::from(placed.archetype)), 0),
                What::Box(NoModel::Unnamed) => (BOX, BOXED_UNNAMED),
                What::Box(NoModel::Undeclared) => (BOX, BOXED_UNDECLARED),
                What::Interior | What::Nothing => continue,
            };
            let m = &placed.to_world.matrix3;
            let t = placed.to_world.translation;
            // ⚠ A box has no archetype to state a span, so its node's radius is 0: its sphere is
            // the one about the cube of side 1 as the entity places it, half the cube's diagonal.
            let radius = match boxed {
                0 => node.radius.max(0.0),
                _ => {
                    let squared = m.x_axis.length_squared()
                        + m.y_axis.length_squared()
                        + m.z_axis.length_squared();
                    squared.sqrt() / 2.0
                }
            };
            out.push(Instance {
                node: draw.node,
                model,
                rows: [
                    [m.x_axis.x, m.y_axis.x, m.z_axis.x, t.x],
                    [m.x_axis.y, m.y_axis.y, m.z_axis.y, t.y],
                    [m.x_axis.z, m.y_axis.z, m.z_axis.z, t.z],
                ],
                sphere: [t.x, t.y, t.z, radius],
                fade: signed_fade(draw.fade, draw.yields),
                words: &[placed.archetype, node.level as u32 | boxed, placed.drawn],
            });
        }
        for list in drawn.lists {
            let Some(at) = (list.node.1 as usize).checked_sub(self.placed.len()) else {
                continue;
            };
            let (Some(grass), Some(radius)) =
                (self.beside.grass.get(at), self.grass_radius.get(at))
            else {
                continue;
            };
            let skipped = skipped_of(drawn, list);
            let fade = signed_fade(list.fade, list.yields);
            for (instance, packed) in (0u32..).zip(&grass.instances) {
                if skipped.contains(&instance) {
                    continue;
                }
                let (t, scale) = grass.placed(packed);
                out.push_tinted(
                    Instance {
                        node: list.node,
                        model: AssetKey(u64::from(grass.archetype)),
                        rows: [
                            [scale, 0.0, 0.0, t.x],
                            [0.0, scale, 0.0, t.y],
                            [0.0, 0.0, scale, t.z],
                        ],
                        sphere: [t.x, t.y, t.z, radius * scale.abs()],
                        fade,
                        words: &[grass.archetype, Level::OrphanHd as u32, GRASS_DRAWN],
                    },
                    crate::grass::tint(packed.colour),
                );
            }
        }
    }

    fn bytes(&self) -> u64 {
        self.bytes
    }
}

fn unread(what: &str, why: impl std::fmt::Display) -> WorldError {
    WorldError::Unread {
        what: what.to_owned(),
        why: why.to_string(),
    }
}

impl MapReader for Gta5World {
    fn read(
        &self,
        index: &Index,
        map: MapId,
        _worker: &mut Worker,
    ) -> Result<Arc<dyn MapBody>, WorldError> {
        let (_, of) = map_of(index, map)?;
        let root = (self.tree_of(of)).map_err(|why| unread(&of.logical, why))?;
        self.body_of(index, map, &root)
    }

    fn interior(
        &self,
        index: &Index,
        map: MapId,
        body: &dyn MapBody,
        placed: &InteriorPlaced,
        _worker: &mut Worker,
    ) -> Result<Arc<dyn MapBody>, WorldError> {
        let body: &dyn Any = body;
        let placing = body.downcast_ref::<Body>();
        if let Some(source) = placing.and_then(Body::own) {
            let what = format!("the interior entity {} of {source} places", placed.node);
            return Err(unread(
                &what,
                "an interior placed by a map of the project's own is not drawn yet",
            ));
        }
        let (linked, of) = map_of(index, map)?;
        let what = format!("the interior entity {} of {} places", placed.node, of.name);
        let body =
            placing.ok_or_else(|| unread(&what, "the body that places it is another title's"))?;
        let at = placed.node as usize;
        let (Some(instance), Some(node)) = (body.placed.get(at), body.nodes.get(at)) else {
            return Err(unread(&what, "the body holds no such entity"));
        };
        // ⚠ As far as the instance itself draws under a view that scales no distance: an entity
        // of the interior whose archetype no type file declares draws that far, however the
        // camera that brought the interior in was set.
        let view = self.policy.view(
            glam::Vec3::ZERO,
            glam::Vec3::ZERO,
            std::f32::consts::FRAC_PI_4,
        );
        let reach = node.scaled(node.lod_dist, &view) + view.fade[node.level as usize];
        let read = read::interior(
            &linked.world,
            &self.source,
            instance.archetype,
            (of.hash, placed.node),
            (&instance.to_world, reach),
        )
        .map_err(|why| unread(&what, why))?;
        let (theirs, ours) = (
            world_forest::interior_key(of.hash, placed.node),
            interior_key(map, placed.node),
        );
        let key_of = |key: u64| match key {
            key if key == theirs => Some(ours),
            key if key == u64::from(of.hash) => Some(map.key()),
            _ => None,
        };
        Ok(Arc::new(Body {
            placed_by: Some(instance.guid),
            ..Body::of(read, Beside::default(), key_of)
        }))
    }
}

impl Gta5World {
    /// The body of `map` as the map file `bytes` states it, in place of the file the install holds: what an edit made of the map.
    pub fn body_from(
        &self,
        index: &Index,
        map: MapId,
        bytes: &[u8],
    ) -> Result<Arc<dyn MapBody>, WorldError> {
        let (_, of) = map_of(index, map)?;
        let root = world_index::parse(bytes).ok_or_else(|| unread(&of.logical, Unread::NotAMap))?;
        self.body_of(index, map, &root)
    }

    /// The row and the body of a map no file of the install holds: the map file `bytes` that the source `source` of a project cooks to, named by the hash `name`, under the id `id` past the index's last row.
    // ⚠ A map that places nothing states no box, so it is not wanted and nothing of it stands in the forest.
    pub fn own_body(
        &self,
        index: &Index,
        id: MapId,
        (source, name): (&str, u32),
        bytes: &[u8],
    ) -> Result<(OwnMap, Arc<dyn MapBody>), WorldError> {
        let linked = linked(index)?;
        let refused = |why: Unread| unread(source, why);
        let root = world_index::parse(bytes).ok_or_else(|| refused(Unread::NotAMap))?;
        let data = MapData::new(&root).ok_or_else(|| refused(Unread::NotAMap))?;
        let of = Map {
            name: source.to_owned(),
            hash: name,
            logical: source.to_owned(),
            archive: usize::MAX,
            read: true,
            parent: data.parent(),
            flags: data.flags(),
            content_flags: data.content_flags(),
            entities: data.stored_entities_extents(),
            streaming: data.stored_streaming_extents(),
            interiors: Vec::new(),
            placed: Vec::new(),
        };
        let read = read::entities_of(&linked.world, &of, &data).map_err(refused)?;
        let parent = linked
            .world
            .parent_of(&of)
            .filter(|parent| parent.hash != name);
        let row = OwnMap {
            id,
            name: u64::from(name),
            label: source.to_owned(),
            boxes: world_forest::map_box(&of).filter(|_| !read.nodes.is_empty()),
            parents: (parent
                .and_then(|parent| linked.row_of(parent.hash))
                .into_iter())
            .collect(),
            gate: Gate::Always,
        };
        let mut beside = beside(&data, None);
        let grass_radius = grass_drawn(&linked.world, &mut beside);
        let key_of = |key: u64| match u32::try_from(key).ok()? {
            hash if hash == name => Some(id.key()),
            hash => Some(linked.row_of(hash)?.key()),
        };
        let body = Body {
            own: Some(source.to_owned()),
            grass_radius,
            ..Body::of(read, beside, key_of)
        };
        Ok((row, Arc::new(body)))
    }

    /// The body of `map` whose file is the value tree `root`.
    fn body_of(
        &self,
        index: &Index,
        map: MapId,
        root: &or_io::meta::MetaInstance,
    ) -> Result<Arc<dyn MapBody>, WorldError> {
        let (linked, of) = map_of(index, map)?;
        let refused = |why: Unread| unread(&of.logical, why);
        let data = MapData::new(root).ok_or_else(|| refused(Unread::NotAMap))?;
        let read = read::entities_of(&linked.world, of, &data).map_err(refused)?;
        // ⚠ Only a map that states far lights has its parent read with it, for where they stand.
        let lit = data.lod_lights().is_some_and(|far| !far.is_empty());
        let parent = (linked.world.parent_of(of).filter(|_| lit))
            .filter(|parent| parent.hash != of.hash)
            .and_then(|parent| self.tree_of(parent).ok());
        let parent = parent.as_ref().and_then(MapData::new);
        let mut beside = beside(&data, parent.as_ref());
        let grass_radius = grass_drawn(&linked.world, &mut beside);
        // The reader names a map by the hash of its name, and the forest by its row.
        let key_of = |key: u64| {
            let hash = u32::try_from(key).ok()?;
            Some(linked.row_of(hash)?.key())
        };
        Ok(Arc::new(Body {
            grass_radius,
            ..Body::of(read, beside, key_of)
        }))
    }

    /// The file of `map` as its value tree, read from the archive that lists it.
    fn tree_of(&self, map: &Map) -> Result<or_io::meta::MetaInstance, Unread> {
        let bytes = (self.source.open(map.archive, &map.logical)).ok_or(Unread::Absent)?;
        world_index::parse(&bytes).ok_or(Unread::NotAMap)
    }
}

/// The index GTA V's link made of `index`, for a caller that names a map by its hash.
pub(crate) fn world_of(index: &Index) -> Result<&crate::WorldIndex, WorldError> {
    Ok(&linked(index)?.world)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grass::{tests::batch, GrassList};
    use glam::Vec3;
    use or_world::streaming::ListDraw;

    /// A body of one entity, which draws nothing, and after it one grass list, `list`, its model a sphere of 2 m.
    fn of_grass(list: GrassList) -> Body {
        let entity = Placed {
            archetype: 0,
            guid: 1,
            to_world: glam::Affine3A::IDENTITY,
            what: What::Nothing,
            hours: or_world::model::EVERY_HOUR,
            drawn: GRASS_DRAWN,
        };
        let stands = Node {
            extent: Extent::Point,
            kind: Kind::Props,
            ..grass_node(&list)
        };
        Body {
            nodes: vec![stands, grass_node(&list)],
            placed: vec![entity],
            interiors: Vec::new(),
            unleveled: 0,
            links_lost: 0,
            bytes: 0,
            beside: Beside {
                grass: vec![list],
                ..Beside::default()
            },
            placed_by: None,
            grass_radius: vec![2.0],
            own: None,
        }
    }

    #[test]
    fn a_grass_list_is_a_box_drawn_within_its_distance_and_lays_each_instance_it_states() {
        let stated = [
            ([0, 0, 0], [255, 255, 255], 0),
            ([65535, 65535, 65535], [255, 0, 0], 255),
            ([32768, 32768, 32768], [0, 0, 0], 51),
        ];
        let inst = batch("proc_grass", ([0.0, 0.0, 0.0], [60.0, 80.0, 0.0]), &stated);
        let list = GrassList::read(&inst).expect("the list reads");
        let body = of_grass(list.clone());
        // The list's node stands after the entities' nodes.
        let [_, node] = body.nodes() else {
            panic!("one entity and one list are two nodes");
        };
        // Its distance is the list's, from the middle of its box, grown by half the box's diagonal.
        assert_eq!(node.extent, Extent::Box(list.min, list.max));
        assert_eq!(node.position, Vec3::new(30.0, 40.0, 0.0));
        assert_eq!((node.lod_dist, node.kind), (80.0 + 50.0, Kind::Grass));
        let at = Moment::noon(0);
        let mut draws = Vec::new();
        body.draws(&at, &mut draws);
        let model = AssetKey(u64::from(or_io::string_hash(b"proc_grass")));
        assert_eq!(draws.len(), 2);
        assert_eq!(draws[1], Draws::Model(model));

        let lay = |lists: &[ListDraw], skipped: &[u32]| {
            let mut out = Instances::of_width(WORDS);
            let drawn = Drawn {
                key: 7,
                nodes: &[],
                lists,
                skipped,
            };
            body.lay(&drawn, &at, &mut out);
            out
        };
        // A selection that draws no list of it, as one made past its distance does, lays nothing.
        assert!(lay(&[], &[]).is_empty());
        let whole = ListDraw {
            node: (7, 1),
            fade: 0.5,
            yields: false,
            skipped: 0..0,
        };
        let out = lay(std::slice::from_ref(&whole), &[]);
        assert_eq!((out.len(), &out.models[..]), (stated.len(), &[model][..]));
        assert_eq!(out.position(0), Some(Vec3::ZERO));
        assert_eq!(out.position(1), Some(Vec3::new(60.0, 80.0, 0.0)));
        // Each at the scale and the colour its file states, and all at the list's fade.
        assert_eq!((out.rows[0][0][0], out.rows[1][2][2]), (0.5, 1.5));
        assert_eq!((out.sphere[0][3], out.sphere[1][3]), (1.0, 3.0));
        assert_eq!(out.tint, [[1.0; 3], [1.0, 0.0, 0.0], [0.0; 3]]);
        assert_eq!(out.fade, [0.5; 3]);
        assert_eq!(out.words.len(), stated.len() * WORDS);
        // An instance the selection leaves out of the list is not laid.
        let left_out = ListDraw {
            skipped: 0..1,
            ..whole
        };
        let out = lay(&[left_out], &[1]);
        assert_eq!(out.len(), 2);
        // The sphere of an instance is about where it stands, so it reaches the far corner of the model's box.
        let tuft = (Vec3::new(-0.3, -0.4, 0.0), Vec3::new(0.3, 0.4, 1.2));
        assert_eq!(reach(tuft), Vec3::new(0.3, 0.4, 1.2).length());
        assert!(reach(tuft) >= tuft.1.length() && reach(tuft) >= tuft.0.length());
        assert_eq!(
            reach((Vec3::splat(-2.0), Vec3::ZERO)),
            Vec3::splat(2.0).length()
        );
        let middle = out.position(1).expect("the third instance");
        assert!(
            middle.distance(Vec3::new(30.0, 40.0, 0.0)) < 1e-2,
            "{middle}"
        );
    }
}
