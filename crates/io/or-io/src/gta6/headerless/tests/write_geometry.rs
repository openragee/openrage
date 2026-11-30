use std::io::Cursor;

use super::super::geometry_encode::{frame_word, pack_lanes as packed, Quantisation};
use super::*;
use crate::container::rpf::{read_rpf9_body, write_rpf9_resource, Rpf9Form, Rpf9Sections};
use crate::half_to_f32;

const AT: GeometryAt = GeometryAt {
    level: 0,
    model: 0,
    geometry: 0,
};
const UP: [f32; 3] = [0.0, 0.0, 1.0];
const ALONG_X: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const COLOUR: [u8; 4] = [0xFF, 0x80, 0x00, 0xFF];

/// A stream of `elements`, each its bytes.
fn stream<const N: usize>(channel: u8, code: u8, elements: &[[u8; N]]) -> Stream {
    Stream {
        channel,
        code,
        size: N as u8,
        bytes: elements.iter().flatten().copied().collect(),
    }
}

/// The drawable of [`drawable`] whose one geometry holds `positions` quantised in their own box,
/// a frame word, a colour and texcoord 0 a vertex, and where `skinned` blend weights and indices;
/// its triangles [`drawable`]'s one, its block map an allocation of its own.
fn quantised(positions: &[[f32; 3]], skinned: bool) -> (Rpf9Sections, DrawableParts) {
    let (mut img, mut phys, parts) = drawable([1.0, 1.0, 0.0]);
    let map = img.alloc(0x20);
    (img.bytes[map + 8], img.bytes[map + 9]) = (1, 1);
    img.ptr(0x08, map);
    let corner = |pick: fn(f32, f32) -> f32| -> [f32; 3] {
        std::array::from_fn(|a| {
            positions
                .iter()
                .map(|p| p[a])
                .reduce(pick)
                .expect("vertices")
        })
    };
    let (min, max) = (corner(f32::min), corner(f32::max));
    img.vec3(parts.geometry_box, min);
    img.vec3(parts.geometry_box + 0x10, max);
    let block = Quantisation::of_box(min, max);
    let mut header = [0u8; 0x80];
    block.write(&mut header);
    let n = positions.len();
    let uvs: Vec<[u8; 8]> = (0..n)
        .map(|i| {
            let uv = [i as f32 * 0.25, 1.0 - i as f32 * 0.5];
            let mut e = [0u8; 8];
            e[..4].copy_from_slice(&uv[0].to_le_bytes());
            e[4..].copy_from_slice(&uv[1].to_le_bytes());
            e
        })
        .collect();
    let mut streams = vec![
        stream(
            0,
            0x10,
            &positions
                .iter()
                .map(|p| packed(block.quanta(*p).0))
                .collect::<Vec<_>>(),
        ),
        stream(4, 0x29, &vec![frame_word(UP, ALONG_X).to_le_bytes(); n]),
        stream(24, 0x1C, &vec![COLOUR; n]),
        stream(28, 0x10, &uvs),
    ];
    if skinned {
        streams.push(stream(16, 0x1C, &vec![[0xFF, 0, 0, 0]; n]));
        streams.push(stream(20, 0x1E, &vec![[0u8; 4]; n]));
    }
    let mut quantisation = [0u8; 0x20];
    quantisation.copy_from_slice(&header[0x60..]);
    put_vertex_block(
        &mut img,
        &mut phys,
        &parts,
        n as u32,
        streams,
        Some(quantisation),
    );
    let sections = Rpf9Sections {
        form: Rpf9Form::BlockMapped,
        virtual_section: img.bytes,
        physical: phys,
    };
    (sections, parts)
}

fn geometry_in(s: &Rpf9Sections) -> Geometry {
    let mut d = read_drawable(&s.virtual_section, Some(&s.physical)).expect("the drawable reads");
    let mut models = d.levels[0].take().expect("level 0");
    models
        .remove(0)
        .geometries
        .remove(0)
        .expect("the geometry reads")
}

/// The edit that gives a geometry the values its reader read.
fn edit_of(g: &Geometry) -> GeometryEdit {
    GeometryEdit {
        positions: g.positions.as_ref().expect("positions").clone(),
        normals: g.vertices.normals.clone(),
        tangents: g.vertices.tangents.clone(),
        uvs: g.vertices.uvs.clone(),
        colours: g.vertices.colours.clone(),
        triangles: g.triangles.clone(),
        ..GeometryEdit::default()
    }
}

