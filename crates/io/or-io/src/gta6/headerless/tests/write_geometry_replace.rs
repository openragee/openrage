use super::*;
use crate::container::rpf::{Rpf9Form, Rpf9Role, Rpf9Sections};

const AT: GeometryAt = GeometryAt {
    level: 0,
    model: 0,
    geometry: 0,
};
/// Texcoord 0 of [`TRIANGLE_AT`]: a quarter of the world area, so the area ratio is 4.
const UVS: [[f32; 2]; 3] = [[0.0, 0.0], [0.5, 0.0], [0.0, 0.5]];
/// Row 0 as stored: word 0 within 5 % of 16 times the ratio, the others 0 as for channels the
/// geometry does not declare.
const DENSITY: [f32; 4] = [4.0 * 16.0 * 1.02, 0.0, 0.0, 0.0];

fn f32_in(v: &[u8], at: usize) -> f32 {
    f32::from_bits(u32_at(v, at))
}

fn target(v: &[u8], at: usize) -> usize {
    u64_at(v, at) as usize & 0x0FFF_FFFF
}

/// A `(first, end)` range.
fn range(img: &mut Image, first: u16, end: u16) -> usize {
    let at = img.alloc(4);
    img.u16(at, first);
    img.u16(at + 2, end);
    at
}

/// [`drawable`] with texcoord 0 and a table of layout version 3 at +0xB0, 0x70 bytes, the
/// geometry's run one element on the section's axes round [`TRIANGLE_AT`] whose +0x0C holds
/// `w`; the sections, the root and where the table lies.
fn tabled(w: u32) -> (Rpf9Sections, usize, usize) {
    let (mut img, mut phys, parts) = drawable([1.0, 1.0, 0.0]);
    let uv = Stream {
        channel: 28,
        code: 0x10,
        size: 8,
        bytes: UVS.iter().flatten().flat_map(|x| x.to_le_bytes()).collect(),
    };
    put_vertex_block(
        &mut img,
        &mut phys,
        &parts,
        3,
        vec![float_positions(), uv],
        None,
    );
    let densities = img.alloc(16);
    for (k, x) in DENSITY.iter().enumerate() {
        img.put(densities + 4 * k, &x.to_le_bytes());
    }
    let element = img.alloc(0x50);
    let lanes = [
        0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0,
        1.0, 0.0f32,
    ];
    for (k, x) in lanes.iter().enumerate() {
        img.put(element + 4 * k, &x.to_le_bytes());
    }
    img.u32(element + 0x0C, w);
    let rows = [
        densities,
        range(&mut img, 0, 1),
        range(&mut img, 0, 1),
        range(&mut img, 0, 1),
        element,
    ];
    let table = img.alloc(0x70);
    for (i, (row, count)) in rows.iter().zip([4u16, 1, 1, 1, 1]).enumerate() {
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
    (sections, parts.root, table)
}

fn geometry_in(s: &Rpf9Sections) -> Geometry {
    let mut d = read_drawable(&s.virtual_section, Some(&s.physical)).expect("the drawable reads");
    let mut models = d.levels[0].take().expect("level 0");
    (models.remove(0).geometries.remove(0)).expect("the geometry reads")
}

fn as_held(s: &Rpf9Sections) -> GeometryEdit {
    let g = geometry_in(s);
    GeometryEdit {
        positions: g.positions.as_ref().expect("positions").clone(),
        uvs: g.vertices.uvs.clone(),
        triangles: g.triangles.clone(),
        ..GeometryEdit::default()
    }
}

fn replaced(
    s: &mut Rpf9Sections,
    edit: &GeometryEdit,
) -> std::result::Result<GeometryReplaced, GeometryReplaceError> {
    replace_geometry(s, Rpf9Role::Drawable, None, AT, edit)
}

#[test]
fn a_geometry_replaced_by_itself_is_the_body_it_was_byte_for_byte() {
    let (sections, _, _) = tabled(0);
    let mut written = sections.clone();
    let done = replaced(&mut written, &as_held(&sections)).expect("replaced");
    assert_eq!(written, sections);
    assert!(!done.written.table_rederived);
    let streamed = done.streamed.expect("a table");
    assert_eq!(
        (streamed.version, streamed.place, streamed.element),
        (3, 0, 0)
    );
    assert!(!streamed.unstreamed);
}

#[test]
fn a_replaced_geometry_reopens_with_its_new_counts_box_and_density() {
    let (sections, _, table) = tabled(0);
    let positions = vec![
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 2.0, 0.0],
        [0.0, 2.0, 0.5],
    ];
    let edit = GeometryEdit {
        positions: positions.clone(),
        uvs: vec![(28, vec![[0.0, 0.0], [0.5, 0.0], [0.5, 0.5], [0.0, 0.5]])],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        ..GeometryEdit::default()
    };
    let mut written = sections.clone();
    let done = replaced(&mut written, &edit).expect("replaced");
    assert!(done.written.triangles_rebuilt && done.written.table_rederived);
    assert!(done.written.root_reboxed);

    let g = geometry_in(&written);
    assert_eq!(g.vertex_count, 4);
    assert_eq!(g.triangles, edit.triangles);
    assert_eq!(g.positions.as_ref().expect("positions"), &positions);
    let d = read_drawable(&written.virtual_section, Some(&written.physical)).expect("it reads");
    assert_eq!((d.box_min, d.box_max), ([0.0; 3], [2.0, 2.0, 0.5]));

    // Row 0's word 0: the new world area over texcoord area, at the power of 4 the stored word
    // stood at; the words of channels the geometry does not declare kept.
    let v = &written.virtual_section;
    let row0 = target(v, table);
    let world: f64 = 4.0 + 18f64.sqrt();
    let wanted = (world / 0.5 * 16.0) as f32;
    let words: Vec<f32> = (0..4).map(|k| f32_in(v, row0 + 4 * k)).collect();
    assert_eq!(words, [wanted, 0.0, 0.0, 0.0]);
    let row4 = target(v, table + 0x40);
    assert_ne!(u32_at(v, row4 + 0x0C), 0xFF);
    assert!(!done.streamed.expect("a table").unstreamed);
}

