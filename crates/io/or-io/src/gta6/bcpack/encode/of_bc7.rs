//! The 16 lanes of a BC7 body from its blocks, through the table of lane 15's pairs that names
//! each block's mode, partition, rotation and selection.

use std::collections::HashMap;

use super::super::bptc::{anchors, place, Presets, Sig, UNPLACED, VALUES};
use super::{backs, cost, zigzag, EncodeError, WINDOW};

/// The earlier blocks kept, as many as a reference reaches.
const KEPT: usize = 256;
/// The lane of each output channel of each subset's two ends, and of the four rows of each index set.
const END_LANES: [[usize; 4]; 3] = [[2, 3, 4, 5], [6, 7, 8, 9], [10, 5, 9, 9]];
const FIRST_LANES: [usize; 4] = [11, 12, 13, 14];
const SECOND_LANES: [usize; 4] = [6, 7, 8, 10];

/// What a mode's block stores, in the block format's order: its subsets, the bits of its
/// partition, rotation, selection, colour and alpha, its p-bits (0 for none, 1 for one at each
/// end, 2 for one a subset shares), and the bits of its two index sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Layout {
    pub(super) subsets: usize,
    pub(super) partition: u32,
    pub(super) rotation: u32,
    pub(super) selection: u32,
    pub(super) colour: u32,
    pub(super) alpha: u32,
    pub(super) p: u8,
    pub(super) index: u32,
    pub(super) second: u32,
}

const fn layout(subsets: usize, bits: [u32; 5], p: u8, indices: [u32; 2]) -> Layout {
    Layout {
        subsets,
        partition: bits[0],
        rotation: bits[1],
        selection: bits[2],
        colour: bits[3],
        alpha: bits[4],
        p,
        index: indices[0],
        second: indices[1],
    }
}

/// The eight modes of the BC7 format.
pub(super) const LAYOUTS: [Layout; 8] = [
    layout(3, [4, 0, 0, 4, 0], 1, [3, 0]),
    layout(2, [6, 0, 0, 6, 0], 2, [3, 0]),
    layout(3, [6, 0, 0, 5, 0], 0, [2, 0]),
    layout(2, [6, 0, 0, 7, 0], 1, [2, 0]),
    layout(1, [0, 2, 1, 5, 6], 0, [2, 3]),
    layout(1, [0, 2, 0, 7, 8], 0, [2, 2]),
    layout(1, [0, 0, 0, 7, 7], 1, [4, 0]),
    layout(2, [6, 0, 0, 5, 5], 1, [2, 0]),
];

/// A block's fields as it stores them: the ends by subset, stored channel and end, the p-bits by subset and end, and the two index sets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Parsed {
    pub(super) mode: usize,
    pub(super) partition: usize,
    pub(super) rotation: usize,
    pub(super) selection: usize,
    pub(super) ends: [[[u32; 2]; 4]; 3],
    pub(super) p: [[u32; 2]; 3],
    pub(super) first: [u32; 16],
    pub(super) second: [u32; 16],
}

/// The fields of a BC7 block; `None` for one whose first byte is zero, which names no mode.
pub(super) fn parse(block: &[u8; 16]) -> Option<Parsed> {
    let word = u128::from_le_bytes(*block);
    let mode = (word as u8).trailing_zeros() as usize;
    let layout = LAYOUTS.get(mode)?;
    let mut at = mode as u32 + 1;
    let mut take = |bits: u32| -> u32 {
        if bits == 0 {
            return 0;
        }
        let value = ((word >> at) & ((1u128 << bits) - 1)) as u32;
        at += bits;
        value
    };
    let partition = take(layout.partition) as usize;
    let rotation = take(layout.rotation) as usize;
    let selection = take(layout.selection) as usize;
    let mut ends = [[[0u32; 2]; 4]; 3];
    for channel in 0..3 {
        for subset in ends.iter_mut().take(layout.subsets) {
            for value in &mut subset[channel] {
                *value = take(layout.colour);
            }
        }
    }
    for subset in ends.iter_mut().take(layout.subsets) {
        for value in &mut subset[3] {
            *value = take(layout.alpha);
        }
    }
    let mut p = [[0u32; 2]; 3];
    for bits in p.iter_mut().take(layout.subsets) {
        match layout.p {
            1 => *bits = [take(1), take(1)],
            2 => *bits = [take(1); 2],
            _ => {}
        }
    }
    let anchors = anchors(layout.subsets, partition);
    let first =
        std::array::from_fn(|pixel| take(layout.index - u32::from(anchors.contains(&pixel))));
    let second = std::array::from_fn(|pixel| match layout.second {
        0 => 0,
        bits => take(bits - u32::from(pixel == 0)),
    });
    Some(Parsed {
        mode,
        partition,
        rotation,
        selection,
        ends,
        p,
        first,
        second,
    })
}

