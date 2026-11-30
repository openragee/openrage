//! The files of the hand-built install that only a layer reads: a path region and a navmesh,
//! each with one or two items by the yard.

use std::mem::size_of;

use glam::Vec3;
use or_io::decl::{Element, File, Owned, Param, Plain, Raw};
use or_io::gta5::navmesh::CHUNK_BYTES;
use or_io::gta5::{
    AiSplitArray, CNavMesh, CNavMeshCompressedVertex, CNavMeshQuadTree, CNodeAddress, CPathNode,
    CPathNodeLink, CPathRegion, PgBasePageMap, SubArray, TAdjPoly, TNavMeshPoly, Vector3,
};
use or_world::kit::LayerAt;
use or_world_gta5::layers;

use crate::forest_fixture::Files;

/// Where every layer of the install is asked from: the yard, two metres over its floor.
pub const AT: Vec3 = Vec3::new(-5000.0, 0.0, 5.0);
/// The number of the path region whose cell holds the yard: cell 6 across and 16 up of a grid of 32.
pub const REGION: u16 = 6 + 16 * 32;
/// The two vehicle nodes of the region and its pedestrian node, in metres.
pub const NODES: [[f32; 3]; 3] = [
    [-5000.0, 0.0, 3.0],
    [-4990.0, 0.0, 3.0],
    [-5000.0, 8.0, 3.0],
];
/// The navmesh whose cell holds the yard, by its file's stem.
pub const NAVMESH: &str = "navmesh[20][120]";
/// The corner the navmesh's box starts at, and its size.
const NAV_BOX: ([f32; 3], [f32; 3]) = ([-5000.0, 0.0, 0.0], [150.0, 150.0, 10.0]);
/// The corners of the navmesh's one polygon, as fractions of its box out of 65,535.
const NAV_CORNERS: [[u16; 3]; 3] = [[0, 0, 19_660], [4_369, 0, 19_660], [0, 4_369, 19_660]];
/// A place for each layer a GTA V world states.
pub fn places() -> Vec<LayerAt> {
    let at = |kind: &or_world::layers::LayerKind| LayerAt {
        layer: kind.id,
        at: AT,
    };
    layers::kinds().iter().map(at).collect()
}

/// The path region of the yard: two vehicle nodes linked both ways, and a pedestrian node.
pub fn path_region_bytes() -> Vec<u8> {
    let node = |(index, [x, y, z]): (usize, &[f32; 3])| {
        let mut node = CPathNode {
            address: CNodeAddress {
                region: REGION,
                index: index as u16,
                ..Default::default()
            },
            coors_x: (x * layers::NODE_UNITS.0) as i16,
            coors_y: (y * layers::NODE_UNITS.0) as i16,
            as_integer1: u32::from((z * layers::NODE_UNITS.1) as i16 as u16) << 16,
            ..Default::default()
        };
        node.set_num_links(usize::from(index < 2))
            .expect("a link fits");
        node
    };
    let link = |to: u16| CPathNodeLink {
        other_node: CNodeAddress {
            region: REGION,
            index: to,
            ..Default::default()
        },
        ..Default::default()
    };
    CPathRegion {
        nodes: NODES.iter().enumerate().map(node).collect(),
        num_nodes_car_nodes: 2,
        num_nodes_ped_nodes: 1,
        links: vec![link(1), link(0)],
        ..Default::default()
    }
    .to_bytes()
    .expect("a path region")
}

/// `items` as a split array, every sub-array but the last full.
fn split<T: Owned + Clone>(items: Vec<T>) -> Option<Box<AiSplitArray<T>>>
where
    Raw<T>: Plain + Element + Param,
{
    let capacity = CHUNK_BYTES / size_of::<Raw<T>>();
    let sub = |chunk: &[T]| SubArray {
        elements: chunk.to_vec(),
        ..Default::default()
    };
    Some(Box::new(AiSplitArray {
        sub_arrays: items.chunks(capacity).map(sub).collect(),
        ..Default::default()
    }))
}

/// The navmesh of the yard: one triangle of 10 m sides, 3 m up, at the corner of its cell.
pub fn navmesh_bytes() -> Vec<u8> {
    let (min, size) = NAV_BOX;
    let vector = |[x, y, z]: [f32; 3]| Vector3 {
        x,
        y,
        z,
        ..Default::default()
    };
    let mut polygon = TNavMeshPoly::default();
    polygon.set_num_vertices(3).expect("three corners fit");
    CNavMesh {
        first_node: Some(Box::new(PgBasePageMap::default())),
        compressed_vertex_array: split(
            NAV_CORNERS
                .iter()
                .map(|data| CNavMeshCompressedVertex {
                    data: *data,
                    ..Default::default()
                })
                .collect(),
        ),
        vertex_index_array: split(vec![0u16, 1, 2]),
        adjacent_polys_array: split(vec![TAdjPoly::default(); 3]),
        polys_array: split(vec![polygon]),
        quad_tree: Some(Box::new(CNavMeshQuadTree {
            mins: vector(min),
            maxs: vector([min[0] + size[0], min[1] + size[1], min[2] + size[2]]),
            ..Default::default()
        })),
        ..Default::default()
    }
    .to_bytes()
    .expect("a navmesh")
}

/// The corners of the navmesh's polygon, in metres.
pub fn navmesh_corners() -> [Vec3; 3] {
    let (min, size) = NAV_BOX;
    NAV_CORNERS.map(|data| {
        Vec3::from(min) + Vec3::from(data.map(|q| f32::from(q) / 65535.0)) * Vec3::from(size)
    })
}

/// The files only a layer reads, each under the folder the game keeps its kind in.
pub fn files() -> Files {
    vec![
        (
            format!("levels/paths/nodes{REGION}.ynd"),
            path_region_bytes(),
        ),
        (format!("levels/navmeshes/{NAVMESH}.ynv"), navmesh_bytes()),
    ]
}