#[test]
fn an_older_table_layout_is_refused_by_name_and_nothing_is_written() {
    let (mut sections, root, _) = tabled(0);
    sections.virtual_section[root + 0xB8] = 2;
    let before = sections.clone();
    let mut edit = as_held(&sections);
    edit.positions[1] = [2.0, 0.0, 0.0];
    let refused = replaced(&mut sections, &edit).expect_err("refused");
    assert!(
        matches!(refused, GeometryReplaceError::OldTable(2)),
        "{refused}"
    );
    assert!(
        refused.to_string().contains("layout version 2"),
        "{refused}"
    );
    assert_eq!(sections, before);
}

#[test]
fn a_first_element_left_holding_0xff_is_refused_as_out_of_streaming() {
    let (mut sections, _, _) = tabled(0xFF);
    let before = sections.clone();
    // A moved vertex over the same triangle re-extends the element and keeps its +0x0C.
    let mut edit = as_held(&sections);
    edit.positions[1] = [2.0, 0.0, 0.0];
    let refused = replaced(&mut sections, &edit).expect_err("refused");
    assert!(
        matches!(refused, GeometryReplaceError::Unstreamed),
        "{refused}"
    );
    assert_eq!(sections, before);

    // Held at 0, the same edit writes.
    let (mut sections, _, _) = tabled(0);
    replaced(&mut sections, &edit).expect("written");
    assert_eq!(
        geometry_in(&sections).positions.expect("read")[1],
        [2.0, 0.0, 0.0]
    );

    // A mesh that leaves the element, whose run is rewritten, is refused the same.
    let (mut sections, _, _) = tabled(0xFF);
    let before = sections.clone();
    let wide = GeometryEdit {
        positions: vec![[0.0; 3], [2.0, 0.0, 0.0], [2.0, 2.0, 0.0], [0.0, 2.0, 0.5]],
        uvs: vec![(28, vec![[0.0, 0.0], [0.5, 0.0], [0.5, 0.5], [0.0, 0.5]])],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        ..GeometryEdit::default()
    };
    let refused = replaced(&mut sections, &wide).expect_err("refused");
    assert!(
        matches!(refused, GeometryReplaceError::Unstreamed),
        "{refused}"
    );
    assert_eq!(sections, before);
}

#[test]
fn a_table_that_places_no_row_for_the_geometry_is_refused() {
    let (mut sections, _, table) = tabled(0);
    let v = &mut sections.virtual_section;
    v[table + 16 + 8..table + 16 + 0x0C].fill(0);
    let refused = replaced(&mut sections, &GeometryEdit::default()).expect_err("refused");
    assert!(
        matches!(refused, GeometryReplaceError::Unplaced(_)),
        "{refused}"
    );
}

#[test]
fn a_mesh_past_the_vertex_list_s_65536_is_refused_and_not_cut() {
    let (mut sections, _, _) = tabled(0);
    let edit = GeometryEdit {
        positions: vec![[0.0; 3]; 0x1_0001],
        triangles: vec![[0, 1, 2]],
        ..GeometryEdit::default()
    };
    let refused = replaced(&mut sections, &edit).expect_err("refused");
    assert!(
        matches!(refused, GeometryReplaceError::TooManyVertices(0x1_0001)),
        "{refused}"
    );
}
