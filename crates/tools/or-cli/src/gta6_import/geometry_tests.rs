use std::io::Cursor;
use std::path::Path;

use or_interchange::gltf::{self, Container};
use or_interchange::Bone;
use or_io::container::rpf::{read_rpf9_body, write_rpf9_resource, Rpf9Form};
use or_io::gta6::hash::name_hash32;
use or_io::gta6::headerless::{read_drawable, Channel, Palette, Vertices};

use super::*;

fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
    bytes[at..at + value.len()].copy_from_slice(value);
}

fn le(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|x| x.to_le_bytes()).collect()
}

const V: u64 = 0x5000_0000;
const P: u64 = 0x6000_0000;
const TRIANGLE: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
const AT: GeometryAt = GeometryAt {
    level: 0,
    model: 0,
    geometry: 0,
};

/// A rigid drawable of one geometry: [`TRIANGLE`] as three floats a vertex, its normals and
/// texcoord 0, and one meshlet; no per-geometry table.
fn body() -> Rpf9Sections {
    let mut v = vec![0u8; 0x4C0];
    let at = |v: &mut Vec<u8>, from: usize, to: usize| put(v, from, &(V + to as u64).to_le_bytes());
    let (group, shaders, shader, infos) = (0xF0, 0x130, 0x140, 0x180);
    let (level, models, model, geometries) = (0x190, 0x1A0, 0x1B0, 0x1F0);
    let (boxes, indices, geometry, vb) = (0x200, 0x220, 0x230, 0x280);
    let (declaration, record, ib, map) = (0x2D0, 0x410, 0x450, 0x4A0);
    at(&mut v, 0x08, map);
    (v[map + 8], v[map + 9]) = (1, 1);
    at(&mut v, 0x10, group);
    put(&mut v, 0x40, &le(&[1.0, 1.0, 0.0]));
    at(&mut v, 0x50, level);
    put(&mut v, 0x7C, &9998.0f32.to_le_bytes());
    put(&mut v, 0xE0, b"tri#dr\0");
    at(&mut v, 0xA8, 0xE0);
    at(&mut v, group + 0x10, shaders);
    put(&mut v, group + 0x18, &1u16.to_le_bytes());
    at(&mut v, shaders, shader);
    at(&mut v, shader + 0x20, infos);
    at(&mut v, level, models);
    put(&mut v, level + 8, &1u16.to_le_bytes());
    at(&mut v, models, model);
    at(&mut v, model + 0x08, geometries);
    put(&mut v, model + 0x10, &1u16.to_le_bytes());
    at(&mut v, model + 0x18, boxes);
    at(&mut v, model + 0x20, indices);
    put(&mut v, model + 0x36, &1u16.to_le_bytes());
    at(&mut v, geometries, geometry);
    put(&mut v, boxes + 0x10, &le(&[1.0, 1.0, 0.0, 1.0]));
    at(&mut v, geometry + 0x08, vb);
    at(&mut v, geometry + 0x40, record);

    // Positions at 0x60, normals at 0x84 and texcoord 0 at 0xA8, behind the slot table.
    let mut p = vec![0u8; 0xC0];
    let streams = [
        (0usize, 0usize, 0x60usize, 12u8, 6u8, 0x63u32),
        (4, 2, 0x84, 12, 6, 0x63),
        (28, 3, 0xA8, 8, 0x10, 0x42),
    ];
    for (channel, slot, offset, size, kind, code) in streams {
        let word = (offset as u32 / 2) << 8 | code;
        put(&mut p, 4 * slot, &word.to_le_bytes());
        put(
            &mut v,
            declaration + 4 * channel,
            &(offset as u32).to_le_bytes(),
        );
        v[declaration + 0xD0 + channel] = size;
        v[declaration + 0x104 + channel] = kind;
    }
    for k in (0..52).filter(|k| ![0, 4, 28].contains(k)) {
        put(&mut v, declaration + 4 * k, &0x60u32.to_le_bytes());
    }
    let counts = 1u64 | 32 << 2 | 3 << 10;
    put(&mut v, declaration + 0x138, &counts.to_le_bytes());
    put(&mut p, 0x5C, &0x200u32.to_le_bytes());
    put(&mut p, 0x60, &le(&TRIANGLE.concat()));
    put(&mut p, 0x84, &le(&[[0.0f32, 0.0, 1.0]; 3].concat()));
    put(&mut p, 0xA8, &le(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0]));
    put(&mut v, vb + 0x08, &0x30u32.to_le_bytes());
    put(&mut v, vb + 0x0C, &4u16.to_le_bytes());
    put(&mut v, vb + 0x0E, &9u16.to_le_bytes());
    put(&mut v, vb + 0x10, &0x1601u32.to_le_bytes());
    put(&mut v, vb + 0x18, &P.to_le_bytes());
    at(&mut v, vb + 0x40, declaration);

    // One meshlet of one triangle over a list of three vertices: roundup4(3 + 4 + 1 + 2) words.
    let words: [u32; 12] = [
        0x8000_0001,
        1,
        3,
        0,
        0,
        0,
        0,
        1 << 7 | 2 << 14,
        1 << 16,
        2,
        0,
        0,
    ];
    p.extend(words.iter().flat_map(|w| w.to_le_bytes()));
    at(&mut v, record, ib);
    put(&mut v, record + 0x08, &1u16.to_le_bytes());
    put(&mut v, record + 0x0A, &1u16.to_le_bytes());
    put(&mut v, record + 0x0C, &(3u32 << 8).to_le_bytes());
    put(&mut v, ib + 0x08, &12u32.to_le_bytes());
    put(&mut v, ib + 0x0C, &4u16.to_le_bytes());
    put(&mut v, ib + 0x0E, &8u16.to_le_bytes());
    put(&mut v, ib + 0x10, &0x1380u32.to_le_bytes());
    put(&mut v, ib + 0x18, &(P + 0xC0).to_le_bytes());
    Rpf9Sections {
        form: Rpf9Form::BlockMapped,
        virtual_section: v,
        physical: p,
    }
}

