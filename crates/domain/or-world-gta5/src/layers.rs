//! The layers of a GTA V world: what its files state and a frame does not draw, by kind, within a
//! radius of a place, each item with the file that states it.
//!
//! ⚠ Only a file whose box meets the radius is opened. A map and a bound are found by the boxes
//! the world index holds; a path region and a navmesh by the cell their name states
//! ([`cell_of_path_region`], [`cell_of_navmesh`]). A file of a layer that neither places is named
//! among what did not read, and is not opened.
//!
//! ⚠ What a file gave is kept by the opened world under the file and the archive that lists it,
//! so a second question at the same place opens nothing. What is kept is bounded in bytes
//! ([`KEPT_BYTES`]): the file asked for longest ago is dropped first, and never a file of the
//! question being answered.

mod read;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::{Mat3, Quat, Vec3};
use or_world::aabb::Aabb;
use or_world::collision::Shape as Piece;
use or_world::contract::WorldError;
use or_world::layers::{
    Figure, Gathered, LayerAsk, LayerId, LayerKind, LayerPreset, LayersAnswer, Shape, Words,
};
use or_world::sentence;

use crate::archetype_assets::Via;
use crate::content_flags::content;
use crate::world_index::{self, BoundAt, Carrier, Map, Span, WorldIndex, WorldSource};

pub use read::NODE_UNITS;
use read::{FileKind, Held};

/// The static collision, a piece of a bound an item.
pub const COLLISION: LayerId = LayerId(1);
pub const ROAD_NODES: LayerId = LayerId(2);
pub const ROAD_LINKS: LayerId = LayerId(3);
pub const OCCLUDER_BOXES: LayerId = LayerId(4);
/// The occlude models, a triangle an item.
pub const OCCLUDE_MODELS: LayerId = LayerId(5);
pub const FAR_LIGHTS: LayerId = LayerId(6);
pub const PARKED_VEHICLES: LayerId = LayerId(7);
pub const TIME_CYCLE_ZONES: LayerId = LayerId(8);
pub const NAVMESH: LayerId = LayerId(10);
/// The streaming extents of the maps.
pub const MAP_BOXES: LayerId = LayerId(11);

/// The bytes an opened world keeps of what its layers' files gave.
pub const KEPT_BYTES: u64 = 256 << 20;

/// Half the length, the width and the height a parked vehicle's box is drawn with, in metres: its file states where it stands and which way it heads, and no size this reads.
const PARKED_HALF: Vec3 = Vec3::new(2.5, 1.0, 0.75);

/// The layers a GTA V world states.
pub fn kinds() -> Vec<LayerKind> {
    let kind = |id, word, label, figure, radius, most| LayerKind {
        id,
        word,
        label,
        figure,
        radius,
        most,
    };
    vec![
        kind(
            COLLISION,
            "collision",
            sentence!("Collision"),
            Figure::Polygon,
            40,
            60_000,
        ),
        kind(
            ROAD_NODES,
            "road-nodes",
            sentence!("Road nodes"),
            Figure::Point,
            300,
            20_000,
        ),
        kind(
            ROAD_LINKS,
            "road-links",
            sentence!("Road links"),
            Figure::Segment,
            300,
            40_000,
        ),
        kind(
            OCCLUDER_BOXES,
            "occluder-boxes",
            sentence!("Occluder boxes"),
            Figure::Box,
            300,
            5_000,
        ),
        kind(
            OCCLUDE_MODELS,
            "occlude-models",
            sentence!("Occlude models"),
            Figure::Polygon,
            300,
            50_000,
        ),
        kind(
            FAR_LIGHTS,
            "far-lights",
            sentence!("Far lights"),
            Figure::Point,
            1000,
            50_000,
        ),
        kind(
            PARKED_VEHICLES,
            "parked-vehicles",
            sentence!("Parked vehicles"),
            Figure::Box,
            150,
            5_000,
        ),
        kind(
            TIME_CYCLE_ZONES,
            "time-cycle-zones",
            sentence!("Time cycle zones"),
            Figure::Box,
            500,
            2_000,
        ),
        kind(
            NAVMESH,
            "navmesh",
            sentence!("Navmesh"),
            Figure::Polygon,
            75,
            60_000,
        ),
        kind(
            MAP_BOXES,
            "map-boxes",
            sentence!("Map boxes"),
            Figure::Box,
            300,
            2_000,
        ),
    ]
}

