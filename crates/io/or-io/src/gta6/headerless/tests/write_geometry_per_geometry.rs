use super::*;
use crate::container::rpf::{Rpf9Form, Rpf9Role, Rpf9Sections};

const AT: GeometryAt = GeometryAt {
    level: 0,
    model: 0,
    geometry: 0,
};
/// Texcoord 0 of [`TRIANGLE_AT`]: a quarter of the world area, so the area ratio is 4.
const UVS: [[f32; 2]; 3] = [[0.0, 0.0], [0.5, 0.0], [0.0, 0.5]];
/// Row 0 as stored: word 0 within 5 % of 16 times the ratio, the others for channels the geometry
/// does not declare.
const DENSITY: [f32; 4] = [4.0 * 16.0 * 1.02, 7.0, 7.0, 7.0];

fn target(v: &[u8], at: usize) -> usize {
    u64_at(v, at) as usize & 0x0FFF_FFFF
}

fn u16_in(v: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([v[at], v[at + 1]])
}

fn f32_in(v: &[u8], at: usize) -> f32 {
    f32::from_bits(u32_at(v, at))
}

/// A `(first, end)` range.
fn range(img: &mut Image, first: u16, end: u16) -> usize {
    let at = img.alloc(4);
    img.u16(at, first);
    img.u16(at + 2, end);
    at
}

/// [`UVS`] as texcoord channel `channel`.
fn uvs_at(channel: u8) -> Stream {
    Stream {
        channel,
        code: 0x10,
        size: 8,
        bytes: UVS.iter().flatten().flat_map(|x| x.to_le_bytes()).collect(),
    }
}

/// [`drawable`] with texcoord 0 and its per-geometry table at +0xB0, layout version 3 and 0x70
/// bytes, the geometry's run two box elements; where the table lies.
fn tabled() -> (Rpf9Sections, usize) {
    tabled_with(Vec::new())
}

/// [`tabled`] with `more` streams beside the positions and texcoord 0.
fn tabled_with(more: Vec<Stream>) -> (Rpf9Sections, usize) {
    let (mut img, mut phys, parts) = drawable([1.0, 1.0, 0.0]);
    let mut streams = vec![float_positions(), uvs_at(28)];
    streams.extend(more);
    put_vertex_block(&mut img, &mut phys, &parts, 3, streams, None);
    let densities = img.alloc(16);
    for (k, x) in DENSITY.iter().enumerate() {
        img.put(densities + 4 * k, &x.to_le_bytes());
    }
    let elements = img.alloc(2 * 0x50);
    img.bytes[elements..elements + 2 * 0x50].fill(0xAB);
    let rows = [
        densities,
        range(&mut img, 0, 1),
        range(&mut img, 0, 1),
        range(&mut img, 0, 2),
        elements,
    ];
    let table = img.alloc(0x70);
    for (i, (row, count)) in rows.iter().zip([4u16, 1, 1, 1, 2]).enumerate() {
        img.ptr(table + 16 * i, *row);
        img.u16(table + 16 * i + 8, count);
        img.u16(table + 16 * i + 0x0A, count);
    }
    img.ptr(parts.root + 0xB0, table);
    img.bytes[parts.root + 0xB8] = 3;
    let map = img.alloc(0x30);
    (img.bytes[map + 8], img.bytes[map + 9]) = (2, 2);
    img.ptr(0x08, map);
    let sections = Rpf9Sections {
        form: Rpf9Form::BlockMapped,
        virtual_section: img.bytes,
        physical: phys,
    };
    (sections, table)
}

fn geometry_in(s: &Rpf9Sections) -> Geometry {
    let mut d = read_drawable(&s.virtual_section, Some(&s.physical)).expect("the drawable reads");
    let mut models = d.levels[0].take().expect("level 0");
    (models.remove(0).geometries.remove(0)).expect("the geometry reads")
}