/// What the decoder holds of a block once it is rebuilt: its endpoint values, each left-aligned
/// in 8 bits by subset, output channel and end, and its two index sets, the first left-aligned in 4 bits.
#[derive(Debug, Clone, Copy, Default)]
struct Held {
    ends: [u8; VALUES],
    first: [u8; 16],
    second: [u8; 16],
}

/// A pair of lane 15 by its four places, with its two words and its signature.
type Pairs = HashMap<(usize, usize, usize, usize), (u16, u16, Sig)>;

/// The pair of lane 15's symbols, and the signature it names, for each mode, rotation, selection and partition `presets` names.
fn pairs(presets: &Presets) -> Pairs {
    let mut out = HashMap::new();
    for first in 0..32u16 {
        for second in 0..16u16 {
            let Some(sig) = Sig::of(first, second, &presets.modes) else {
                continue;
            };
            let partition = match sig.mode {
                0 => presets.order0.get(sig.position).copied(),
                2 => presets.order2.get(sig.position).copied(),
                1 | 3 | 7 => u8::try_from(63 - sig.position.min(63)).ok(),
                _ => Some(0),
            };
            let Some(partition) = partition.filter(|&partition| partition != UNPLACED) else {
                continue;
            };
            let key = (
                sig.mode,
                sig.rotation(),
                sig.selection(),
                usize::from(partition),
            );
            out.entry(key).or_insert((first, second, sig));
        }
    }
    out
}

/// What the decoder holds of a block of signature `sig` and fields `parsed`: a subset the mode
/// lacks repeats subset 0, and an alpha it lacks is zero.
fn held(parsed: &Parsed, sig: Sig) -> Held {
    let layout = LAYOUTS[parsed.mode];
    let alpha = match sig.rotation() {
        0 => 3,
        turned => turned - 1,
    };
    let mut ends = [0u8; VALUES];
    for subset in 0..3 {
        for channel in 0..4 {
            for end in 0..2 {
                let value = 2 * (4 * subset + channel) + end;
                let depth = sig.depth(subset, channel);
                if depth == 0 {
                    if subset >= layout.subsets && (channel < 3 || layout.alpha > 0) {
                        ends[value] = ends[2 * channel + end];
                    }
                    continue;
                }
                // The alpha field holds the output channel it is rotated with, and that channel's field the alpha.
                let stored = match channel {
                    3 => alpha,
                    channel if channel == alpha => 3,
                    channel => channel,
                };
                let mut whole = parsed.ends[subset][stored][end];
                if layout.p != 0 && channel == 0 {
                    whole = whole << 1 | parsed.p[subset][end];
                }
                ends[value] = (whole << (8 - depth)) as u8;
            }
        }
    }
    let two = sig.two_sets();
    let (first, second) = match parsed.mode {
        4 => (parsed.second, parsed.first),
        _ => (parsed.first, parsed.second),
    };
    let shift = 4 - sig.first_depth();
    Held {
        ends,
        first: first.map(|index| (index << shift) as u8),
        second: if two {
            second.map(|index| index as u8)
        } else {
            [0; 16]
        },
    }
}

