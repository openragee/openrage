//! Made-up BC7 bodies: blocks coded here into lanes through made-up presets, which the decoder
//! has to give back and a calibration has to find again from a plain level made up to match.
// Outside a test build the made-up fixtures take a few of these helpers and the rest lie unused.
#![cfg_attr(not(test), allow(dead_code, unused_imports))]

use super::super::tests::encode;
use super::*;

/// How many ranks of lane 15 each mode takes: its partitions, or its rotations and selections.
const COUNTS: [usize; 8] = [16, 64, 64, 64, 8, 4, 1, 64];

/// A table of modes no pack holds: each mode's ranks in one run, the modes in the order of their numbers.
fn made_up_modes() -> [u8; RANKS] {
    let mut modes = [UNPLACED; RANKS];
    let mut rank = 0;
    for (mode, count) in COUNTS.into_iter().enumerate() {
        modes[rank..rank + count].fill(mode as u8);
        rank += count;
    }
    modes
}

/// Presets that hold the made-up table of modes and nothing else.
fn blank() -> Presets {
    Presets {
        modes: made_up_modes(),
        ..Presets::empty()
    }
}

/// A mode 6 block: red, green, blue and alpha at each of its two ends, left-aligned in 8 bits, and its 16 indices.
#[derive(Clone, Copy)]
struct Six {
    ends: [[u8; 2]; 4],
    indices: [u8; 16],
}

/// A made-up block: red takes all 8 bits, its lowest the end's p-bit, the others 7; every index is 0 or 15, pixel 0's 0.
fn six(seed: usize) -> Six {
    let ends = std::array::from_fn(|channel| {
        std::array::from_fn(|end| {
            let value = ((seed * 37 + (2 * channel + end) * 59 + 11) % 256) as u8;
            let mask = if channel == 0 { 0xFF } else { 0xFE };
            value & mask
        })
    });
    let indices = std::array::from_fn(|pixel| {
        let high = pixel == 15 || (pixel != 0 && (seed + pixel).is_multiple_of(3));
        if high {
            15
        } else {
            0
        }
    });
    Six { ends, indices }
}

/// `block` as the 16 bytes of a BC7 block of mode 6.
fn six_bytes(block: &Six) -> [u8; 16] {
    let (mut word, mut at) = (0u128, 0u32);
    let mut put = |value: u32, bits: u32| {
        word |= u128::from(value) << at;
        at += bits;
    };
    put(1 << 6, 7);
    for channel in block.ends {
        for end in channel {
            put(u32::from(end >> 1), 7);
        }
    }
    put(u32::from(block.ends[0][0] & 1), 1);
    put(u32::from(block.ends[0][1] & 1), 1);
    for (pixel, &index) in block.indices.iter().enumerate() {
        put(u32::from(index), if pixel == 0 { 3 } else { 4 });
    }
    word.to_le_bytes()
}

/// The symbol of the difference `delta` in a field of `bits` bits.
fn symbol(delta: i32, bits: u32) -> u16 {
    let size = 1 << bits;
    let delta = delta.rem_euclid(size);
    if delta < size / 2 {
        (2 * delta) as u16
    } else {
        (2 * (size - delta) - 1) as u16
    }
}

/// An 8-bit symbol as the two 4-bit symbols that interleave into it.
fn halves(symbol: u16) -> [u16; 2] {
    std::array::from_fn(|half| {
        (0..4).fold(0, |all, bit| {
            all | (((symbol >> (2 * bit + half)) & 1) << bit)
        })
    })
}

/// Lane 15's two symbols for a block of signature `sig`.
fn pair_of(sig: Sig) -> [u16; 2] {
    (0..32)
        .flat_map(|first| (0..16).map(move |second| [first, second]))
        .find(|&[first, second]| Sig::of(first, second, &made_up_modes()) == Some(sig))
        .expect("a pair names every signature")
}

/// The lanes of `blocks`, each of mode 6: block `b`'s endpoints and indices are differences from
/// the blocks `backs(b)` blocks back, 0 for nothing, a reference past the first block reading `presets`.
fn six_lanes(
    blocks: &[Six],
    presets: &Presets,
    backs: impl Fn(usize) -> (usize, usize),
) -> Vec<Vec<u16>> {
    let mut lanes = vec![vec![0u16; 2 * blocks.len()]; 16];
    let sig = pair_of(Sig {
        mode: 6,
        position: 0,
    });
    for (b, block) in blocks.iter().enumerate() {
        let (end_back, index_back) = backs(b);
        let at = 2 * b;
        let moved = symbol(end_back as i32 - index_back as i32, 8);
        lanes[0][at..at + 2].copy_from_slice(&halves(moved));
        lanes[1][at..at + 2].copy_from_slice(&halves(index_back as u16));
        lanes[15][at..at + 2].copy_from_slice(&sig);
        for channel in 0..4 {
            let bits = if channel == 0 { 8 } else { 7 };
            for end in 0..2 {
                let from = match end_back {
                    0 => 0,
                    back if back <= b => blocks[b - back].ends[channel][end],
                    back => presets.ends[256 + b - back][2 * channel + end],
                };
                let delta = i32::from(block.ends[channel][end] >> (8 - bits))
                    - i32::from(from >> (8 - bits));
                lanes[2 + channel][at + end] = symbol(delta, bits);
            }
        }
        for pixel in 0..16 {
            let from = match index_back {
                0 => 0,
                back if back <= b => blocks[b - back].indices[pixel],
                back => presets.first[256 + b - back][pixel],
            };
            let field = symbol(i32::from(block.indices[pixel]) - i32::from(from), 4);
            let (row, half, odd) = place(pixel);
            for bit in 0..4 {
                lanes[11 + row][at + half] |= ((field >> bit) & 1) << (2 * bit + odd);
            }
        }
    }
    lanes
}