/// The scene `rpf scan-export` makes of `s`, written as a `.glb` and read back.
fn through_gltf(s: &Rpf9Sections) -> Scene {
    let drawable = drawable_of(s, Rpf9Role::Drawable, None).expect("the drawable reads");
    let names = crate::gta6_export::Names {
        effect: &|hash| format!("hash_{hash:08X}"),
        texture: &|key| format!("hash_{key:016X}"),
    };
    let scene = crate::gta6_export::scene(&drawable, None, "tri", false, &names);
    let files = gltf::write(&scene, "tri", Container::Glb);
    gltf::read::load(Path::new("tri.glb"), &files.primary).expect("the .glb reads")
}

fn how() -> GeometryReplace {
    GeometryReplace {
        entry: None,
        at: AT,
        primitive: None,
        fill_missing: false,
    }
}

fn replaced(s: &Rpf9Sections, scene: &Scene) -> Result<(Rpf9Sections, Vec<String>), String> {
    replace_gta6_geometry(s, Rpf9Role::Drawable, scene, &how())
}

fn the_primitive(scene: &mut Scene) -> &mut Primitive {
    &mut scene.objects[0].meshes[0].primitives[0]
}

#[test]
fn a_geometry_replaced_by_its_own_gltf_primitive_is_the_body_it_was() {
    let sections = body();
    let (same, lines) = replaced(&sections, &through_gltf(&sections)).expect("replaced");
    assert_eq!(same, sections);
    assert!(
        lines[0].starts_with("lod0/model0/geometry0: 3 vertices in, 3 out, 1 triangles"),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("no per-geometry table")),
        "{lines:?}"
    );
}

#[test]
fn a_replaced_geometry_reopens_with_its_new_counts_and_box() {
    let sections = body();
    let mut scene = through_gltf(&sections);
    let p = the_primitive(&mut scene);
    p.positions.push([2.0, 3.0, 0.5]);
    p.normals.push([0.0, 0.0, 1.0]);
    p.uvs[0].push([1.0, 1.0]);
    p.indices.extend([1, 3, 2]);
    let edited = p.clone();
    let (written, lines) = replaced(&sections, &scene).expect("replaced");
    assert!(
        lines[0].contains("3 vertices in, 4 out, 2 triangles"),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("meshlets built again")),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("box and sphere derived again")),
        "{lines:?}"
    );

    let file = write_rpf9_resource(&written).expect("written");
    let (find, bytes) = read_rpf9_body(Cursor::new(&file), 0, u64::MAX).expect("it reads");
    let back = Rpf9Sections::of(&find, &bytes).expect("a resource");
    let d = read_drawable(&back.virtual_section, Some(&back.physical)).expect("it reads");
    let (g, _) = located(&d, AT, "the geometry").expect("located");
    assert_eq!(g.vertex_count, 4);
    assert_eq!(g.positions.as_ref().expect("positions"), &edited.positions);
    let triangles: Vec<[u32; 3]> = edited.indices.as_chunks::<3>().0.to_vec();
    assert_eq!(g.triangles, triangles);
    assert_eq!((d.box_min, d.box_max), ([0.0; 3], [2.0, 3.0, 0.5]));
}

#[test]
fn a_mesh_needing_a_channel_the_declaration_lacks_is_refused_by_name() {
    let sections = body();
    let refused = |edit: &dyn Fn(&mut Primitive)| {
        let mut scene = through_gltf(&sections);
        edit(the_primitive(&mut scene));
        replaced(&sections, &scene).expect_err("refused")
    };
    let why = refused(&|p| p.uvs.push(vec![[0.5, 0.5]; 3]));
    assert!(
        why.contains("2 texcoord sets") && why.contains("declares 1"),
        "{why}"
    );
    let why = refused(&|p| p.colours.push(vec![[1.0; 4]; 3]));
    assert!(
        why.contains("1 colour sets") && why.contains("declares 0"),
        "{why}"
    );
    let why = refused(&|p| {
        p.joints = vec![[0, 0, 0, 0]; 3];
        p.weights = vec![[1.0, 0.0, 0.0, 0.0]; 3];
    });
    assert!(why.contains("declares no blend indices"), "{why}");
    let why = refused(&|p| p.positions = vec![[0.0; 3]; 0x1_0001]);
    assert!(why.contains("65537 vertices"), "{why}");
}

