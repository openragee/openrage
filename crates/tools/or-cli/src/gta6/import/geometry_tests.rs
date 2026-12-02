use std::path::Path;

use or_interchange::gltf::{self, Container};
use or_io::container::rpf::Rpf9Form;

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
    let names = crate::gta6::export::Names {
        effect: &|hash| format!("hash_{hash:08X}"),
        texture: &|key| format!("hash_{key:016X}"),
    };
    let scene = crate::gta6::export::scene(&drawable, None, "tri", false, &names);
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
