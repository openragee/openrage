use super::*;

#[test]
fn a_composite_reads_to_its_child_s_vertices_primitives_and_bvh() {
    let (img, _) = bound();
    let bound = read_bound(&img.bytes).expect("the bound reads");
    assert_eq!(bound.box_max, [1.0, 1.0, 0.0]);
    assert!(bound.bvh.is_none());
    let [child] = bound.children.as_slice() else {
        panic!("one child, not {:?}", bound.children);
    };
    assert_eq!(child.matrix[3], [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(child.flags, Some([0x13, 0]));
    let Some(Ok(ChildBound::Geometry(geometry))) = &child.bound else {
        panic!("a geometry child, not {:?}", child.bound);
    };
    assert_eq!(geometry.vertices, TRIANGLE_AT.to_vec());
    assert_eq!(
        geometry.primitives,
        [
            Primitive::Triangle {
                vertices: [0, 1, 2],
                neighbours: [0xFFFF; 3],
                edges: [0; 3],
            },
            Primitive::Sphere {
                centre: 0,
                radius: 0.0
            }
        ]
    );
    assert!(geometry.unknown_shapes.is_empty());
    assert!(geometry.material_ids.is_empty() && geometry.primitive_materials.is_empty());
    let bvh = geometry.bvh.expect("a BVH");
    assert_eq!((bvh.nodes, bvh.leaves), (2, 1));
}

/// The one child of a bound that reads, as what it is or why it is refused.
fn only_child(bytes: &[u8]) -> Result<ChildBound> {
    let mut bound = read_bound(bytes).expect("the composite reads");
    assert_eq!(bound.children.len(), 1);
    bound.children.remove(0).bound.expect("a child pointer")
}

fn only_geometry(bytes: &[u8]) -> Result<BoundGeometry> {
    match only_child(bytes)? {
        ChildBound::Geometry(g) => Ok(g),
        other => panic!("a geometry child, not {other:?}"),
    }
}

/// Where the built bound's one child lies.
fn child_of(img: &Image, parts: &BoundParts) -> usize {
    let children = u64_at(&img.bytes, parts.root + 0x70) as usize & 0x0FFF_FFFF;
    u64_at(&img.bytes, children) as usize & 0x0FFF_FFFF
}

const CENTRE: [f32; 3] = [0.5, -1.25, 2.0];

/// A primitive's type, its fields by offset, and its box's half extents, radius and margin.
type Case = (u8, Vec<(usize, f32)>, [f32; 3], f32, f32);

/// A primitive of `kind` written over the built child: its fields, then the box about [`CENTRE`],
/// the radius and the margin given.
fn put_primitive(img: &mut Image, child: usize, (kind, fields, half, radius, margin): &Case) {
    img.bytes[child + 0x50..child + BOUND_CHILD].fill(0);
    img.bytes[child + 0x10] = *kind;
    for (o, x) in fields {
        img.put(child + o, &x.to_le_bytes());
    }
    img.vec3(child + 0x20, std::array::from_fn(|a| CENTRE[a] + half[a]));
    img.vec3(child + 0x30, std::array::from_fn(|a| CENTRE[a] - half[a]));
    img.vec3(child + 0x40, CENTRE);
    img.put(child + 0x14, &radius.to_le_bytes());
    img.put(child + 0x2C, &margin.to_le_bytes());
}

#[test]
fn a_triangle_index_past_the_vertices_is_refused() {
    let (mut img, parts) = bound();
    img.u16(parts.primitives + 8, 3);
    assert!(matches!(
        only_geometry(&img.bytes),
        Err(HeaderlessError::IndexPastCount {
            index: 3,
            count: 3,
            ..
        })
    ));
}

#[test]
fn a_child_s_material_and_shape_and_a_polygon_s_material_write_in_place() {
    // A geometry of two materials, its triangle naming the second.
    let (mut img, parts) = bound();
    let child = child_of(&img, &parts);
    let ids = img.alloc(16);
    img.u64(ids, 0x11);
    img.u64(ids + 8, 0x4200_0003_7646);
    let list = img.alloc(2);
    img.put(list, &[1, 0]);
    img.bytes[child + 0x120] = 2;
    img.ptr(child + 0xF0, ids);
    img.ptr(child + 0x118, list);
    let original = img.bytes.clone();
    let mut bytes = original.clone();
    let unchanged = read_bound(&original).expect("the bound reads");
    write_bound(&mut bytes, &unchanged).expect("nothing edited writes");
    assert_eq!(bytes, original);
    let mut edited = read_bound(&original).expect("the bound reads");
    let Some(Ok(ChildBound::Geometry(g))) = edited.children[0].bound.as_mut() else {
        panic!("a geometry child");
    };
    g.primitive_materials = vec![0, 1];
    g.material_ids[1] = 0x4200_0003_0022;
    write_bound(&mut bytes, &edited).expect("the materials write in place");
    assert_eq!(bytes.len(), original.len());
    let read = only_geometry(&bytes).expect("it reads back");
    assert_eq!(read.primitive_materials, [0, 1]);
    assert_eq!(
        (read.primitive_key(0), read.primitive_key(1)),
        (Some(0x11), Some(0x22))
    );

    // A sphere child whose radius and material key change.
    let (mut img, parts) = bound();
    let child = child_of(&img, &parts);
    put_primitive(&mut img, child, &(0, vec![], [0.4; 3], 0.4, 0.4));
    img.u32(child + 0x4C, 0x0001_1234);
    img.u32(child + 0x5C, 0x42);
    let mut bytes = img.bytes.clone();
    let mut edited = read_bound(&bytes).expect("the sphere reads");
    edited.children[0].bound = Some(Ok(ChildBound::Sphere {
        centre: CENTRE,
        radius: 0.6,
    }));
    edited.children[0].material_id = Some(0x42_0001_0055);
    write_bound(&mut bytes, &edited).expect("the sphere writes in place");
    let read = read_bound(&bytes).expect("it reads back");
    assert_eq!(read.children[0].material_id, Some(0x42_0001_0055));
    let Some(Ok(ChildBound::Sphere { centre, radius })) = &read.children[0].bound else {
        panic!("a sphere, not {:?}", read.children[0].bound);
    };
    assert_eq!((*centre, *radius), (CENTRE, 0.6));
    // Another type is another record.
    edited.children[0].bound = Some(Ok(ChildBound::Box {
        box_min: [0.0; 3],
        box_max: [1.0; 3],
    }));
    assert!(matches!(
        write_bound(&mut bytes, &edited),
        Err(HeaderlessError::NotInPlace(_))
    ));
}

#[path = "write_bound_vertex.rs"]
mod write_bound_vertex;

#[path = "write_bound_reshape.rs"]
mod write_bound_reshape;

#[path = "write_bound_grow.rs"]
mod write_bound_grow;
