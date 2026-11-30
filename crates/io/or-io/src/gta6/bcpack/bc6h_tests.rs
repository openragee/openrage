//! Made-up BC6H bodies: blocks coded here into lanes through made-up presets, which the decoder
//! has to give back and a calibration has to find again from a plain level made up to match.

use super::*;

/// A block of the mode of one region whose ends are not differences: red, green and blue of its
/// two ends, 10 bits each, and its 16 indices.
#[derive(Clone, Copy)]
struct Ten {
    ends: [[u16; 3]; 2],
    indices: [u8; 16],
}

/// A made-up block: two ends well apart, every index 0 or 15, pixel 0's 0.
fn ten(seed: usize) -> Ten {
    let ends = std::array::from_fn(|end| {
        std::array::from_fn(|channel| ((seed * 37 + channel * 59 + end * 601 + 11) % 1024) as u16)
    });
    let indices = std::array::from_fn(|pixel| {
        let high = pixel == 15 || (pixel != 0 && (seed + pixel).is_multiple_of(3));
        if high {
            15
        } else {
            0
        }
    });
    Ten { ends, indices }
}

/// `block`'s fields, each left-aligned in 16 bits.
fn ten_fields(block: &Ten) -> [u16; FIELDS] {
    std::array::from_fn(|field| match field {
        0..6 => block.ends[field / 3][field % 3] << 6,
        // What the block leaves for the second region: its base, then its other end.
        field => block.ends[(field - 6) / 3][field % 3] << 6,
    })
}

