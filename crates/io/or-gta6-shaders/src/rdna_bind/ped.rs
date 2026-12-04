//! The textures a ped's pixel program picks from the heap by the numbers of its component's
//! buffer, and that buffer: what the renderer fills them from is the component's, by name.

use or_io::gta5::shaders::sgd5::Sgd5Table;
use or_io::gta6::hash::name_hash32;

use super::frame_records::RECORDS as WIND_FIELDS;
use super::ped_layers::DECORATION;
use super::shading::Feed;
use super::{join, numbered, Class, Join, Place, Record};
use crate::dxil::ShaderKind;
use crate::rdna::{Index, IndexSource, Resource, ResourceKind};

/// The constant buffer of 48 bytes the game fills from a ped's component for each draw.
pub const COMPONENT: u32 = 0xF6C3_FF80;
/// The image instruction's dimension field of a two-dimensional array: the three picked
/// textures are arrays.
const DIM_2D_ARRAY: u8 = 5;
/// The same field of a plain two-dimensional texture: the two decoration textures are.
const DIM_2D: u8 = 1;
/// The bytes of the decoration buffer whose numbers pick its mask and its material's texture.
// A component with no decoration object of its own, and no kind that takes a global one, is
// bound 48 bytes of noughts: both numbers nought, which the pixel program samples neither of.
const DECORATION_PICKS: [u32; 2] = [0, 8];
/// A number shifted by this reaches its heap entry.
const ENTRY_SHIFT: u8 = 5;

/// The texture a number of the component's buffer names, by the byte the number is at: dwords 9,
/// 10 and 11 are the component's wrinkle mask, wrinkle index and wrinkle map.
// Dword 8 is the one the pixel program tests first: the three are sampled only where it is not
// negative, and the game sets it to -1 for a component with no wrinkle map.
const PICKED: [(u32, u32); 3] = [
    (36, name_hash32(b"wrinkleMask")),
    (40, name_hash32(b"wrinkleIndex")),
    (44, name_hash32(b"wrinkle")),
];

/// What fills the texture `resource` a `kind` program picks from the heap by a number of the
/// component's buffer (the component's texture of that name) or of its decoration buffer (the
/// heap's blank first entry, which the numbers at rest pick); `None` for any other pick.
pub fn picked(
    resource: &Resource,
    kind: ShaderKind,
    records: &[Record],
    table: &Sgd5Table,
) -> Option<Feed> {
    if resource.count.is_some() {
        return None;
    }
    let ResourceKind::Texture { dim, .. } = resource.kind else {
        return None;
    };
    let at = resource.at.as_ref()?;
    let draw = records.iter().find(|r| r.class == Class::RootConstants)?;
    let user = |register: u8| match numbered(Place::Words { root: register }, kind) {
        Place::Words { root } => root,
        _ => register,
    };
    // The heap is the table the third dword of a draw points at.
    if !at.path.is_empty() || user(at.root) != draw.root.wrapping_add(2) {
        return None;
    }
    let Some(Index {
        source:
            IndexSource::Data {
                buffer,
                offset,
                plus: None,
            },
        shift: ENTRY_SHIFT,
    }) = &at.index
    else {
        return None;
    };
    if !buffer.path.is_empty() || buffer.index.is_some() {
        return None;
    }
    let place = Place::Table {
        root: buffer.root,
        offset: buffer.offset,
    };
    let Join::Named { record, named } = join(numbered(place, kind), records, table) else {
        return None;
    };
    if record.class != Class::Cbv {
        return None;
    }
    match (named.name_hash, dim) {
        (COMPONENT, DIM_2D_ARRAY) => (PICKED.iter())
            .find_map(|(byte, name)| (byte == offset).then_some(Feed::PedTexture(*name))),
        (DECORATION, DIM_2D) if DECORATION_PICKS.contains(offset) => Some(Feed::Blank),
        _ => None,
    }
}

/// What fills the array of textures a mesh program whose package states no dwords of a draw
/// picks by a number it computes, where its table names the wind field records: the heap, which
/// a field's record numbers its map in.
// The pick lies in the walk of the wind fields, as many as dword 0 of the frame's wind
// constants states, nought at rest (`frame_records::AT_REST`), so the walk runs no turn.
pub fn wind_field_maps(
    resource: &Resource,
    kind: ShaderKind,
    records: &[Record],
    table: &Sgd5Table,
) -> Option<Feed> {
    let ResourceKind::Texture { dim, .. } = resource.kind else {
        return None;
    };
    let at = resource.at.as_ref()?;
    let computed = matches!(
        at.index,
        Some(Index {
            source: IndexSource::Runtime { .. },
            ..
        })
    );
    let drawn = records.iter().any(|r| r.class == Class::RootConstants);
    let fields = table.resources.iter().any(|r| r.name_hash == WIND_FIELDS);
    let heap = kind == ShaderKind::Mesh && resource.count.is_some() && at.path.is_empty();
    (heap && computed && !drawn && fields).then_some(Feed::Heap { dim })
}