/// The lanes that rebuild BC7 `blocks` through `presets`.
pub(super) fn lanes(blocks: &[u8], presets: &Presets) -> Result<Vec<Vec<u16>>, EncodeError> {
    let pairs = pairs(presets);
    let (blocks, _) = blocks.as_chunks::<16>();
    let mut lanes = vec![vec![0u16; 2 * blocks.len()]; 16];
    let mut kept = vec![Held::default(); KEPT];
    for (at, block) in blocks.iter().enumerate() {
        let refuse = |why| EncodeError::Block {
            kind: 7,
            block: at,
            why,
        };
        let parsed =
            parse(block).ok_or_else(|| refuse("carries no BC7 mode: its first byte is zero"))?;
        let key = (
            parsed.mode,
            parsed.rotation,
            parsed.selection,
            parsed.partition,
        );
        let &(rank_first, rank_second, sig) = pairs.get(&key).ok_or_else(|| {
            refuse(
                "is of a mode, partition, rotation and selection no pair of lane 15 in the \
                 tables names",
            )
        })?;
        let target = held(&parsed, sig);
        let earlier = |back: usize| (back > 0).then(|| &kept[(at - back) % KEPT]);

        // Each endpoint value's difference from the block `back` names, or from zero.
        let end_symbol = |back: usize, value: usize| -> Option<u16> {
            let depth = sig.depth(value / 8, (value / 2) % 4);
            (depth > 0).then(|| {
                let shift = 8 - depth;
                let keep = (0xFFu32 << shift) as u8;
                let from = earlier(back).map_or(0, |held| held.ends[value] & keep);
                zigzag(
                    u32::from(target.ends[value].wrapping_sub(from) >> shift),
                    depth,
                )
            })
        };
        let end_back = (0..=at.min(WINDOW))
            .min_by_key(|&back| {
                (0..VALUES)
                    .filter_map(|value| end_symbol(back, value))
                    .map(cost)
                    .sum::<u32>()
            })
            .unwrap_or(0);

        let depth = sig.first_depth();
        let (shift, two) = (4 - depth, sig.two_sets());
        let keep = (0xFu8 << shift) & 0xF;
        // Each pixel's index differences from the block `back` names, or from zero.
        let index_symbols = |back: usize, pixel: usize| -> (u16, u16) {
            let from = earlier(back);
            let first = from.map_or(0, |held| held.first[pixel] & keep);
            let moved = (target.first[pixel].wrapping_sub(first) & 0xF) >> shift;
            let second = from.map_or(0, |held| held.second[pixel]);
            let other = if two {
                zigzag(u32::from(target.second[pixel].wrapping_sub(second) & 3), 2)
            } else {
                0
            };
            (zigzag(u32::from(moved), depth), other)
        };
        let index_back = (0..=at.min(WINDOW))
            .min_by_key(|&back| {
                (0..16)
                    .map(|pixel| {
                        let (first, second) = index_symbols(back, pixel);
                        cost(first) + cost(second)
                    })
                    .sum::<u32>()
            })
            .unwrap_or(0);

        let (a, b) = (2 * at, 2 * at + 1);
        let [(moved0, moved1), (back0, back1)] = backs(end_back, index_back);
        (lanes[0][a], lanes[0][b]) = (moved0, moved1);
        (lanes[1][a], lanes[1][b]) = (back0, back1);
        (lanes[15][a], lanes[15][b]) = (rank_first, rank_second);
        for value in 0..VALUES {
            if let Some(symbol) = end_symbol(end_back, value) {
                let (subset, channel, end) = (value / 8, (value / 2) % 4, value % 2);
                lanes[END_LANES[subset][channel]][a + end] = symbol;
            }
        }
        for pixel in 0..16 {
            let (row, half, odd) = place(pixel);
            let (first, second) = index_symbols(index_back, pixel);
            let spread = (0..depth).fold(0u16, |all, bit| {
                all | ((first >> bit) & 1) << (2 * bit + odd)
            });
            lanes[FIRST_LANES[row]][a + half] |= spread;
            if two {
                let spread = (second & 1) << odd | ((second >> 1) & 1) << (2 + odd);
                lanes[SECOND_LANES[row]][a + half] |= spread;
            }
        }
        kept[at % KEPT] = target;
    }
    Ok(lanes)
}