/// The stream of `count` made-up blocks of mode 6 coded through `presets`, at most 127, whose
/// first `slots` blocks take their ends and indices from slot `255 - b` and the blocks after them
/// from nothing; a block's anchor index is 7 in an even block and 0 in an odd one.
pub(in crate::gta6::bcpack) fn body_from_the_slots(
    presets: &Presets,
    count: usize,
    slots: usize,
) -> Vec<u8> {
    let made: Vec<Six> = (0..count)
        .map(|b| {
            let mut block = six(b);
            block.indices[0] = if b % 2 == 0 { 7 } else { 0 };
            block
        })
        .collect();
    let lanes = six_lanes(&made, presets, |b| match b < slots {
        true => (1 + 2 * b, 1 + 2 * b),
        false => (0, 0),
    });
    encode(7, &lanes)
}

/// Presets no pack holds: a value for everything a mode 6 block reads of `slots`, each marked known.
fn made_up_presets(slots: &[usize]) -> Presets {
    let mut presets = blank();
    for &slot in slots {
        for (value, end) in presets.ends[slot].iter_mut().enumerate() {
            // Past red's two ends a mode 6 value has 7 bits.
            let mask = if value < 2 { 0xFF } else { 0xFE };
            *end = ((slot * 13 + value * 29 + 5) % 256) as u8 & mask;
        }
        presets.ends_known[slot] = [true; VALUES];
        for (pixel, index) in presets.first[slot].iter_mut().enumerate() {
            *index = ((slot + 5 * pixel) % 16) as u8;
        }
        presets.first_known[slot] = true;
    }
    presets
}

#[test]
fn a_walk_keeps_no_more_of_a_long_body_than_of_a_short_one() {
    // Mode 6 blocks that each refer 255 blocks back, the furthest a reference reaches, over more blocks than a walk keeps.
    let made: Vec<Six> = (0..1000).map(six).collect();
    let presets = made_up_presets(&(1..256).collect::<Vec<_>>());
    let lanes = six_lanes(&made, &presets, |_| (255, 255));
    let truth: Vec<u8> = made.iter().flat_map(six_bytes).collect();
    let rebuilt = blocks(&lanes, &presets).expect("decodes");
    assert!(rebuilt.bytes == truth);
    assert_eq!(rebuilt.unknown, 0);
}

#[test]
fn a_body_of_mode_6_blocks_decodes_to_the_blocks_it_was_coded_from() {
    let made: Vec<Six> = (0..40).map(six).collect();
    let presets = made_up_presets(&[253, 254]);
    // Block 0 reads slot 253 for its endpoints and slot 254 for its indices; every seventh block's
    // endpoints come from nothing; the rest refer back, to different blocks for the two.
    let backs = |b: usize| match b {
        0 => (3, 2),
        b if b.is_multiple_of(7) => (0, b),
        b => (1 + b / 2, b - b / 3),
    };
    let lanes = six_lanes(&made, &presets, backs);
    let truth: Vec<u8> = made.iter().flat_map(six_bytes).collect();

    let rebuilt = blocks(&lanes, &presets).expect("decodes");
    assert!(rebuilt.bytes == truth);
    assert_eq!(rebuilt.unknown, 0);

    // Every block's indices chain back to block 0's, which slot 254 gives.
    let blind = blocks(&lanes, &blank()).expect("decodes");
    // With no table of modes at all, lane 15 names nothing.
    assert!(blocks(&lanes, &Presets::empty()).is_err());
    assert_eq!(blind.unknown, 40);
    assert!(blind.bytes != truth);

    // Another decoder draws block 0's first pixel, whose index is 0, as the block's first ends.
    let mut rgba = [0u8; 64];
    bcdec_rs::bc7(&truth[..16], &mut rgba, 16);
    let [red, green, blue, alpha] = made[0].ends.map(|channel| channel[0]);
    let p = red & 1;
    assert_eq!(rgba[..4], [red, green | p, blue | p, alpha | p]);
}