/// `block` as the 16 bytes of a BC6H block.
fn ten_bytes(block: &Ten) -> [u8; 16] {
    write(&shapes()[10], &ten_fields(block), 0, &block.indices)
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

/// A symbol as the two symbols of half its bits that interleave into it.
fn halves(symbol: u16) -> [u16; 2] {
    std::array::from_fn(|half| {
        (0..8).fold(0, |all, bit| {
            all | (((symbol >> (2 * bit + half)) & 1) << bit)
        })
    })
}

/// The lanes of `blocks`: block `b`'s endpoints and indices are differences from the blocks
/// `backs(b)` blocks back, 0 for nothing, a reference past the first block reading `presets`.
fn ten_lanes(
    blocks: &[Ten],
    presets: &Presets,
    backs: impl Fn(usize) -> (usize, usize),
) -> Vec<Vec<u16>> {
    let blocks: Vec<_> = (blocks.iter())
        .map(|block| (ten_fields(block), block.indices))
        .collect();
    lanes_of(10, &blocks, presets, backs)
}

/// The same for blocks of mode `mode`, of one region, each as its fields, left-aligned in 16 bits, and its indices.
fn lanes_of(
    mode: u16,
    blocks: &[([u16; FIELDS], [u8; 16])],
    presets: &Presets,
    backs: impl Fn(usize) -> (usize, usize),
) -> Vec<Vec<u16>> {
    let shape = &shapes()[usize::from(mode)];
    let mut lanes = vec![vec![0u16; 2 * blocks.len()]; 16];
    for (b, (fields, indices)) in blocks.iter().enumerate() {
        let (end_back, index_back) = backs(b);
        let at = 2 * b;
        let moved = symbol(end_back as i32 - index_back as i32, 8);
        lanes[0][at..at + 2].copy_from_slice(&halves(moved));
        lanes[1][at..at + 2].copy_from_slice(&halves(index_back as u16));
        lanes[15][at] = mode;
        for (field, &value) in fields.iter().enumerate().take(6) {
            let from = match end_back {
                0 => 0x8000,
                back if back <= b => blocks[b - back].0[field],
                back => presets.ends[256 + b - back][field],
            };
            let bits = shape.depth(field);
            let delta = i32::from(value >> (16 - bits)) - i32::from(from >> (16 - bits));
            lanes[2 + field][at..at + 2].copy_from_slice(&halves(symbol(delta, bits)));
        }
        for pixel in 0..16 {
            // An index with no reference is a difference from half its range.
            let from = match index_back {
                0 => 8,
                back if back <= b => blocks[b - back].1[pixel],
                back => presets.first[256 + b - back][pixel],
            };
            let field = symbol(i32::from(indices[pixel]) - i32::from(from), 4);
            let (row, half, odd) = place(pixel);
            for bit in 0..4 {
                lanes[11 + row][at + half] |= ((field >> bit) & 1) << (2 * bit + odd);
            }
        }
    }
    lanes
}

/// Presets no pack holds: a value for everything a block of [`ten`] reads of `slots`, each marked settled.
fn made_up_presets(slots: &[usize]) -> Presets {
    let mut presets = Presets::empty();
    for &slot in slots {
        for (field, value) in presets.ends[slot].iter_mut().enumerate().take(6) {
            *value = (((slot * 13 + field * 229 + 5) % 1024) as u16) << 6;
        }
        presets.ends_bits[slot] = [16; FIELDS];
        for (pixel, index) in presets.first[slot].iter_mut().enumerate() {
            *index = ((slot + 5 * pixel) % 16) as u8;
        }
        presets.first_known[slot] = true;
    }
    presets
}

#[test]
fn every_mode_s_block_is_written_as_another_decoder_reads_it() {
    for (mode, shape) in shapes().iter().enumerate() {
        for seed in 0..40usize {
            let fields: [u16; FIELDS] = std::array::from_fn(|field| {
                let made = (seed * 7919 + field * 104_729 + mode * 31 + 1) as u32;
                let made = made.wrapping_mul(2_654_435_761) >> 16;
                (made as u16) & ((0xFFFFu32 << (16 - shape.depth(field).max(1))) as u16)
            });
            let partition = (seed * 5 + mode) % 32;
            let anchors = anchors(shape.regions, partition);
            let depth = shape.index_depth();
            let indices: [u8; 16] = std::array::from_fn(|pixel| {
                let index = ((seed + 3 * pixel + mode) % (1 << depth)) as u8;
                if anchors.contains(&pixel) {
                    index >> 1
                } else {
                    index
                }
            });
            let bytes = write(shape, &fields, partition, &indices);
            let mut halves = [0u16; 48];
            bcdec_rs::bc6h_half(&bytes, &mut halves, 12, false);
            let drawn = draw(shape, &fields, partition, &indices);
            for (pixel, drawn) in drawn.iter().enumerate() {
                // The format's last step, from the 16 bits it interpolates to a half's bits.
                let want = drawn.map(|value| ((value * 31) >> 6) as u16);
                assert_eq!(
                    halves[3 * pixel..3 * pixel + 3],
                    want,
                    "mode {mode}, seed {seed}"
                );
            }
        }
    }
}

#[test]
fn a_body_decodes_to_the_blocks_it_was_coded_from() {
    let made: Vec<Ten> = (0..40).map(ten).collect();
    let presets = made_up_presets(&[253, 254]);
    // Block 0 reads slot 253 for its endpoints and slot 254 for its indices; every seventh block's
    // endpoints come from nothing; the rest refer back, to different blocks for the two.
    let backs = |b: usize| match b {
        0 => (3, 2),
        b if b.is_multiple_of(7) => (0, b),
        b => (1 + b / 2, b - b / 3),
    };
    let lanes = ten_lanes(&made, &presets, backs);
    let truth: Vec<u8> = made.iter().flat_map(ten_bytes).collect();

    let rebuilt = blocks(&lanes, &presets, false).expect("decodes");
    assert!(rebuilt.bytes == truth);
    assert_eq!(rebuilt.unknown, 0);
    // Every block's indices chain back to block 0's, which slot 254 gives.
    let blind = blocks(&lanes, &Presets::empty(), false).expect("decodes");
    assert_eq!(blind.unknown, 40);
    assert!(blind.bytes != truth);

    // A walk keeps no more of a long body than of a short one: every block refers 255 back.
    let long: Vec<Ten> = (0..1000).map(ten).collect();
    let presets = made_up_presets(&(1..256).collect::<Vec<_>>());
    let lanes = ten_lanes(&long, &presets, |_| (255, 255));
    let truth: Vec<u8> = long.iter().flat_map(ten_bytes).collect();
    assert!(blocks(&lanes, &presets, false).expect("decodes").bytes == truth);

    let mut lanes = lanes;
    lanes[15][0] = 14;
    assert!(blocks(&lanes, &presets, false).is_err(), "no mode 14");
}