#[test]
fn a_replaced_mesh_takes_one_box_round_its_vertices_and_the_density_the_rule_gives() {
    let (sections, table) = tabled();
    assert_eq!(geometry_in(&sections).vertices.uvs, [(28, UVS.to_vec())]);
    let positions = vec![
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 2.0, 0.0],
        [0.0, 2.0, 0.5],
    ];
    let edit = GeometryEdit {
        positions: positions.clone(),
        // A quarter of each face's texcoord area again, at four times the world area: ratio 16.
        uvs: vec![(28, vec![[0.0, 0.0], [0.5, 0.0], [0.5, 0.5], [0.0, 0.5]])],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        ..GeometryEdit::default()
    };
    let mut written = sections.clone();
    let w = write_geometry(&mut written, Rpf9Role::Drawable, None, AT, &edit).expect("written");
    assert!(w.table_rederived);
    assert_eq!(geometry_in(&written).vertex_count, 4);

    let v = &written.virtual_section;
    let row = |i: usize| (target(v, table + 16 * i), u16_in(v, table + 16 * i + 8));
    // Word 0: the new ratio times the power of 4 the stored word stood at over the old one.
    let world: f64 = 4.0 + 18f64.sqrt();
    let wanted = (world / 0.5 * 16.0) as f32;
    let words: Vec<f32> = (0..4).map(|k| f32_in(v, row(0).0 + 4 * k)).collect();
    assert_eq!(words, [wanted, 7.0, 7.0, 7.0]);

    // Row 4: the run of two is one element that holds every vertex, and the ranges follow.
    let (row4, count) = row(4);
    assert_eq!((count, u16_in(v, table + 16 * 4 + 0x0A)), (1, 1));
    let (row3, _) = row(3);
    assert_eq!((u16_in(v, row3), u16_in(v, row3 + 2)), (0, 1));
    let lane = |o: usize| std::array::from_fn::<f32, 4, _>(|a| f32_in(v, row4 + o + 4 * a));
    let (min, max) = (lane(0), lane(0x10));
    let axes = [lane(0x20), lane(0x30), lane(0x40)];
    for p in &positions {
        for (a, axis) in axes.iter().enumerate() {
            let along: f32 = (0..3).map(|k| p[k] * axis[k]).sum();
            assert!((min[a]..=max[a]).contains(&along), "{p:?} on axis {a}");
        }
    }
    assert_eq!(&min[..3], &[0.0, 0.0, 0.0]);
    assert_eq!(&max[..3], &[2.0, 2.0, 0.5]);
    assert!(v[row4 + 0x50..row4 + 0xA0].iter().all(|b| *b == 0));
}

const H: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// [`tabled`] with the geometry's run one element: [`TRIANGLE_AT`]'s box on axes turned 45 degrees
/// about z, axis 1's `w` 0.5; where the element lies.
fn turned_box(s: &mut Rpf9Sections, table: usize) -> usize {
    let v = &mut s.virtual_section;
    let row3 = target(v, table + 0x30);
    v[row3 + 2..row3 + 4].copy_from_slice(&1u16.to_le_bytes());
    for o in [0x48, 0x4A] {
        v[table + o..table + o + 2].copy_from_slice(&1u16.to_le_bytes());
    }
    let row4 = target(v, table + 0x40);
    let lanes = [
        0.0, -H, 0.0, 0.0, H, H, 0.0, 0.0, H, H, 0.0, 0.0, -H, H, 0.0, 0.5, 0.0, 0.0, 1.0, 0.0,
    ];
    for (k, x) in lanes.iter().enumerate() {
        v[row4 + 4 * k..row4 + 4 * k + 4].copy_from_slice(&f32::to_le_bytes(*x));
    }
    row4
}

/// [`TRIANGLE_AT`] with its second vertex moved to x = 2, over the same triangle.
fn moved(s: &Rpf9Sections) -> GeometryEdit {
    let g = geometry_in(s);
    let mut positions = g.positions.as_ref().expect("positions").clone();
    positions[1] = [2.0, 0.0, 0.0];
    GeometryEdit {
        positions,
        triangles: g.triangles.clone(),
        ..GeometryEdit::default()
    }
}

#[test]
fn an_older_table_layout_is_refused_by_name_and_nothing_is_written() {
    let (mut sections, table) = tabled();
    turned_box(&mut sections, table);
    // The drawable's root is the image's first record.
    assert_eq!(target(&sections.virtual_section, 0xB0), table);
    sections.virtual_section[0xB8] = 2;
    let edit = moved(&sections);
    let mut written = sections.clone();
    let refused = write_geometry(&mut written, Rpf9Role::Drawable, None, AT, &edit)
        .expect_err("refused")
        .to_string();
    assert!(refused.contains("before version 3"), "{refused}");
    assert_eq!(written, sections);

    // An edit that changes nothing the table derives from leaves the table, and writes.
    let g = geometry_in(&sections);
    let same = GeometryEdit {
        positions: g.positions.as_ref().expect("positions").clone(),
        triangles: g.triangles.clone(),
        ..GeometryEdit::default()
    };
    let w = write_geometry(&mut written, Rpf9Role::Drawable, None, AT, &same).expect("written");
    assert!(!w.table_rederived);
}
