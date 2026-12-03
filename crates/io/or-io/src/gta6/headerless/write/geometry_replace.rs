//! One geometry of a drawable replaced whole, held to what the game's texture streamer reads of
//! the drawable's per-geometry table at +0xB0: the table's layout version (the low byte of the
//! root's word at +0xB8), the geometry's place found through rows 1, 2 and 3, and the `u32` at
//! +0x0C of the geometry's first row 4 element, where 0xFF takes the geometry out of streaming.

use super::super::bytes::{sections as bounded, Bytes};
use super::super::dictionary::entry_of;
use super::super::HeaderlessError;
use super::geometry::{
    write_geometry, GeometryAt, GeometryEdit, GeometryWriteError, GeometryWritten,
};
use crate::container::rpf::{Rpf9Role, Rpf9Sections};

/// A geometry's vertex list holds u16 entries, so it names at most this many vertices.
const VERTEX_LIST: usize = 0x1_0000;
/// The oldest table layout whose row 0 holds four words per geometry.
const TABLE_VERSION: u8 = 3;
/// A row 4 element's bytes.
const ELEMENT: usize = 0x50;
/// The word at an element's +0x0C that removes its geometry from texture streaming.
const UNSTREAMED: u32 = 0xFF;

/// Why one geometry is not replaced.
#[derive(Debug, thiserror::Error)]
pub enum GeometryReplaceError {
    #[error(transparent)]
    Write(#[from] GeometryWriteError),
    #[error(transparent)]
    Read(#[from] HeaderlessError),
    #[error(
        "the mesh holds {0} vertices, past the 65,536 a geometry's 16-bit vertex list names: a \
         geometry replace does not cut a mesh into more geometries"
    )]
    TooManyVertices(usize),
    #[error(
        "the drawable's per-geometry table is layout version {0}, an older layout in which row 3 \
         ranges over row 0, which no writer of OpenRage writes"
    )]
    OldTable(u8),
    #[error("the drawable's per-geometry table places no row for the geometry: {0}")]
    Unplaced(#[source] HeaderlessError),
    #[error(
        "the geometry's first row 4 element would hold 0xFF at +0x0C, which takes the geometry \
         out of texture streaming"
    )]
    Unstreamed,
}

/// What the texture streamer finds of a geometry in its drawable's per-geometry table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Streamed {
    /// The table's layout version.
    pub version: u8,
    /// The geometry's place among every geometry of the drawable in level order.
    pub place: usize,
    /// Its first row 4 element.
    pub element: usize,
    /// Whether that element's `u32` at +0x0C is 0xFF.
    pub unstreamed: bool,
}

/// What a geometry replace wrote: the geometry writer's account, and the table's place after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeometryReplaced {
    pub written: GeometryWritten,
    /// `None` for a drawable with no per-geometry table.
    pub streamed: Option<Streamed>,
}

/// Where the drawable a body of `role` holds starts: its own, its fragment's or entry `code`'s.
fn root_of(v: Bytes, role: Rpf9Role, code: Option<u32>) -> Result<usize, HeaderlessError> {
    match (role, code) {
        (Rpf9Role::Drawable, None) => Ok(0),
        (Rpf9Role::DrawableWithBound, None) => v.to("drawable", 0x18),
        (Rpf9Role::Dictionary, Some(code)) => entry_of(v, code)?.ok_or(
            HeaderlessError::NotInPlace("no entry of the dictionary has that code"),
        ),
        _ => Err(HeaderlessError::NotInPlace(
            "the resource holds no drawable there",
        )),
    }
}

/// The table's place for geometry `at` of the drawable at `root`, found as the streamer finds it:
/// `row2[row1[level].first + model].first + geometry`, then that place's first element in row 3;
/// each step refused past its row's count. `Ok(None)` where the drawable has no table.
fn walk(v: Bytes, root: usize, at: GeometryAt) -> Result<Option<Streamed>, HeaderlessError> {
    let Some(table) = v.ptr("per-geometry table", root + 0xB0)? else {
        return Ok(None);
    };
    let version = v.u8("per-geometry table's version", root + 0xB8)?;
    let row = |r: usize| -> Result<(usize, usize), HeaderlessError> {
        let count = usize::from(v.u16("table row's count", table + 16 * r + 0x08)?);
        let array = match count {
            0 => 0,
            _ => v.to("table row", table + 16 * r)?,
        };
        Ok((array, count))
    };
    let first = |(array, count): (usize, usize), k: usize, what: &'static str| {
        if k >= count {
            return Err(HeaderlessError::IndexPastCount {
                what,
                index: k as u64,
                count: count as u64,
            });
        }
        v.u16(what, array + 4 * k).map(usize::from)
    };
    let model = first(row(1)?, at.level, "level slot in row 1")? + at.model;
    let place = first(row(2)?, model, "model in row 2")? + at.geometry;
    let element = first(row(3)?, place, "geometry in row 3")?;
    let (row4, count) = row(4)?;
    if element >= count {
        return Err(HeaderlessError::IndexPastCount {
            what: "element in row 4",
            index: element as u64,
            count: count as u64,
        });
    }
    let word = v.u32(
        "row 4 element's word at +0x0C",
        row4 + ELEMENT * element + 0x0C,
    )?;
    Ok(Some(Streamed {
        version,
        place,
        element,
        unstreamed: word == UNSTREAMED,
    }))
}

/// What the texture streamer finds of geometry `at` of a drawable; `None` where it has no table.
pub fn streamed_geometry(
    virtual_section: &[u8],
    role: Rpf9Role,
    code: Option<u32>,
    at: GeometryAt,
) -> Result<Option<Streamed>, HeaderlessError> {
    bounded(virtual_section, None, |v, _| {
        walk(v, root_of(v, role, code)?, at)
    })
}

