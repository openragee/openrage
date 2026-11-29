//! The 16 lanes of a BC6H body from its blocks: lane 15 names each block's mode in the format's
//! order and its partition, which no table stands between.

use std::sync::OnceLock;

use super::super::bc6h::{shapes, write, Shape, FIELDS, HALF};
use super::super::bptc::{anchors, place};
use super::{backs, cost, split, zigzag, EncodeError, WINDOW};

/// The earlier blocks kept, as many as a reference reaches.
const KEPT: usize = 256;
/// The lanes of the four rows of indices.
const INDEX_LANES: [usize; 4] = [11, 12, 13, 14];

/// Where a mode's block stores what, as the decoder writes a block: the bits of its header and
/// their values, the place of each bit of a field (or of the partition, field [`FIELDS`]), and
/// where its indices start.
struct Bits {
    header_mask: u128,
    header: u128,
    fields: Vec<(u32, usize, u32)>,
    indices_from: u32,
}

/// [`Bits`] of `shape`, found by writing a block with one bit set at a time.
fn probed(shape: &Shape) -> Bits {
    let indices = [0u8; 16];
    let plain = u128::from_le_bytes(write(shape, &[0; FIELDS], 0, &indices));
    let (mut fields, mut touched) = (Vec::new(), 0u128);
    let mut note = |written: [u8; 16], field: usize, bit: u32| {
        let moved = u128::from_le_bytes(written) ^ plain;
        if moved.count_ones() == 1 {
            fields.push((moved.trailing_zeros(), field, bit));
            touched |= moved;
        }
    };
    for field in 0..FIELDS {
        let depth = shape.depth(field);
        for bit in 0..depth {
            let mut probe = [0u16; FIELDS];
            probe[field] = 1 << (16 - depth + bit);
            note(write(shape, &probe, 0, &indices), field, bit);
        }
    }
    for bit in 0..5 {
        note(write(shape, &[0; FIELDS], 1 << bit, &indices), FIELDS, bit);
    }
    // An anchor's top bit is not stored, and each region has one anchor.
    let indices_from = 128 - (16 * shape.index_depth() - shape.regions as u32);
    let header_mask = !(touched | u128::MAX << indices_from);
    Bits {
        header_mask,
        header: plain & header_mask,
        fields,
        indices_from,
    }
}

/// [`Bits`] of each mode, in the format's order.
fn bits() -> &'static [Bits] {
    static KEPT_BITS: OnceLock<Vec<Bits>> = OnceLock::new();
    KEPT_BITS.get_or_init(|| shapes().iter().map(probed).collect())
}

/// A BC6H block's mode, its fields each left-aligned in 16 bits, its partition and its indices;
/// `None` for a block of a mode the format reserves, or whose bits the decoder would not write
/// back as they are.
pub(super) fn parse(block: &[u8; 16]) -> Option<(usize, [u16; FIELDS], usize, [u8; 16])> {
    let word = u128::from_le_bytes(*block);
    let (mode, bits) =
        (bits().iter().enumerate()).find(|(_, bits)| word & bits.header_mask == bits.header)?;
    let shape = &shapes()[mode];
    let (mut fields, mut partition) = ([0u16; FIELDS], 0usize);
    for &(at, field, bit) in &bits.fields {
        let set = ((word >> at) & 1) as u16;
        match fields.get_mut(field) {
            Some(value) => *value |= set << (16 - shape.depth(field) + bit),
            None => partition |= usize::from(set) << bit,
        }
    }
    let anchors = anchors(shape.regions, partition);
    let depth = shape.index_depth();
    let mut at = bits.indices_from;
    let indices = std::array::from_fn(|pixel| {
        let width = depth - u32::from(anchors.contains(&pixel));
        let index = ((word >> at) & ((1u128 << width) - 1)) as u8;
        at += width;
        index
    });
    (write(shape, &fields, partition, &indices) == *block)
        .then_some((mode, fields, partition, indices))
}

/// What the decoder holds of a block once it is rebuilt: its fields, each left-aligned in 16 bits, and its indices, left-aligned in 4.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Held {
    pub(super) fields: [u16; FIELDS],
    pub(super) first: [u8; 16],
}