fn target(v: &[u8], at: usize) -> usize {
    u64_at(v, at) as usize & 0x0FFF_FFFF
}

/// The index data of the built geometry's index buffer, as words.
fn index_data(s: &Rpf9Sections, parts: &DrawableParts) -> Vec<u32> {
    let v = &s.virtual_section;
    let (at, words) = (
        target(v, parts.index_buffer + 0x18),
        u32_at(v, parts.index_buffer + 0x08) as usize,
    );
    (0..words)
        .map(|k| u32_at(&s.physical, at + 4 * k))
        .collect()
}

/// Whether each meshlet's stored sphere holds every vertex its list names.
fn spheres_hold(words: &[u32], positions: &[[f32; 3]]) -> bool {
    let (m, t) = ((words[0] & 0xFFFF) as usize, words[1] as usize);
    let list = words[2] as usize;
    let entry = |j: usize| {
        let w = words[3 + 4 * m + t + j / 2];
        (if j.is_multiple_of(2) {
            w & 0xFFFF
        } else {
            w >> 16
        }) as usize
    };
    (0..m).all(|k| {
        let [w0, w1, w2, w3] = [0, 1, 2, 3].map(|o| words[3 + 4 * k + o]);
        let radius = f64::from(half_to_f32((w0 >> 16) as u16));
        let scale = 2f64.powi((w2 >> 28) as i32 - 4);
        let field = |f: u32| (f64::from(f & 0xFFF) - 2048.0) * scale;
        let centre = [field(w2), field(w2 >> 12), field(w3)];
        let first = (w1 & 0xFFFF) as usize;
        let last = match k + 1 < m {
            true => (words[3 + 4 * (k + 1) + 1] & 0xFFFF) as usize,
            false => list,
        };
        // The sphere holds the decoded vertices; their f32 lie within a quantum of them.
        (first..last).all(|j| {
            let p = positions[entry(j)];
            let d: f64 = (0..3).map(|a| (f64::from(p[a]) - centre[a]).powi(2)).sum();
            d.sqrt() <= radius + 1e-5
        })
    })
}

fn near(a: &[[f32; 3]], b: &[[f32; 3]], within: f32) -> bool {
    a.len() == b.len()
        && (a.iter().zip(b)).all(|(p, q)| (0..3).all(|k| (p[k] - q[k]).abs() <= within))
}

#[test]
fn an_unchanged_edit_writes_nothing_and_saves_byte_identical() {
    let (sections, _) = quantised(&TRIANGLE_AT, true);
    let edit = edit_of(&geometry_in(&sections));
    let mut written = sections.clone();
    let report =
        write_geometry(&mut written, Rpf9Role::Drawable, None, AT, &edit).expect("written");
    assert_eq!(written, sections);
    assert_eq!(report.carried, [16, 20], "no edit gives weights or indices");
    assert!(!report.triangles_rebuilt && !report.bounds_rewritten && !report.root_reboxed);
    assert_eq!(report.physical_grown, 0);
    assert_eq!(
        write_rpf9_resource(&written).expect("written"),
        write_rpf9_resource(&sections).expect("written")
    );
}

