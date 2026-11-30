use super::*;
use crate::container::rpf::{Rpf9Form, Rpf9Sections};

/// The built child's vertex quantum: its box is 2 m either side of the origin.
const STEP: f32 = 2.0 / 32767.0;
/// The BVH's quanta a metre over the box's 4 m.
const PER_METRE: f32 = 65534.0 / 4.0;
const MARGIN: f32 = 0.04;
/// A unit right triangle on z = 0, and a fourth vertex below and before its first edge.
const AT: [[f32; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.5, -1.0, -0.5],
];
/// The first triangle's leaf as built, which no edit of the others reaches.
const FIRST_LEAF: [i16; 6] = [-700, -700, -700, 17000, 17000, 700];
const OPEN: u16 = 0xFFFF;

fn quantum(x: f32) -> i16 {
    (f64::from(x) / f64::from(STEP)).round() as i16
}

fn node(b: &[u8], nodes: usize, i: usize) -> [i16; 6] {
    std::array::from_fn(|k| {
        let at = nodes + 16 * i + 2 * k;
        i16::from_le_bytes([b[at], b[at + 1]])
    })
}

fn target(b: &[u8], at: usize) -> usize {
    u64_at(b, at) as usize & 0x0FFF_FFFF
}

fn triangle(img: &mut Image, at: usize, vertices: [u16; 3], neighbours: [u16; 3], edges: [u8; 3]) {
    img.put(at, &[edges[0], edges[1], edges[2], 0]);
    for (k, v) in vertices.iter().chain(&neighbours).enumerate() {
        img.u16(at + 4 + 2 * k, *v);
    }
}

/// `img`, whose composite root is at `root`, with a block map of one virtual block, its header and
/// slot, at its end.
fn mapped(mut img: Image, root: usize) -> Rpf9Sections {
    let map = img.alloc(16 + 8);
    img.bytes[map + 8] = 1;
    img.ptr(root + 0x08, map);
    Rpf9Sections {
        form: Rpf9Form::BlockMapped,
        virtual_section: img.bytes,
        physical: Vec::new(),
    }
}

/// The built bound with its child over [`AT`]: triangle 0 over vertices 0, 1, 2 and triangle 1
/// over 1, 3, 2, linked across their edge from 1 to 2, under a BVH of a parent over a leaf each;
/// the sections, where the child lies and where its BVH's nodes lie.
fn two_triangles() -> (Rpf9Sections, usize, usize) {
    let (mut img, parts) = bound();
    let child = child_of(&img, &parts);
    img.vec3(child + 0x20, [2.0; 3]);
    img.vec3(child + 0x30, [-2.0; 3]);
    img.vec3(child + 0x90, [STEP; 3]);
    img.vec3(child + 0xA0, [0.0; 3]);
    img.put(child + 0x2C, &MARGIN.to_le_bytes());
    img.put(child + 0x14, &3.5f32.to_le_bytes());
    img.u16(child + 0x84, AT.len() as u16);
    let vertices = img.alloc(6 * AT.len());
    for (i, v) in AT.iter().enumerate() {
        for (a, x) in v.iter().enumerate() {
            img.u16(vertices + 6 * i + 2 * a, quantum(*x) as u16);
        }
    }
    img.ptr(child + 0xB0, vertices);
    img.u32(child + 0xD0, AT.len() as u32);
    triangle(
        &mut img,
        parts.primitives,
        [0, 1, 2],
        [OPEN, 1, OPEN],
        [0xFF, 9, 0xFF],
    );
    triangle(
        &mut img,
        parts.primitives + 16,
        [1, 3, 2],
        [OPEN, OPEN, 0],
        [0xFF, 0xFF, 9],
    );
    let bvh = target(&img.bytes, child + 0x130);
    img.vec3(bvh + 0x30, [PER_METRE; 3]);
    let nodes = img.alloc(48);
    img.u16(nodes + 0xC, 3);
    for (k, q) in FIRST_LEAF.iter().enumerate() {
        img.u16(nodes + 16 + 2 * k, *q as u16);
    }
    img.u16(nodes + 16 + 0xE, 1);
    img.u16(nodes + 32 + 0xC, 1);
    img.u16(nodes + 32 + 0xE, 1);
    img.ptr(bvh + 0x50, nodes);
    img.u32(bvh + 0x58, 3);
    (mapped(img, parts.root), child, nodes)
}

fn geometry_of(b: &mut Bound) -> &mut BoundGeometry {
    match &mut b.children[0].bound {
        Some(Ok(ChildBound::Geometry(g))) => g,
        other => panic!("a geometry child, not {other:?}"),
    }
}

#[test]
fn a_deleted_primitive_leaves_its_neighbour_open_and_its_emptied_leaf_goes() {
    let (mut s, child, nodes) = two_triangles();
    let len = s.virtual_section.len();
    let mut edited = read_bound(&s.virtual_section).expect("the bound reads");
    delete_bound_primitive(geometry_of(&mut edited), 1).expect("a geometry with a BVH");
    let op = BoundReshape::DeletePrimitive {
        child: 0,
        primitive: 1,
    };
    reshape_bound_body(&mut s, BoundHolder::Bound, &op).expect("taken out where it stands");
    assert_eq!(s.virtual_section.len(), len, "nothing is laid out");
    let read = only_geometry(&s.virtual_section).expect("it reads back");
    assert_eq!(
        read.primitives,
        [Primitive::Triangle {
            vertices: [0, 1, 2],
            neighbours: [OPEN; 3],
            edges: [0xFF; 3],
        }]
    );
    assert_eq!(read.primitives, geometry_of(&mut edited).primitives);
    let bvh = read.bvh.expect("a BVH");
    assert_eq!((bvh.nodes, bvh.leaves), (1, 1));
    assert_eq!(
        node(&s.virtual_section, nodes, 0),
        FIRST_LEAF,
        "the sibling takes its parent's place"
    );
    assert_eq!(u32_at(&s.virtual_section, child + 0xD4), 1);

    let before = s.virtual_section.clone();
    write_bound(&mut s.virtual_section, &edited).expect("nothing is left to write");
    assert_eq!(s.virtual_section, before);
    let mut last = read_bound(&s.virtual_section).expect("it reads back");
    assert!(
        delete_bound_primitive(geometry_of(&mut last), 0).is_err(),
        "a geometry keeps one primitive"
    );
}

#[test]
fn an_edit_that_lays_out_bytes_in_a_body_with_no_block_map_is_refused_and_changes_nothing() {
    let (mut s, ..) = two_triangles();
    s.virtual_section[0x08..0x10].fill(0);
    let kept = s.clone();
    let op = BoundReshape::AddVertex { child: 0 };
    let err = reshape_bound_body(&mut s, BoundHolder::Bound, &op).expect_err("no block map");
    assert!(matches!(err, BoundGrowError::Grow(_)), "{err}");
    assert_eq!(s, kept);

    let mut edited = read_bound(&kept.virtual_section).expect("the bound reads");
    let g = geometry_of(&mut edited);
    g.bvh = None;
    assert!(
        add_bound_vertex(g, [0.0; 3]).is_err(),
        "no BVH: shrunk vertices"
    );
    assert!(
        delete_bound_primitive(g, 0).is_err(),
        "no BVH: shrunk vertices"
    );
}

#[path = "write_bound_runs.rs"]
mod write_bound_runs;

#[path = "write_bound_plain_copy.rs"]
mod write_bound_plain_copy;