/// What the decoder holds of a block of `shape` with `fields` and `indices`: a block of one
/// region leaves its other end as the second region's last end and its base as the first, whole
/// where its ends are not differences, else the low bits of a difference's width, the top one of
/// them flipped.
pub(super) fn held(shape: &Shape, fields: &[u16; FIELDS], indices: &[u8; 16]) -> Held {
    let mut held = [0u16; FIELDS];
    for (field, &given) in fields.iter().enumerate() {
        held[field] = match shape.depth(field) {
            0 => {
                let channel = field % 3;
                let (source, cut) = match (field >= 9, shape.transformed) {
                    (true, _) => (3 + channel, None),
                    (false, false) => (channel, None),
                    (false, true) => (channel, Some(shape.base - shape.depth(3 + channel))),
                };
                match cut {
                    Some(cut) => (held[source] << cut) ^ HALF,
                    None => held[source],
                }
            }
            _ => given,
        };
    }
    let shift = 4 - shape.index_depth();
    Held {
        fields: held,
        first: indices.map(|index| index << shift),
    }
}

/// The lanes that rebuild BC6H `blocks`.
pub(super) fn lanes(blocks: &[u8]) -> Result<Vec<Vec<u16>>, EncodeError> {
    let (blocks, _) = blocks.as_chunks::<16>();
    let mut lanes = vec![vec![0u16; 2 * blocks.len()]; 16];
    let mut kept = vec![Held::default(); KEPT];
    for (at, block) in blocks.iter().enumerate() {
        let (mode, fields, partition, indices) = parse(block).ok_or(EncodeError::Block {
            kind: 6,
            block: at,
            why: "is of a mode the BC6H format reserves, or holds bits its mode does not \
                      write back as it reads them",
        })?;
        let shape = &shapes()[mode];
        let target = held(shape, &fields, &indices);
        let earlier = |back: usize| (back > 0).then(|| &kept[(at - back) % KEPT]);

        // Each field's difference from the block `back` names, or from the top bit alone.
        let field_symbol = |back: usize, field: usize| -> Option<u16> {
            let depth = shape.depth(field);
            (depth > 0).then(|| {
                let shift = 16 - depth;
                let keep = (0xFFFFu32 << shift) as u16;
                let from = earlier(back).map_or(HALF, |held| held.fields[field]) & keep;
                zigzag(
                    u32::from(target.fields[field].wrapping_sub(from) >> shift),
                    depth,
                )
            })
        };
        let end_back = (0..=at.min(WINDOW))
            .min_by_key(|&back| {
                (0..FIELDS)
                    .filter_map(|field| field_symbol(back, field))
                    .map(cost)
                    .sum::<u32>()
            })
            .unwrap_or(0);

        let depth = shape.index_depth();
        let shift = 4 - depth;
        let keep = (0xFu8 << shift) & 0xF;
        // Each index's difference from the block `back` names, or from half its range.
        let index_symbol = |back: usize, pixel: usize| -> u16 {
            let from = earlier(back).map_or(8, |held| held.first[pixel] & keep);
            let moved = (target.first[pixel].wrapping_sub(from) & 0xF) >> shift;
            zigzag(u32::from(moved), depth)
        };
        let index_back = (0..=at.min(WINDOW))
            .min_by_key(|&back| {
                (0..16)
                    .map(|pixel| cost(index_symbol(back, pixel)))
                    .sum::<u32>()
            })
            .unwrap_or(0);

        let (a, b) = (2 * at, 2 * at + 1);
        let [(moved0, moved1), (back0, back1)] = backs(end_back, index_back);
        (lanes[0][a], lanes[0][b]) = (moved0, moved1);
        (lanes[1][a], lanes[1][b]) = (back0, back1);
        let named = if shape.regions == 2 { partition } else { 0 };
        (lanes[15][a], lanes[15][b]) = (mode as u16, named as u16);
        for field in 0..FIELDS {
            let Some(symbol) = field_symbol(end_back, field) else {
                continue;
            };
            if field < 6 {
                // A field of the first region spans two symbols of its lane, the first on the even bits.
                let (even, odd) = split(symbol, 8);
                (lanes[2 + field][a], lanes[2 + field][b]) = (even, odd);
            } else {
                lanes[8 + field % 3][a + usize::from(field >= 9)] = symbol;
            }
        }
        for pixel in 0..16 {
            let (row, half, odd) = place(pixel);
            let symbol = index_symbol(index_back, pixel);
            let spread = (0..depth).fold(0u16, |all, bit| {
                all | ((symbol >> bit) & 1) << (2 * bit + odd)
            });
            lanes[INDEX_LANES[row]][a + half] |= spread;
        }
        kept[at % KEPT] = target;
    }
    Ok(lanes)
}