#[test]
fn a_new_vertex_count_lays_its_streams_out_again_and_rebuilds_its_meshlets() {
    let (sections, parts) = quantised(&TRIANGLE_AT, false);
    let quad = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    let uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let edit = GeometryEdit {
        positions: quad.clone(),
        normals: vec![UP; 4],
        tangents: vec![ALONG_X; 4],
        uvs: vec![(28, uvs.clone())],
        colours: vec![(24, vec![[1.0, 0.5, 0.0, 1.0]; 4])],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        ..GeometryEdit::default()
    };
    let mut written = sections.clone();
    let report =
        write_geometry(&mut written, Rpf9Role::Drawable, None, AT, &edit).expect("written");
    assert!(report.triangles_rebuilt && report.carried.is_empty());
    assert_eq!(
        report.physical_grown,
        written.physical.len() - sections.physical.len()
    );

    let g = geometry_in(&written);
    assert_eq!(g.vertex_count, 4);
    assert_eq!(g.triangles, edit.triangles);
    assert!(near(g.positions.as_ref().expect("positions"), &quad, 1e-6));
    assert_eq!(g.vertices.uvs, [(28, uvs)]);
    let colour = [0xFF, 0x80, 0x00, 0xFF].map(|b: u8| f32::from(b) / 255.0);
    assert_eq!(g.vertices.colours, [(24, vec![colour; 4])]);
    assert!(near(&g.vertices.normals, &[UP; 4], 0.01));

    // Ascending channel order from 0x80, each stream 4-aligned after the one before.
    let v = &written.virtual_section;
    let d = parts.declaration;
    let mut next = 0x80;
    for (channel, size) in [(0, 8), (4, 4), (24, 4), (28, 8)] {
        assert_eq!(
            u32_at(v, d + 4 * channel) as usize,
            next,
            "channel {channel}"
        );
        next = (next + size * 4usize).next_multiple_of(4);
    }
    // Channel 1 is unused: it takes channel 0's offset.
    assert_eq!(u32_at(v, d + 4), 0x80);
    assert_eq!(u64_at(v, d + 0x138), 1 | (8 + 4 + 4 + 8) << 2 | 4 << 10);
    assert_eq!(
        u32_at(v, parts.vertex_buffer + 0x08) as usize,
        next.div_ceil(4)
    );

    // One meshlet of two triangles over a list of four vertices: roundup4(3 + 4 + 2 + 2) words.
    let words = index_data(&written, &parts);
    assert_eq!(words.len(), 12);
    assert_eq!(words[..3], [0x8000_0001, 2, 4]);
    assert_eq!(words[3] & 0xFFFF, 3 | 1 << 7);
    assert_eq!(words[4], 0);
    assert_eq!(words[7..9], [1 << 7 | 2 << 14, 2 << 7 | 3 << 14]);
    assert_eq!(words[9..12], [1 << 16, 2 | 3 << 16, 0]);
    assert!(spheres_hold(&words, &quad));
    let record = parts.geometry_box + 32;
    assert_eq!(target(v, record), parts.index_buffer);
    assert_eq!((v[record + 8], v[record + 0x0A]), (1, 2));
    assert_eq!(u32_at(v, record + 0x0C), 4 << 8);

    // Saved as a loose resource and read back, it reads as written.
    let file = write_rpf9_resource(&written).expect("written");
    let (find, bytes) = read_rpf9_body(Cursor::new(&file), 0, u64::MAX).expect("it reads");
    let back = Rpf9Sections::of(&find, &bytes).expect("a resource");
    let again = geometry_in(&back);
    assert_eq!(again.triangles, edit.triangles);
    assert_eq!(again.positions.as_ref().ok(), g.positions.as_ref().ok());
    assert_eq!(write_rpf9_resource(&back).expect("again"), file);
}

#[test]
fn new_triangles_over_per_meshlet_words_and_a_vertex_past_the_count_are_refused_by_name() {
    let (mut sections, parts) = quantised(&TRIANGLE_AT, false);
    let mut edit = edit_of(&geometry_in(&sections));
    edit.triangles = vec![[0, 2, 1]];
    // Bit 30 of the first word, which the record states again in its bit 31.
    let at = parts.index_data;
    let first = u32_at(&sections.physical, at) | 1 << 30;
    sections.physical[at..at + 4].copy_from_slice(&first.to_le_bytes());
    let record = parts.geometry_box + 32;
    let counts = u32_at(&sections.virtual_section, record + 0x0C) | 1 << 31;
    sections.virtual_section[record + 0x0C..record + 0x10].copy_from_slice(&counts.to_le_bytes());
    geometry_in(&sections);
    let mut written = sections.clone();
    let refused = write_geometry(&mut written, Rpf9Role::Drawable, None, AT, &edit)
        .expect_err("refused")
        .to_string();
    assert!(refused.contains("per-meshlet words"), "{refused}");
    assert_eq!(written, sections);

    edit.triangles = vec![[0, 1, 3]];
    let refused = write_geometry(&mut written, Rpf9Role::Drawable, None, AT, &edit)
        .expect_err("refused")
        .to_string();
    assert!(refused.contains("past the vertex count"), "{refused}");
}