/// The sets of layers a GTA V world names after a task.
pub fn presets() -> Vec<LayerPreset> {
    vec![
        LayerPreset {
            id: 1,
            label: sentence!("Roads"),
            layers: vec![ROAD_NODES, ROAD_LINKS],
        },
        LayerPreset {
            id: 2,
            label: sentence!("Collision"),
            layers: vec![COLLISION],
        },
        LayerPreset {
            id: 3,
            label: sentence!("Occlusion and lights"),
            layers: vec![OCCLUDER_BOXES, OCCLUDE_MODELS, FAR_LIGHTS],
        },
    ]
}

/// The number a path region's file name states.
fn path_region_number(stem: &str) -> Option<u32> {
    let digits = stem.strip_prefix("nodes")?;
    let plain = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    digits.parse().ok().filter(|_| plain)
}

/// How many regions one set of the path grid has: the cells of the grid.
const PATH_REGIONS: u32 = PATH_CELLS * PATH_CELLS;
/// How many cells the path grid has each way.
const PATH_CELLS: u32 = 32;
/// The side of a cell of the path grid, in metres.
const PATH_CELL: f32 = 512.0;
/// Where the path grid begins on both axes, in metres.
const PATH_ORIGIN: f32 = -8192.0;

/// The cell of the path grid a region's file name states: `nodes<n>`, cell `r % 32` across and `r / 32` up, where `r` is `n % 1024`.
// ⚠ A naming rule, measured and stated by no file: the install suite of the layers counts the
// nodes of the regions it reads that lie in the cell their file's name gives.
pub fn cell_of_path_region(stem: &str) -> Option<Span> {
    let region = path_region_number(stem)? % PATH_REGIONS;
    let corner = |cell: u32| PATH_ORIGIN + PATH_CELL * cell as f32;
    let min = Vec3::new(
        corner(region % PATH_CELLS),
        corner(region / PATH_CELLS),
        f32::MIN,
    );
    Some((
        min,
        Vec3::new(min.x + PATH_CELL, min.y + PATH_CELL, f32::MAX),
    ))
}

/// Where the navmesh grid begins on both axes, in metres.
const NAV_ORIGIN: f32 = -6000.0;
/// How far one step of a navmesh's name moves its cell, in metres.
const NAV_STEP: f32 = 50.0;
/// The side of a navmesh's cell, in metres.
const NAV_CELL: f32 = 150.0;

/// The cell a navmesh's file name states: `navmesh[x][y]`, 150 metres wide from `-6000 + 50 x` and `-6000 + 50 y`.
// ⚠ A naming rule, measured as [`cell_of_path_region`] is: the install suite holds the corners of
// each navmesh it reads to the cell its name gives.
pub fn cell_of_navmesh(stem: &str) -> Option<Span> {
    let (x, y) = stem
        .strip_prefix("navmesh[")?
        .strip_suffix(']')?
        .split_once("][")?;
    let plain = |digits: &str| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    if !plain(x) || !plain(y) {
        return None;
    }
    let (x, y): (u16, u16) = (x.parse().ok()?, y.parse().ok()?);
    let corner = |cell: u16| NAV_ORIGIN + NAV_STEP * f32::from(cell);
    let min = Vec3::new(corner(x), corner(y), f32::MIN);
    Some((min, Vec3::new(min.x + NAV_CELL, min.y + NAV_CELL, f32::MAX)))
}