/// Geometry `at` replaced whole from `edit`, in the declaration, material and level it holds.
// Refused where the per-geometry table is of an older layout, places no row for the geometry, or
// would leave it out of texture streaming; a refusal leaves the sections as they were.
pub fn replace_geometry(
    sections: &mut Rpf9Sections,
    role: Rpf9Role,
    code: Option<u32>,
    at: GeometryAt,
    edit: &GeometryEdit,
) -> Result<GeometryReplaced, GeometryReplaceError> {
    let n = edit.positions.len();
    if n > VERTEX_LIST {
        return Err(GeometryReplaceError::TooManyVertices(n));
    }
    let placed = |s: &Rpf9Sections| -> Result<Option<Streamed>, GeometryReplaceError> {
        let root = bounded(&s.virtual_section, None, |v, _| root_of(v, role, code))?;
        bounded(&s.virtual_section, None, |v, _| walk(v, root, at))
            .map_err(GeometryReplaceError::Unplaced)
    };
    if let Some(table) = placed(sections)? {
        if table.version < TABLE_VERSION {
            return Err(GeometryReplaceError::OldTable(table.version));
        }
        // A geometry the game keeps out of streaming is refused whatever the write would do, as a
        // rewritten run of row 4 could put it back in.
        if table.unstreamed {
            return Err(GeometryReplaceError::Unstreamed);
        }
    }
    let mut out = sections.clone();
    let written = write_geometry(&mut out, role, code, at, edit)?;
    let streamed = placed(&out)?;
    if streamed.is_some_and(|s| s.unstreamed) {
        return Err(GeometryReplaceError::Unstreamed);
    }
    *sections = out;
    Ok(GeometryReplaced { written, streamed })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAG: u64 = 0x5000_0000;

    fn put(v: &mut [u8], at: usize, bytes: &[u8]) {
        v[at..at + bytes.len()].copy_from_slice(bytes);
    }

    /// A root whose table has two level slots (two models, then one) of 2, 1 and 3 geometries,
    /// each geometry's run of row 4 two elements; the game's walk read over it.
    fn table(version: u8) -> Vec<u8> {
        let (table, row1, row2, row3, row4) = (0x100, 0x200, 0x220, 0x240, 0x300);
        let mut v = vec![0u8; row4 + ELEMENT * 12];
        put(&mut v, 0xB0, &(TAG + table as u64).to_le_bytes());
        v[0xB8] = version;
        let pairs = |v: &mut Vec<u8>, at: usize, list: &[(u16, u16)]| {
            for (k, (a, b)) in list.iter().enumerate() {
                put(v, at + 4 * k, &[a.to_le_bytes(), b.to_le_bytes()].concat());
            }
        };
        pairs(&mut v, row1, &[(0, 2), (2, 3)]);
        pairs(&mut v, row2, &[(0, 2), (2, 3), (3, 6)]);
        let runs: Vec<(u16, u16)> = (0..6).map(|g| (2 * g, 2 * g + 2)).collect();
        pairs(&mut v, row3, &runs);
        for (r, (array, count)) in [(0, 24), (row1, 2), (row2, 3), (row3, 6), (row4, 12)]
            .into_iter()
            .enumerate()
        {
            if array != 0 {
                put(&mut v, table + 16 * r, &(TAG + array as u64).to_le_bytes());
            }
            put(&mut v, table + 16 * r + 8, &(count as u16).to_le_bytes());
        }
        v
    }

    fn at(level: usize, model: usize, geometry: usize) -> GeometryAt {
        GeometryAt {
            level,
            model,
            geometry,
        }
    }

    #[test]
    fn the_walk_finds_each_geometry_at_its_place_in_level_order_and_its_first_element() {
        let v = table(3);
        let mut place = 0;
        for (level, models) in [vec![2usize, 1], vec![3]].iter().enumerate() {
            for (model, count) in models.iter().enumerate() {
                for geometry in 0..*count {
                    let here = at(level, model, geometry);
                    let s = streamed_geometry(&v, Rpf9Role::Drawable, None, here)
                        .expect("it walks")
                        .expect("a table");
                    assert_eq!((s.version, s.place, s.element), (3, place, 2 * place));
                    assert!(!s.unstreamed);
                    place += 1;
                }
            }
        }
        let past = streamed_geometry(&v, Rpf9Role::Drawable, None, at(2, 0, 0));
        let in_row_1 = |what: &str| what.contains("row 1");
        assert!(
            matches!(past, Err(HeaderlessError::IndexPastCount { what, .. }) if in_row_1(what)),
            "{past:?}"
        );
    }

    #[test]
    fn a_first_element_holding_0xff_at_0x0c_is_out_of_streaming_and_a_later_one_is_not() {
        let mut v = table(3);
        let row4 = 0x300;
        put(&mut v, row4 + ELEMENT * 3 + 0x0C, &UNSTREAMED.to_le_bytes());
        let first = |v: &[u8], g| {
            streamed_geometry(v, Rpf9Role::Drawable, None, at(0, 0, g))
                .expect("it walks")
                .expect("a table")
        };
        // Element 3 is the second of geometry 1's run, which the streamer does not read.
        assert!(!first(&v, 1).unstreamed);
        put(&mut v, row4 + ELEMENT * 2 + 0x0C, &UNSTREAMED.to_le_bytes());
        assert!(first(&v, 1).unstreamed);
        let mut bare = v.clone();
        bare[0xB0..0xB8].fill(0);
        let none = streamed_geometry(&bare, Rpf9Role::Drawable, None, at(0, 0, 0));
        assert!(matches!(none, Ok(None)), "{none:?}");
    }
}