#[test]
fn which_primitive_replaces_is_the_one_named_else_refused_by_count() {
    let sections = body();
    let mut scene = through_gltf(&sections);
    let mesh = &mut scene.objects[0].meshes[0];
    let mut other = mesh.primitives[0].clone();
    other.stated_address = Some((0, 1));
    mesh.primitives.push(other);
    // The first states model 0, geometry 0: it is the one that names the geometry.
    let (same, _) = replaced(&sections, &scene).expect("the named one");
    assert_eq!(same, sections);
    scene.objects[0].meshes[0].primitives[0].stated_address = Some((0, 2));
    let why = replaced(&sections, &scene).expect_err("none names it");
    assert!(why.contains("2 primitives and 0 of them"), "{why}");
    let chosen = GeometryReplace {
        primitive: Some(5),
        ..how()
    };
    let why = replace_gta6_geometry(&sections, Rpf9Role::Drawable, &scene, &chosen)
        .expect_err("past the count");
    assert!(why.contains("none is primitive 5"), "{why}");
    let past = GeometryReplace {
        at: GeometryAt { geometry: 1, ..AT },
        ..how()
    };
    let why = replace_gta6_geometry(&sections, Rpf9Role::Drawable, &scene, &past)
        .expect_err("no such geometry");
    assert!(why.contains("lod0/model0/geometry1"), "{why}");
}

fn bone(name: &str) -> Bone {
    Bone {
        name: name.to_string(),
        tag: 0,
        parent: None,
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    }
}

/// A geometry of three vertices declaring weights 16 and blend indices 20 in the byte form.
fn skinned() -> Geometry {
    let channel = |index, code, size| Channel {
        index,
        offset: 0,
        size,
        code,
    };
    Geometry {
        vertex_data: Vec::new(),
        index_data: Vec::new(),
        shader: 0,
        vertex_count: 3,
        channels: vec![
            channel(0, 6, 12),
            channel(16, 0x1C, 4),
            channel(20, 0x1E, 4),
        ],
        triangles: vec![[0, 1, 2]],
        positions: Ok(vec![[0.0; 3]; 3]),
        vertices: Vertices {
            weights: vec![(16, vec![[1.0, 0.0, 0.0, 0.0]; 3])],
            joints: vec![(20, vec![[1, 0, 0, 0]; 3])],
            ..Vertices::default()
        },
    }
}

#[test]
fn tangents_are_derived_only_for_a_geometry_that_holds_them_at_another_count() {
    let mut g = skinned();
    g.vertices.tangents = vec![[1.0, 0.0, 0.0, 1.0]; 3];
    let quad = Primitive {
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 4],
        uvs: vec![vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]],
        indices: vec![0, 1, 2, 0, 2, 3],
        ..Primitive::default()
    };
    let derived = derived_tangents(&g, &quad).expect("derived");
    assert_eq!(derived.len(), 4);
    assert!(
        derived.iter().all(|t| (t[0] - 1.0).abs() < 1e-5),
        "{derived:?}"
    );
    let given = Primitive {
        tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
        ..quad.clone()
    };
    assert!(derived_tangents(&g, &given).is_none());
    let mut three = quad.clone();
    three.positions.truncate(3);
    three.normals.truncate(3);
    three.uvs[0].truncate(3);
    three.indices.truncate(3);
    assert!(
        derived_tangents(&g, &three).is_none(),
        "the count is the geometry's own"
    );
    g.vertices.tangents.clear();
    assert!(
        derived_tangents(&g, &quad).is_none(),
        "the geometry holds none"
    );
}

#[test]
fn a_joint_the_model_s_palette_lacks_is_refused_and_no_bone_is_added() {
    let (spine, head) = (name_hash32(b"SKEL_Spine0"), name_hash32(b"SKEL_Head"));
    let model = Model {
        geometries: vec![Ok(skinned())],
        palette: Ok(Palette::Hashes(vec![spine.min(head), spine.max(head)])),
        matrix_index: 0,
    };
    let bones = [bone("SKEL_Head"), bone("SKEL_Spine0"), bone("SKEL_Toe")];
    let wearer = skin::Wearer {
        bones: &bones,
        own: None,
    };
    let quad = |joint: u16| Primitive {
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
        joints: vec![[joint, 0, 0, 0]; 4],
        weights: vec![[1.0, 0.0, 0.0, 0.0]; 4],
        indices: vec![0, 1, 2, 0, 2, 3],
        ..Primitive::default()
    };
    let g = skinned();
    let (edit, filled) = edit_for(&g, &model, &quad(1), &wearer, false).expect("spine is held");
    let spine_at = u16::from(spine > head);
    assert_eq!(edit.joints, [(20, vec![[spine_at, 0, 0, 0]; 4])]);
    assert!(filled.is_empty());
    let refused = edit_for(&g, &model, &quad(2), &wearer, false).expect_err("the toe is not");
    assert!(
        refused.contains("SKEL_Toe") && refused.contains("keeps its model's palette"),
        "{refused}"
    );
}