struct Slot {
    held: Arc<Held>,
    bytes: u64,
    /// The last question that asked for the file, by its number.
    used: u64,
}

/// A file of the mount that the world index does not list, and the box that places it.
struct SideFile {
    archive: usize,
    logical: String,
    span: Option<Span>,
}

/// The path regions and the navmeshes of a mount, listed once.
struct SideFiles {
    paths: Vec<SideFile>,
    navmeshes: Vec<SideFile>,
}

impl SideFiles {
    fn of(source: &dyn WorldSource) -> Self {
        let wanted = |leaf: &str, _: &str| leaf.ends_with(".ynd") || leaf.ends_with(".ynv");
        let mut side = SideFiles {
            paths: Vec::new(),
            navmeshes: Vec::new(),
        };
        for (leaf, archive, logical) in world_index::winning_files(source, &wanted) {
            let stem = leaf
                .rsplit_once('.')
                .map_or(leaf.as_str(), |(stem, _)| stem);
            let file = |span| SideFile {
                archive,
                logical: logical.clone(),
                span,
            };
            match leaf.ends_with(".ynd") {
                true => side.paths.push(file(cell_of_path_region(stem))),
                false => side.navmeshes.push(file(cell_of_navmesh(stem))),
            }
        }
        side
    }
}

/// What the files read for the layers gave, held by an opened world from one question to the next.
pub(crate) struct Kept {
    budget: u64,
    slots: HashMap<(usize, String), Slot>,
    bytes: u64,
    asked: u64,
    side: Option<SideFiles>,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            budget: KEPT_BYTES,
            slots: HashMap::new(),
            bytes: 0,
            asked: 0,
            side: None,
        }
    }
}

impl Kept {
    /// Drops the file asked for longest ago until the bound holds, and never one of the question being answered.
    fn shed(&mut self) {
        while self.bytes > self.budget {
            let oldest = (self.slots.iter())
                .filter(|(_, slot)| slot.used < self.asked)
                .min_by(|a, b| (a.1.used, &a.0 .1).cmp(&(b.1.used, &b.0 .1)))
                .map(|(key, _)| key.clone());
            let Some(key) = oldest else { break };
            if let Some(slot) = self.slots.remove(&key) {
                self.bytes -= slot.bytes;
            }
        }
    }
}

/// One question being answered.
struct Asking<'a> {
    world: &'a WorldIndex,
    source: &'a dyn WorldSource,
    kept: &'a mut Kept,
    answer: LayersAnswer,
    categories: Words,
    files: Words,
}

fn span_shape((min, max): Span) -> Shape {
    Shape::Box {
        centre: (min + max) * 0.5,
        half: (max - min) * 0.5,
        turn: Quat::IDENTITY,
    }
}

/// A piece of a bound as an item's shape: a triangle, a sphere and a box as themselves, and a capsule and a cylinder as the box about them.
fn piece_shape(piece: &Piece) -> Shape {
    let about = |centre: Vec3, along: Vec3, half_length: f32, radius: f32| {
        let x = along.try_normalize().unwrap_or(Vec3::Z);
        let y = x.any_orthonormal_vector();
        Shape::Box {
            centre,
            half: Vec3::new(half_length, radius, radius),
            turn: Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y))).normalize(),
        }
    };
    match *piece {
        Piece::Triangle { a, b, c } => Shape::Polygon(vec![a, b, c]),
        Piece::Sphere { centre, radius } => Shape::Sphere { centre, radius },
        Piece::Capsule { a, b, radius } => about(
            (a + b) * 0.5,
            b - a,
            (b - a).length() * 0.5 + radius,
            radius,
        ),
        Piece::Cylinder {
            centre,
            axis,
            half_length,
            radius,
        } => about(centre, axis, half_length, radius),
        Piece::Box(own) => Shape::Box {
            centre: own.centre,
            half: own.half,
            turn: Quat::from_mat3(&Mat3::from_cols(own.axes[0], own.axes[1], own.axes[2]))
                .normalize(),
        },
    }
}

