//! What a layer keeps of each file it reads: the few numbers an item is drawn and picked by, and
//! not the file's value tree.

use std::mem::size_of;

use glam::{Mat3, Quat, Vec3};
use or_io::decl::File as _;
use or_io::gta5::{CNavMesh, CPathRegion, PhBoundAny, Vector3};
use or_world::collision::BoundCollider;
use or_world::layers::Shape;

use crate::collision::bound_collider;
use crate::world_index::{parse, Span};
use crate::MapData;

/// How many of a path node's stored units make a metre, across the ground and in height.
// ⚠ Nothing in a `.ynd` states either. The install suite of the layers holds the first to the
// cell each region's name states, and the second to the ground under the nodes it reads.
pub const NODE_UNITS: (f32, f32) = (4.0, 32.0);

/// What a file is read as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum FileKind {
    Map,
    Bound,
    Paths,
    Navmesh,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct CarRecord {
    pub position: Vec3,
    /// `orientX` and `orientY`.
    pub orient: (f32, f32),
    pub model: u32,
}

#[derive(Debug, Default)]
pub(super) struct MapRecords {
    /// Each box occluder as a box in the world.
    pub box_occluders: Vec<Shape>,
    /// The triangles of each occlude model, at its place in the file; `None` for one that does not read.
    pub occlude_models: Vec<Option<Vec<[Vec3; 3]>>>,
    pub car_generators: Vec<CarRecord>,
    /// Each modifier's name and box.
    pub time_cycle_modifiers: Vec<(u32, Span)>,
    pub distant_lights: Vec<Vec3>,
    /// `category` of the map's `DistantLODLightsSOA`.
    pub distant_category: u32,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct NodeRecord {
    pub at: Vec3,
    /// Its links, as a range of the region's.
    pub links: (u32, u32),
}

#[derive(Debug, Default)]
pub(super) struct PathRecords {
    pub nodes: Vec<NodeRecord>,
    /// How many of the nodes, from the first, are vehicle nodes.
    pub vehicle: usize,
    /// The node each link leads to, by region and index.
    pub links: Vec<(u16, u16)>,
}

#[derive(Debug, Default)]
pub(super) struct NavRecords {
    pub corners: Vec<Vec3>,
    /// Each polygon's corners, as a range of `corners`.
    pub polygons: Vec<(u32, u32)>,
    pub disabled: Vec<bool>,
}

/// What is kept of one file.
#[derive(Debug)]
pub(super) enum Held {
    Map(MapRecords),
    Bound(BoundCollider),
    Paths(PathRecords),
    Navmesh(NavRecords),
    /// Why the file did not read; kept so that it is opened once.
    Refused(String),
}

fn run_bytes<T>(run: &[T]) -> usize {
    std::mem::size_of_val(run)
}

impl Held {
    /// The bytes held in memory, which the cache's bound counts.
    pub fn bytes(&self) -> u64 {
        let bytes = match self {
            Held::Map(map) => {
                run_bytes(&map.box_occluders)
                    + run_bytes(&map.occlude_models)
                    + (map.occlude_models.iter().flatten())
                        .map(|triangles| run_bytes(triangles))
                        .sum::<usize>()
                    + run_bytes(&map.car_generators)
                    + run_bytes(&map.time_cycle_modifiers)
                    + run_bytes(&map.distant_lights)
            }
            Held::Bound(collider) => collider.size_in_bytes(),
            Held::Paths(paths) => run_bytes(&paths.nodes) + run_bytes(&paths.links),
            Held::Navmesh(mesh) => {
                run_bytes(&mesh.corners) + run_bytes(&mesh.polygons) + run_bytes(&mesh.disabled)
            }
            Held::Refused(why) => why.len(),
        };
        (size_of::<Self>() + bytes) as u64
    }
}

/// `bytes` read as a file of `kind`, or why it does not read as one.
pub(super) fn read(kind: FileKind, bytes: &[u8]) -> Result<Held, String> {
    match kind {
        FileKind::Map => map(bytes).map(Held::Map),
        FileKind::Bound => {
            let file = PhBoundAny::from_bytes(bytes).map_err(|e| e.to_string())?;
            let collider = bound_collider(&file).map_err(|e| e.to_string())?;
            Ok(Held::Bound(collider))
        }
        FileKind::Paths => paths(bytes).map(Held::Paths),
        FileKind::Navmesh => navmesh(bytes).map(Held::Navmesh),
    }
}

/// The box the rows `rows` take the cube of side 1 about the origin to, as a box in the world.
fn box_of(rows: &[[f32; 4]; 3]) -> Shape {
    let column = |at: usize| Vec3::new(rows[0][at], rows[1][at], rows[2][at]);
    let edges = [column(0), column(1), column(2)];
    let axis = |edge: Vec3, or: Vec3| edge.try_normalize().unwrap_or(or);
    let x = axis(edges[0], Vec3::X);
    let z = axis(edges[2], Vec3::Z);
    // A box of no width keeps a frame: its third axis stands across the other two.
    let y = axis(edges[1], z.cross(x));
    Shape::Box {
        centre: column(3),
        half: Vec3::new(edges[0].length(), edges[1].length(), edges[2].length()) * 0.5,
        turn: Quat::from_mat3(&Mat3::from_cols(x, y, z)).normalize(),
    }
}

fn map(bytes: &[u8]) -> Result<MapRecords, String> {
    let root = parse(bytes).ok_or("it does not read as metadata")?;
    let map = MapData::new(&root).ok_or("its root is no map")?;
    let car = |car: crate::CarGenerator<'_>| {
        Some(CarRecord {
            position: car.position()?,
            orient: car.orient(),
            model: car.car_model(),
        })
    };
    // ⚠ A mesh that reads names no point it lacks, so a corner is found.
    let triangles = |mesh: or_world::model::OccluderMesh| {
        let corner = |index: &u32| mesh.vertices[*index as usize];
        let (triangles, _) = mesh.indices.as_chunks::<3>();
        (triangles.iter())
            .map(|[a, b, c]| [corner(a), corner(b), corner(c)])
            .collect()
    };
    let distant = map.distant_lod_lights();
    Ok(MapRecords {
        box_occluders: (crate::beside::occluder_boxes(&map).iter())
            .map(|placed| box_of(&placed.rows))
            .collect(),
        occlude_models: (crate::beside::occlude_meshes(&map).into_iter())
            .map(|mesh| mesh.map(triangles))
            .collect(),
        car_generators: map.car_generators().filter_map(car).collect(),
        time_cycle_modifiers: (map.time_cycle_modifiers())
            .filter_map(|modifier| Some((modifier.name(), modifier.extents()?)))
            .collect(),
        distant_lights: (distant.iter())
            .flat_map(|lights| lights.iter())
            .map(|light| light.position)
            .collect(),
        distant_category: distant.map_or(0, |lights| lights.category()),
    })
}

