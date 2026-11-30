//! A `.ynv` authored as a plain Rust value, with invented content: triangles
//! over three vertices and a quadtree of two leaves, reopened, edited so each
//! figure the mesh derives would go stale, and saved. Needs no game file.

use std::mem::size_of;

use or_io::decl::{Element, File, Param, Plain, Raw};
use or_io::gta5::navmesh::{PolygonError, CHUNK_BYTES, NO_NEIGHBOUR};
use or_io::gta5::*;

/// `items` as a split array, every sub-array but the last full.
fn split<T: Owned + Clone>(items: Vec<T>) -> Option<Box<AiSplitArray<T>>>
where
    Raw<T>: Plain + Element + Param,
{
    let capacity = CHUNK_BYTES / size_of::<Raw<T>>();
    Some(Box::new(AiSplitArray {
        sub_arrays: items
            .chunks(capacity)
            .map(|c| SubArray {
                elements: c.to_vec(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }))
}

fn polygon(corners: usize) -> TNavMeshPoly {
    let mut p = TNavMeshPoly::default();
    p.set_num_vertices(corners).unwrap();
    p
}

fn leaf(cover_points: usize) -> Option<Box<CNavMeshQuadTree>> {
    Some(Box::new(CNavMeshQuadTree {
        leaf_data: Some(Box::new(TNavMeshQuadTreeLeafData {
            polys: vec![0],
            cover_points: vec![CNavMeshCoverPoint::default(); cover_points],
            ..Default::default()
        })),
        ..Default::default()
    }))
}

/// Gives `mesh` one index and one edge per corner its polygons have.
fn close(mesh: &mut CNavMesh) {
    let corners: usize = mesh
        .polys_array
        .as_deref()
        .map_or(0, |l| l.iter().map(TNavMeshPoly::num_vertices).sum());
    mesh.vertex_index_array = split((0..corners).map(|i| (i % 3) as u16).collect());
    mesh.adjacent_polys_array = split(vec![TAdjPoly::default(); corners]);
}

/// `polygons` triangles over three vertices, and a quadtree of two leaves.
fn authored(polygons: usize) -> CNavMesh {
    let mut mesh = CNavMesh {
        first_node: Some(Box::new(PgBasePageMap::default())),
        compressed_vertex_array: split(vec![CNavMeshCompressedVertex::default(); 3]),
        polys_array: split(vec![polygon(3); polygons]),
        quad_tree: Some(Box::new(CNavMeshQuadTree {
            children: [leaf(2), leaf(1), None, None],
            ..Default::default()
        })),
        ..Default::default()
    };
    close(&mut mesh);
    mesh
}

const CELL: u32 = 7;
const NEXT: u32 = 8;

/// `polygons` triangles in a strip, in cell `CELL`: corner 0 of polygon i leads to i + 1 and corner 1
/// to i - 1, both through slot 0, which names the cell itself; polygon 0's corner 2 leads to polygon 5
/// of `NEXT` through slot 1 when `next` lists it, and every other edge leads nowhere.
fn strip(polygons: usize, next: bool) -> CNavMesh {
    let mut mesh = authored(polygons);
    mesh.index_of_mesh = CELL;
    mesh.adjacent_meshes.navmesh_indices[0] = CELL;
    if next {
        mesh.adjacent_meshes.navmesh_indices[1] = NEXT;
    }
    let to = |slot, polygon| TAdjPoly::leading_to(slot, polygon).unwrap();
    let nowhere = to(1, NO_NEIGHBOUR);
    let mut edges = Vec::new();
    for i in 0..polygons {
        edges.push(if i + 1 < polygons {
            to(0, i + 1)
        } else {
            nowhere.clone()
        });
        edges.push(if i > 0 { to(0, i - 1) } else { nowhere.clone() });
        edges.push(if i == 0 && next {
            to(1, 5)
        } else {
            nowhere.clone()
        });
    }
    mesh.adjacent_polys_array = split(edges);
    let tree = mesh.quad_tree.as_deref_mut().unwrap();
    for leaf in tree.children.iter_mut().flatten() {
        leaf.leaf_data.as_deref_mut().unwrap().polys = (0..polygons as u16).collect();
    }
    mesh
}

/// A mesh as a file holds it: saved, and opened again.
fn reopen(mesh: CNavMesh) -> CNavMesh {
    CNavMesh::from_bytes(&mesh.to_bytes().unwrap()).unwrap()
}

/// Every edge of `mesh`, one per corner, as the slot and the polygon it leads to.
fn leads(mesh: &CNavMesh) -> Vec<Option<(usize, usize)>> {
    let edges = mesh.adjacent_polys_array.as_deref().unwrap();
    edges.iter().map(TAdjPoly::neighbour).collect()
}

fn polygons_of(mesh: &CNavMesh) -> usize {
    mesh.polys_array.as_deref().map_or(0, |l| l.len())
}

fn leaf_polys(mesh: &CNavMesh) -> Vec<Vec<u16>> {
    let tree = mesh.quad_tree.as_deref().unwrap();
    let leaves = tree.children.iter().flatten();
    leaves
        .map(|l| l.leaf_data.as_deref().unwrap().polys.clone())
        .collect()
}

/// Gives polygons `at` one special link each, a single link from the first to the second.
fn link(mesh: &mut CNavMesh, at: [usize; 2]) {
    mesh.special_links = vec![CSpecialLinkInfo {
        original_link_from_poly: at[0] as u16,
        link_from_poly: at[0] as u16,
        original_link_to_poly: at[1] as u16,
        link_to_poly: at[1] as u16,
        ..Default::default()
    }];
    let polys = mesh.polys_array.as_deref_mut().unwrap();
    for polygon in at {
        polys.sub_arrays[0].elements[polygon]
            .set_num_special_links(1)
            .unwrap();
    }
    mesh.special_links_indices = vec![0, 0];
}

#[test]
fn a_disabled_polygon_saves_and_reopens_disabled() {
    let mut mesh = reopen(strip(4, true));
    assert_eq!(mesh.disabled_polygons(), [false; 4]);
    let before = leads(&mesh);
    // Polygon 1's edges to 2 and 0, its third, and the edges of 0 and 2 that lead into it.
    assert_eq!(mesh.disable_polygon(1).unwrap(), 4);

    let saved = mesh.to_bytes().unwrap();
    let reopened = CNavMesh::from_bytes(&saved).unwrap();
    assert_eq!(reopened.disabled_polygons(), [false, true, false, false]);
    let changed = [0, 3, 4, 5, 7];
    for (at, (was, now)) in before.iter().zip(leads(&reopened)).enumerate() {
        if changed.contains(&at) {
            assert_eq!(now, None, "edge {at} still leads somewhere");
        } else {
            assert_eq!(*was, now, "edge {at} changed");
        }
    }
    assert_eq!(
        reopened.to_bytes().unwrap(),
        saved,
        "a second save is the first"
    );
    assert_eq!(mesh.disable_polygon(1).unwrap(), 0, "already disabled");
}

#[test]
fn a_deleted_polygon_is_refused_naming_what_leads_into_it() {
    let mesh = reopen(strip(4, true));
    let mut edited = mesh.clone();
    let refused = edited.delete_polygon(1).unwrap_err();
    let PolygonError::Referenced {
        polygon,
        references,
        ..
    } = &refused
    else {
        panic!("{refused}");
    };
    assert_eq!(*polygon, 1);
    assert_eq!(references.edges, [(0, 0), (2, 1)]);
    assert_eq!(references.cells, [NEXT]);
    let said = refused.to_string();
    assert!(
        said.contains("polygon 0 corner 0") && said.contains("cell 8"),
        "{said}"
    );
    assert_eq!(edited, mesh, "a refused deletion changes nothing");
}

#[test]
fn a_deleted_polygon_renumbers_every_reference_to_the_ones_after_it() {
    let mut mesh = strip(5, false);
    link(&mut mesh, [0, 3]);
    let mut mesh = reopen(mesh);
    mesh.disable_polygon(1).unwrap();
    let before = mesh.clone();
    mesh.delete_polygon(1).unwrap();

    let renumber = |polygon: usize| polygon - usize::from(polygon > 1);
    let after = reopen(mesh);
    assert_eq!(polygons_of(&after), 4);
    let (was, now) = (leads(&before), leads(&after));
    assert_eq!(now.len(), 12, "polygon 1's three corners are gone");
    for (new, old) in [0usize, 2, 3, 4].into_iter().enumerate() {
        for corner in 0..3 {
            let was = was[old * 3 + corner].map(|(slot, polygon)| (slot, renumber(polygon)));
            assert_eq!(now[new * 3 + corner], was, "polygon {old} corner {corner}");
        }
    }
    assert_eq!(leaf_polys(&after), vec![vec![0, 1, 2, 3]; 2]);
    let link = &after.special_links[0];
    assert_eq!(
        (
            link.link_from_poly,
            link.original_link_from_poly,
            link.link_to_poly,
            link.original_link_to_poly
        ),
        (0, 0, 2, 2)
    );
}

/// A vehicle mesh's one table entry is 16383, which no cell has: nothing there leads out of the mesh.
#[test]
fn a_table_entry_that_names_no_cell_blocks_no_deletion() {
    let mut mesh = strip(3, false);
    mesh.index_of_mesh = 10000;
    mesh.adjacent_meshes.navmesh_indices = [0; 32];
    mesh.adjacent_meshes.navmesh_indices[0] = 0x3fff;
    let nowhere = TAdjPoly::leading_to(0, NO_NEIGHBOUR).unwrap();
    mesh.adjacent_polys_array = split(vec![nowhere; 9]);
    let mut mesh = reopen(mesh);
    assert_eq!(mesh.neighbours(), Vec::<u32>::new());
    mesh.delete_polygon(0).unwrap();
    assert_eq!(polygons_of(&reopen(mesh)), 2);
}