/// What a map's content flags say it holds, as the category its box is coloured by.
fn map_category(map: &Map) -> &'static str {
    let has = |bit: u32| map.content_flags & bit != 0;
    if has(content::HD) {
        "HD"
    } else if has(content::LOD) {
        "LOD"
    } else if has(content::SLOD) || has(content::SLOD2_PLUS) {
        "SLOD"
    } else if has(content::OCCLUSION) {
        "occlusion"
    } else if has(content::LOD_LIGHTS) || has(content::DISTANT_LOD_LIGHTS) {
        "lights"
    } else {
        "other"
    }
}

impl Asking<'_> {
    /// What `logical` of root archive `archive` gave, kept or read now; `None` where it did not read.
    fn hold(&mut self, archive: usize, logical: &str, kind: FileKind) -> Option<Arc<Held>> {
        let key = (archive, logical.to_owned());
        let asked = self.kept.asked;
        let held = match self.kept.slots.get_mut(&key) {
            Some(slot) => {
                // A file asked twice by one question is counted once.
                if slot.used != asked {
                    self.answer.reused += 1;
                }
                slot.used = asked;
                Arc::clone(&slot.held)
            }
            None => {
                self.answer.opened.push(logical.to_owned());
                let read = match self.source.open(archive, logical) {
                    Some(bytes) => read::read(kind, &bytes),
                    None => Err("the archive that lists it gave no file".to_owned()),
                };
                let held = Arc::new(read.unwrap_or_else(|why| {
                    tracing::warn!(file = %logical, %why, "a file of a layer did not read");
                    Held::Refused(why)
                }));
                let bytes = held.bytes();
                self.kept.bytes += bytes;
                let slot = Slot {
                    held: Arc::clone(&held),
                    bytes,
                    used: asked,
                };
                self.kept.slots.insert(key, slot);
                held
            }
        };
        if let Held::Refused(why) = &*held {
            self.unread(logical, why);
            return None;
        }
        Some(held)
    }

    fn unread(&mut self, logical: &str, why: &str) {
        if !self.answer.unread.iter().any(|(named, _)| named == logical) {
            self.answer
                .unread
                .push((logical.to_owned(), why.to_owned()));
        }
    }

    /// The path regions and the navmeshes of the mount, listed at the first question that needs them.
    fn side(&mut self) -> &mut SideFiles {
        let source = self.source;
        self.kept.side.get_or_insert_with(|| SideFiles::of(source))
    }

    /// The files of `list` whose box comes within the radius; one with no box is named as not read.
    fn side_near(
        &mut self,
        list: fn(&SideFiles) -> &Vec<SideFile>,
        gathered: &Gathered,
    ) -> Vec<(usize, String)> {
        let mut near = Vec::new();
        let mut unplaced = Vec::new();
        for file in list(self.side()) {
            match file.span {
                Some((min, max)) if gathered.reaches_box(min, max) => {
                    near.push((file.archive, file.logical.clone()));
                }
                Some(_) => {}
                None => unplaced.push(file.logical.clone()),
            }
        }
        for logical in unplaced {
            self.unread(&logical, "nothing states where it is in the world");
        }
        near
    }

    fn gather(&mut self, layer: LayerId, gathered: &mut Gathered) {
        match layer {
            ROAD_NODES | ROAD_LINKS => self.roads(layer, gathered),
            NAVMESH => self.navmesh(gathered),
            COLLISION => self.collision(gathered),
            MAP_BOXES => self.map_boxes(gathered),
            _ => self.map_records(layer, gathered),
        }
    }

    fn roads(&mut self, layer: LayerId, gathered: &mut Gathered) {
        let near = self.side_near(|side| &side.paths, gathered);
        let mut regions: Vec<(u32, u32, Arc<Held>)> = Vec::new();
        for (archive, logical) in near {
            // A file is near by the cell its name states, so its name states a number.
            let leaf = logical.rsplit('/').next().unwrap_or(&logical);
            let stem = leaf.rsplit_once('.').map_or(leaf, |(stem, _)| stem);
            let Some(number) = path_region_number(&stem.to_ascii_lowercase()) else {
                continue;
            };
            if let Some(held) = self.hold(archive, &logical, FileKind::Paths) {
                regions.push((number, self.files.of(&logical), held));
            }
        }
        fn paths(held: &Held) -> Option<&read::PathRecords> {
            match held {
                Held::Paths(paths) => Some(paths),
                _ => None,
            }
        }
        // ⚠ A link names its far node by region, and two files may hold a region of one number,
        // one of each set: the far node is in the file of the set the link's own file is of.
        let by_number: HashMap<u32, usize> = (regions.iter().enumerate())
            .map(|(place, (number, _, _))| (*number, place))
            .collect();
        let vehicle = self.categories.of("vehicle");
        let pedestrian = self.categories.of("pedestrian");
        for (number, file, held) in &regions {
            let Some(region) = paths(held) else { continue };
            let set = number - number % PATH_REGIONS;
            for (place, node) in region.nodes.iter().enumerate() {
                let category = match place < region.vehicle {
                    true => vehicle,
                    false => pedestrian,
                };
                if layer == ROAD_NODES {
                    if gathered.reaches(node.at) {
                        let shape = Shape::Point {
                            at: node.at,
                            facing: None,
                        };
                        gathered.take(shape, category, *file, place as u32, None);
                    }
                    continue;
                }
                for link in node.links.0..node.links.1 {
                    let Some(&(far_region, far_index)) = region.links.get(link as usize) else {
                        continue;
                    };
                    let far = (by_number.get(&(set + u32::from(far_region))))
                        .and_then(|at| paths(&regions[*at].2))
                        .and_then(|far| far.nodes.get(usize::from(far_index)));
                    let Some(far) = far else {
                        // Counted where the link leaves from within the radius: its far end is in a region not read.
                        if gathered.reaches(node.at) {
                            gathered.lose();
                        }
                        continue;
                    };
                    let shape = Shape::Segment {
                        from: node.at,
                        to: far.at,
                    };
                    let nth = link - node.links.0;
                    gathered.take(shape, category, *file, place as u32, Some(nth));
                }
            }
        }
    }

    fn navmesh(&mut self, gathered: &mut Gathered) {
        let near = self.side_near(|side| &side.navmeshes, gathered);
        let open = self.categories.of("open");
        let disabled = self.categories.of("disabled");
        for (archive, logical) in near {
            let Some(held) = self.hold(archive, &logical, FileKind::Navmesh) else {
                continue;
            };
            let Held::Navmesh(mesh) = &*held else {
                continue;
            };
            let file = self.files.of(&logical);
            for (place, (from, to)) in mesh.polygons.iter().enumerate() {
                let corners = &mesh.corners[*from as usize..*to as usize];
                let category = match mesh.disabled.get(place).copied().unwrap_or(false) {
                    true => disabled,
                    false => open,
                };
                // Asked before the corners are copied: a mesh holds thousands of polygons out of reach.
                let (mut min, mut max) = (Vec3::MAX, Vec3::MIN);
                for corner in corners {
                    (min, max) = (min.min(*corner), max.max(*corner));
                }
                if corners.is_empty() || gathered.reaches_box(min, max) {
                    let shape = Shape::Polygon(corners.to_vec());
                    gathered.take(shape, category, file, place as u32, None);
                }
            }
        }
    }

    fn collision(&mut self, gathered: &mut Gathered) {
        if !gathered.asks() {
            return;
        }
        let (at, radius) = (gathered.at(), gathered.radius());
        let world = self.world;
        let of_an_interior = |found: &BoundAt<'_>| {
            let interior = |carrier: &Carrier| matches!(carrier.via, Via::ManifestInterior);
            !found.carriers.is_empty() && found.carriers.iter().all(interior)
        };
        // ⚠ A file that states no box is asked wherever a map that carries it streams, so that
        // one that does not read is named and not passed over.
        let by_box = world.bounds_near_column(at.x, at.y, radius);
        let boxless = world.boxless_bounds_near_column(at.x, at.y, radius);
        let mut wanted: Vec<(usize, &str)> = Vec::new();
        let mut listed: HashSet<&str> = HashSet::new();
        for found in by_box.iter().chain(&boxless) {
            // ⚠ An interior's file states its box about the interior, so it is in the world only
            // by the interior's placement, which nothing here applies: it is not opened.
            let near = found
                .bound
                .span
                .is_none_or(|(min, max)| gathered.reaches_box(min, max));
            if near && !of_an_interior(found) && listed.insert(&found.bound.logical) {
                wanted.push((found.bound.archive, &found.bound.logical));
            }
        }
        let reach = Aabb {
            min: at - Vec3::splat(radius),
            max: at + Vec3::splat(radius),
        };
        for (archive, logical) in wanted {
            let Some(held) = self.hold(archive, logical, FileKind::Bound) else {
                continue;
            };
            let Held::Bound(collider) = &*held else {
                continue;
            };
            let file = self.files.of(logical);
            // A file of static map collision is in world space, so a piece is where it states.
            for (part, material, piece) in collider.pieces_reaching(&reach) {
                let category = match material {
                    // The low byte of the word is the material's type.
                    Some(id) => (self.categories).of(&format!("material {}", id as u8)),
                    None => self.categories.of("no material"),
                };
                gathered.take(piece_shape(&piece), category, file, part.leaf, part.polygon);
            }
        }
    }

    /// The maps whose streaming extents come within the radius and that `takes` keeps.
    fn maps_near(&self, gathered: &Gathered, takes: impl Fn(&Map) -> bool) -> Vec<&'_ Map> {
        if !gathered.asks() {
            return Vec::new();
        }
        let (at, world) = (gathered.at(), self.world);
        let near = world.maps_near_column(at.x, at.y, gathered.radius());
        let within = |map: &&Map| {
            map.streaming
                .is_some_and(|(min, max)| gathered.reaches_box(min, max))
        };
        near.into_iter()
            .filter(within)
            .filter(|map| takes(map))
            .collect()
    }

    fn map_boxes(&mut self, gathered: &mut Gathered) {
        let near: Vec<(String, Span, &'static str)> = (self.maps_near(gathered, |_| true))
            .into_iter()
            .filter_map(|map| Some((map.logical.clone(), map.streaming?, map_category(map))))
            .collect();
        for (logical, span, category) in near {
            let (file, category) = (self.files.of(&logical), self.categories.of(category));
            gathered.take(span_shape(span), category, file, 0, None);
        }
    }

    fn map_records(&mut self, layer: LayerId, gathered: &mut Gathered) {
        // ⚠ A map's content flags say whether it holds occluders or far lights, and no other map
        // is opened for those; the install suite counts the maps near its places that hold either
        // and do not state the flag. A parked vehicle and a time cycle modifier are looked for in
        // every map near.
        let takes = |map: &Map| match layer {
            OCCLUDER_BOXES | OCCLUDE_MODELS => map.content_flags & content::OCCLUSION != 0,
            FAR_LIGHTS => map.content_flags & content::DISTANT_LOD_LIGHTS != 0,
            _ => true,
        };
        let near: Vec<(usize, String)> = (self.maps_near(gathered, |map| map.read && takes(map)))
            .into_iter()
            .map(|map| (map.archive, map.logical.clone()))
            .collect();
        for (archive, logical) in near {
            let Some(held) = self.hold(archive, &logical, FileKind::Map) else {
                continue;
            };
            let Held::Map(map) = &*held else { continue };
            let file = self.files.of(&logical);
            match layer {
                OCCLUDER_BOXES => {
                    let category = self.categories.of("box occluder");
                    for (place, occluder) in map.box_occluders.iter().enumerate() {
                        gathered.take(occluder.clone(), category, file, place as u32, None);
                    }
                }
                OCCLUDE_MODELS => {
                    let category = self.categories.of("occlude model");
                    for (place, triangles) in map.occlude_models.iter().enumerate() {
                        let Some(triangles) = triangles else {
                            gathered.lose();
                            continue;
                        };
                        for (nth, corners) in triangles.iter().enumerate() {
                            let (mut min, mut max) = (Vec3::MAX, Vec3::MIN);
                            for corner in corners {
                                (min, max) = (min.min(*corner), max.max(*corner));
                            }
                            if gathered.reaches_box(min, max) {
                                let shape = Shape::Polygon(corners.to_vec());
                                let nth = Some(nth as u32);
                                gathered.take(shape, category, file, place as u32, nth);
                            }
                        }
                    }
                }
                PARKED_VEHICLES => {
                    for (place, car) in map.car_generators.iter().enumerate() {
                        if !gathered.reaches(car.position) {
                            continue;
                        }
                        let category = match car.model {
                            0 => self.categories.of("any model"),
                            model => self.categories.of(&format!("{model:#010x}")),
                        };
                        // Its length runs the way the two numbers of its heading point.
                        let shape = Shape::Box {
                            centre: car.position,
                            half: PARKED_HALF,
                            turn: Quat::from_rotation_z(car.orient.1.atan2(car.orient.0)),
                        };
                        gathered.take(shape, category, file, place as u32, None);
                    }
                }
                TIME_CYCLE_ZONES => {
                    for (place, (name, span)) in map.time_cycle_modifiers.iter().enumerate() {
                        let category = self.categories.of(&format!("{name:#010x}"));
                        gathered.take(span_shape(*span), category, file, place as u32, None);
                    }
                }
                FAR_LIGHTS => {
                    let category = format!("category {}", map.distant_category);
                    let category = self.categories.of(&category);
                    for (place, light) in map.distant_lights.iter().enumerate() {
                        if gathered.reaches(*light) {
                            let shape = Shape::Point {
                                at: *light,
                                facing: None,
                            };
                            gathered.take(shape, category, file, place as u32, None);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// What there is of each layer of `asks` within its radius of `at`, over what `kept` holds of the mount's files.
pub(crate) fn ask(
    world: &WorldIndex,
    source: &dyn WorldSource,
    kept: &mut Kept,
    at: Vec3,
    asks: &[LayerAsk],
) -> Result<LayersAnswer, WorldError> {
    let kinds = kinds();
    let kind_of = |layer: LayerId| kinds.iter().find(|kind| kind.id == layer);
    if asks.iter().any(|ask| kind_of(ask.layer).is_none()) {
        return Err(WorldError::Lacks("such layer"));
    }
    kept.asked += 1;
    let mut asking = Asking {
        world,
        source,
        kept,
        answer: LayersAnswer::default(),
        categories: Words::default(),
        files: Words::default(),
    };
    for ask in asks {
        let most = kind_of(ask.layer).map_or(0, |kind| kind.most);
        let most = ask.most.map_or(most, |fewer| fewer.min(most));
        let mut gathered = Gathered::about(at, ask.radius);
        if gathered.asks() {
            asking.gather(ask.layer, &mut gathered);
        }
        asking.answer.layers.push(gathered.cut(ask.layer, most));
    }
    let Asking {
        mut answer,
        categories,
        files,
        kept,
        ..
    } = asking;
    kept.shed();
    answer.categories = categories.into_list();
    answer.files = files.into_list();
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_region_and_a_navmesh_state_their_cell_in_their_name() {
        // Region 67 is cell 3 across and 2 up, which no reading that takes one for the other gives.
        let (across, up) = (3u32, 2u32);
        let (min, max) = cell_of_path_region(&format!("nodes{}", across + up * PATH_CELLS))
            .expect("a region named for a cell");
        assert_eq!(
            (min.x, min.y),
            (
                PATH_ORIGIN + across as f32 * PATH_CELL,
                PATH_ORIGIN + up as f32 * PATH_CELL
            )
        );
        assert_eq!((max.x - min.x, max.y - min.y), (PATH_CELL, PATH_CELL));
        // A cell holds every height, and the region of that number in the second set is the same cell.
        assert!(min.z < -1e30 && max.z > 1e30);
        let second = format!("nodes{}", across + up * PATH_CELLS + PATH_REGIONS);
        assert_eq!(cell_of_path_region(&second), Some((min, max)));
        for stem in ["nodes", "nodes-1", "nodes+3", "nodes3x", "node3", "3"] {
            assert_eq!(cell_of_path_region(stem), None, "{stem}");
        }
        let (min, max) = cell_of_navmesh("navmesh[4][7]").expect("a navmesh named for a cell");
        assert_eq!(
            (min.x, min.y),
            (NAV_ORIGIN + 4.0 * NAV_STEP, NAV_ORIGIN + 7.0 * NAV_STEP)
        );
        assert_eq!((max.x - min.x, max.y - min.y), (NAV_CELL, NAV_CELL));
        for stem in [
            "navmesh[4]",
            "navmesh[4][7",
            "navmesh[a][7]",
            "navmesh[+4][7]",
        ] {
            assert_eq!(cell_of_navmesh(stem), None, "{stem}");
        }
    }

    #[test]
    fn what_is_kept_is_shed_oldest_first_down_to_its_bound_and_never_of_the_question_in_hand() {
        let slot = |used: u64| Slot {
            held: Arc::new(Held::Refused(String::new())),
            bytes: 100,
            used,
        };
        let mut kept = Kept {
            budget: 250,
            ..Kept::default()
        };
        for (place, used) in [1u64, 3, 2, 4].into_iter().enumerate() {
            kept.slots.insert((0, format!("file{place}")), slot(used));
            kept.bytes += 100;
        }
        kept.asked = 4;
        kept.shed();
        let mut left: Vec<&str> = kept.slots.keys().map(|(_, name)| name.as_str()).collect();
        left.sort_unstable();
        assert_eq!(left, ["file1", "file3"], "the two asked for longest ago go");
        assert_eq!(kept.bytes, 200);
        // Everything held is of the question in hand: nothing goes, though the bound is passed.
        kept.budget = 50;
        for slot in kept.slots.values_mut() {
            slot.used = 4;
        }
        kept.shed();
        assert_eq!(kept.slots.len(), 2);
    }

    #[test]
    fn a_piece_of_a_bound_is_drawn_as_itself_or_as_the_box_about_it() {
        let capsule = piece_shape(&Piece::Capsule {
            a: Vec3::new(0.0, 0.0, 0.0),
            b: Vec3::new(0.0, 4.0, 0.0),
            radius: 1.0,
        });
        let Shape::Box { centre, half, turn } = capsule else {
            panic!("a capsule is drawn as a box");
        };
        assert_eq!(centre, Vec3::new(0.0, 2.0, 0.0));
        assert_eq!(half, Vec3::new(3.0, 1.0, 1.0));
        assert!(
            (turn * Vec3::X - Vec3::Y).length() < 1e-5,
            "its length runs along its axis"
        );
        let triangle = piece_shape(&Piece::Triangle {
            a: Vec3::ZERO,
            b: Vec3::X,
            c: Vec3::Y,
        });
        assert_eq!(triangle, Shape::Polygon(vec![Vec3::ZERO, Vec3::X, Vec3::Y]));
    }
}