fn paths(bytes: &[u8]) -> Result<PathRecords, String> {
    let region = CPathRegion::from_bytes(bytes).map_err(|e| e.to_string())?;
    let mut records = PathRecords {
        nodes: Vec::with_capacity(region.nodes.len()),
        vehicle: usize::try_from(region.num_nodes_car_nodes).unwrap_or(0),
        links: (region.links.iter())
            .map(|link| (link.other_node.region, link.other_node.index))
            .collect(),
    };
    let mut first = 0u32;
    for node in &region.nodes {
        let links = node.num_links() as u32;
        records.nodes.push(NodeRecord {
            at: Vec3::new(
                f32::from(node.coors_x) / NODE_UNITS.0,
                f32::from(node.coors_y) / NODE_UNITS.0,
                f32::from(node.coors_z()) / NODE_UNITS.1,
            ),
            links: (first, first + links),
        });
        first += links;
    }
    if first as usize != records.links.len() {
        return Err(format!(
            "its nodes count {first} links and it holds {}",
            records.links.len()
        ));
    }
    Ok(records)
}

fn vec3(v: &Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn navmesh(bytes: &[u8]) -> Result<NavRecords, String> {
    let mesh = CNavMesh::from_bytes(bytes).map_err(|e| e.to_string())?;
    let (Some(root), Some(polygons)) = (mesh.quad_tree.as_deref(), mesh.polys_array.as_deref())
    else {
        return Ok(NavRecords::default());
    };
    // A vertex is three sixteen-bit fractions of the box the quadtree's root states.
    let min = vec3(&root.mins);
    let size = vec3(&root.maxs) - min;
    let vertices: Vec<Vec3> = (mesh.compressed_vertex_array.as_deref())
        .map(|vertices| {
            let place = |v: &or_io::gta5::CNavMeshCompressedVertex| {
                min + Vec3::from(v.data.map(|q| f32::from(q) / 65535.0)) * size
            };
            vertices.iter().map(place).collect()
        })
        .unwrap_or_default();
    let indices: Vec<u16> = (mesh.vertex_index_array.as_deref())
        .map(|indices| indices.iter().copied().collect())
        .unwrap_or_default();
    let mut records = NavRecords {
        disabled: mesh.disabled_polygons(),
        ..Default::default()
    };
    let mut first = 0usize;
    for (polygon, stated) in polygons.iter().enumerate() {
        let count = stated.num_vertices();
        let run = indices.get(first..first + count).ok_or_else(|| {
            format!(
                "polygon {polygon} names corners past the mesh's {}",
                indices.len()
            )
        })?;
        first += count;
        let start = records.corners.len() as u32;
        for index in run {
            let vertex = vertices.get(usize::from(*index)).ok_or_else(|| {
                format!(
                    "polygon {polygon} names vertex {index} of {}",
                    vertices.len()
                )
            })?;
            records.corners.push(*vertex);
        }
        records.polygons.push((start, records.corners.len() as u32));
    }
    Ok(records)
}
