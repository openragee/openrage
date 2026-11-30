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
