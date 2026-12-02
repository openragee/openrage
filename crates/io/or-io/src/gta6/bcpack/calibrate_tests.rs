//! Bodies coded here from made-up blocks through made-up tables, which a calibration then has to
//! find again from a plain level made up to match.
// Outside a test build the made-up fixtures take a few of these helpers and the rest lie unused.
#![cfg_attr(not(test), allow(dead_code, unused_imports))]

use super::super::planes::{blocks, mode, Half, ModeTables};
use super::super::tests::encode;
use super::super::{decode_with, lane_widths, lanes};
use super::super::{BcPackError, Decode, Reading};
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The preset slots the made-up bodies read: slot 4, which BC1 has no value for, and three more.
const SLOTS: [usize; 4] = [4, 100, 101, 102];

/// Tables no pack holds: each pair and quadrant symbol names a pattern of its own, and the slots
/// of [`SLOTS`] hold fields; BC1 keeps its built-in values and takes only slot 4.
fn made_up(kind: u8) -> ModeTables {
    let mut tables = ModeTables::empty();
    for (symbol, pair) in tables.pairs.iter_mut().enumerate() {
        *pair = ((symbol * 37 + 11) % 64) as u8;
    }
    for (symbol, quadrant) in tables.quadrants.iter_mut().enumerate() {
        *quadrant = ((symbol * 77 + 5) % 256) as u16;
    }
    let mode = mode(kind).expect("a mode of halves");
    for slot in SLOTS {
        for plane in mode.planes {
            for k in 0..plane.fields.len() {
                let value = (slot * 7 + 33 * (plane.base + k) + 9) % (1 << plane.bits(k));
                tables.preset[slot][plane.base + k] = value as u16;
            }
        }
    }
    tables.with_built_in(kind)
}

/// The symbol of the difference `delta`, already reduced to `bits` bits.
fn difference_symbol(delta: u32, bits: u32) -> u16 {
    if delta < 1 << (bits - 1) {
        (2 * delta) as u16
    } else {
        (2 * ((1 << bits) - delta) - 1) as u16
    }
}

/// The lane 0 symbol of a reference `back` blocks back.
fn distance_symbol(back: usize) -> u16 {
    if back < 128 {
        (2 * back) as u16
    } else {
        (2 * (255 - back) + 1) as u16
    }
}

/// The symbol whose entry in `table` is `pattern`.
fn symbol_of<T: PartialEq + Copy>(table: &[T], pattern: T) -> u16 {
    let symbol = table.iter().position(|&entry| entry == pattern);
    symbol.expect("the table holds every pattern") as u16
}

/// The lanes of `count` made-up blocks of codec kind `kind` coded through `tables`.
///
/// Blocks 0 to 3 read slot 4, blocks 4 to 39 slots 100 to 102, and the rest refer to nothing, to
/// the block before or to one 37 back. Endpoint 0 of each half is its brighter one, and each
/// block holds pixels of index 0 and of index 1.
pub(in crate::gta6::bcpack) fn coded_lanes(
    kind: u8,
    count: usize,
    tables: &ModeTables,
) -> Vec<Vec<u16>> {
    let mode = mode(kind).expect("a mode of halves");
    let (per, fields) = (mode.elements, mode.fields());
    let widths = lane_widths(kind).expect("a mode");
    let mut lanes = vec![vec![0u16; per * count]; widths.len()];
    let mut values = vec![0u32; count * fields];
    for i in 0..count {
        let back = match i {
            0..=3 => 252 + i,
            4..=39 => 156 + i - i % 3,
            _ => [0, 1, 37][i % 3],
        };
        let symbol = distance_symbol(back);
        if per == 1 {
            lanes[0][i] = symbol;
        } else {
            // The first of the two symbols is the even bits.
            for bit in 0..4 {
                lanes[0][2 * i] |= ((symbol >> (2 * bit)) & 1) << bit;
                lanes[0][2 * i + 1] |= ((symbol >> (2 * bit + 1)) & 1) << bit;
            }
        }
        for (p, plane) in mode.planes.iter().enumerate() {
            let wanted: Vec<usize> = match plane.half {
                Half::Alpha => vec![140 + (i * 5 + 17 * p) % 100, 20 + (i * 3 + 29 * p) % 100],
                Half::Colour => vec![
                    16 + (i * 3) % 16,
                    32 + (i * 5) % 32,
                    16 + (i * 7) % 16,
                    (i * 5) % 12,
                    (i * 3) % 24,
                    (i * 11) % 12,
                ],
            };
            for (k, &(lane, sub)) in plane.fields.iter().enumerate() {
                let (field, bits) = (plane.base + k, plane.bits(k));
                let predicted = if back == 0 {
                    u32::from(plane.default())
                } else if back <= i {
                    values[(i - back) * fields + field]
                } else {
                    u32::from(tables.preset[256 + i - back][field])
                };
                let value = wanted[k] as u32;
                values[i * fields + field] = value;
                let delta = (value + (1 << bits) - predicted) & ((1 << bits) - 1);
                lanes[lane][per * i + sub] = difference_symbol(delta, bits);
            }
            for (k, &(lane, sub)) in plane.indices.iter().enumerate() {
                lanes[lane][per * i + sub] = match (plane.half, k) {
                    // Indices 0 and 1, side by side.
                    (Half::Alpha, 0) => symbol_of(&tables.pairs, 1 << 3),
                    (Half::Alpha, _) => ((i * 7 + k + 13 * p) % 64) as u16,
                    // A quadrant of index 0, then one of index 1.
                    (Half::Colour, 0) => symbol_of(&tables.quadrants, 0),
                    (Half::Colour, 1) => symbol_of(&tables.quadrants, 0x55),
                    (Half::Colour, _) => ((i * 5 + k * 97) % 256) as u16,
                };
            }
        }
    }
    lanes
}

/// The level above a level of `width` by `height` blocks `level`, of codec kind `kind`: each
/// pixel repeated 2 by 2, which blocks of the same endpoints hold exactly.
pub(in crate::gta6) fn level_above(kind: u8, level: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mode = mode(kind).expect("a mode of halves");
    let size = mode.block_bytes();
    let mut out = vec![0u8; 4 * level.len()];
    for uy in 0..2 * height {
        for ux in 0..2 * width {
            let from = &level[((uy / 2) * width + ux / 2) * size..][..size];
            let to = &mut out[(uy * 2 * width + ux) * size..][..size];
            for plane in mode.planes {
                // The endpoints, then the index word: 3 bits a pixel after 2 bytes, or 2 after 4.
                let (head, bits) = match plane.half {
                    Half::Alpha => (2, 3),
                    Half::Colour => (4, 2),
                };
                let (from, to) = (&from[plane.at..][..8], &mut to[plane.at..][..8]);
                to[..head].copy_from_slice(&from[..head]);
                let word = (from[head..].iter().rev()).fold(0u64, |w, &b| w << 8 | u64::from(b));
                let mut above = 0u64;
                for pixel in 0..16 {
                    let (x, y) = (
                        2 * (ux % 2) + (pixel % 4) / 2,
                        2 * (uy % 2) + (pixel / 4) / 2,
                    );
                    let index = (word >> (bits * (4 * y + x))) & ((1 << bits) - 1);
                    above |= index << (bits * pixel);
                }
                to[head..].copy_from_slice(&above.to_le_bytes()[..8 - head]);
            }
        }
    }
    out
}

/// The stream of `count` made-up blocks of codec kind `kind` coded through [`made_up`] tables,
/// and the blocks.
pub(in crate::gta6) fn made_up_body(kind: u8, count: usize) -> (Vec<u8>, Vec<u8>) {
    let tables = made_up(kind);
    let made = coded_lanes(kind, count, &tables);
    let truth = blocks(kind, &made, &tables).expect("rebuilds");
    assert_eq!(truth.unknown, 0, "every slot and symbol is made up");
    (encode(kind, &made), truth.bytes)
}

/// A 16 by 16 block level of codec kind `kind` coded through [`made_up`] tables, as a
/// calibration reads it under the plain level above it; and its stream and its blocks.
fn chain(kind: u8) -> (TextureIn, Vec<u8>, Vec<u8>) {
    let (width, height) = (16, 16);
    let (stream, truth) = made_up_body(kind, width * height);
    let read = lanes(kind, &stream, truth.len() as u64).expect("the lanes decode");
    let levels = vec![
        LevelIn {
            width: 2 * width,
            height: 2 * height,
            data: LevelData::Plain(level_above(kind, &truth, width, height)),
        },
        LevelIn {
            width,
            height,
            data: LevelData::Coded {
                lanes: read,
                at: (0..(width * height) as u32).collect(),
            },
        },
    ];
    (
        TextureIn {
            signed: false,
            kind,
            levels,
        },
        stream,
        truth,
    )
}

/// `texture` again, as a calibration reads a texture in every pass.
fn again(texture: &TextureIn) -> TextureIn {
    let levels = (texture.levels.iter())
        .map(|level| LevelIn {
            width: level.width,
            height: level.height,
            data: match &level.data {
                LevelData::Plain(blocks) => LevelData::Plain(blocks.clone()),
                LevelData::Coded { lanes, at } => LevelData::Coded {
                    lanes: lanes.clone(),
                    at: at.clone(),
                },
                LevelData::Large => LevelData::Large,
                LevelData::Absent => LevelData::Absent,
            },
        })
        .collect();
    TextureIn {
        signed: false,
        kind: texture.kind,
        levels,
    }
}

/// The tables a calibration fits from `texture` alone.
fn fitted(texture: TextureIn) -> (Tables, Vec<Summary>) {
    let read = |_: usize, _: bool| vec![again(&texture)];
    calibrate(1, &read, &mut |_, _| {}, &|| false).expect("not stopped")
}

#[test]
fn a_calibration_finds_made_up_tables_again_and_the_body_then_decodes_as_calibrated() {
    for kind in [4, 5, 3] {
        let (texture, stream, truth) = chain(kind);
        let size = truth.len() as u64;
        assert_eq!(
            decode_with(kind, &stream, size, None),
            Err(BcPackError::NoBlockTables { kind }),
            "no table, no blocks"
        );
        assert!(decode_with(kind, &stream, size, Some(&Tables::empty())).is_err());

        let (tables, summaries) = fitted(texture);
        let (made, found) = (made_up(kind), tables.of(kind).expect("a fitted mode"));
        let mode = mode(kind).expect("a mode of halves");
        assert!(found.pairs == made.pairs, "BC{kind}: every pair symbol");
        if mode.planes.iter().any(|plane| plane.half == Half::Colour) {
            assert!(
                found.quadrants == made.quadrants,
                "BC{kind}: every quadrant symbol"
            );
        }
        for slot in SLOTS {
            assert_eq!(
                found.preset[slot][..mode.fields()],
                made.preset[slot][..mode.fields()],
                "BC{kind} slot {slot}"
            );
        }
        let summary = summaries
            .iter()
            .find(|s| s.kind == kind)
            .expect("its summary");
        assert_eq!(
            (summary.bodies, summary.blocks, summary.unknown),
            (1, 256, 0)
        );
        let mismatch = summary.mean_mismatch().expect("a plain level beside it");
        assert!(
            mismatch < 0.001,
            "BC{kind} meets the level above: {mismatch}"
        );
        assert_eq!(summary.slots as usize, SLOTS.len());

        let (decoded, how) = decode_with(kind, &stream, size, Some(&tables)).expect("decodes");
        assert!(decoded == truth, "BC{kind}: the blocks coded");
        assert_eq!(
            how,
            Decode {
                calibrated: 256,
                ..Decode::default()
            }
        );
        assert_eq!(how.reading(Standing::default()), Reading::Calibrated);
    }
}

#[test]
fn a_fit_s_tallies_do_not_grow_with_the_bodies_it_reads_and_many_workers_fit_what_one_does() {
    let (texture, _, _) = chain(5);
    let mode = mode(5).expect("a mode of halves");
    let tables = ModeTables::empty().with_built_in(5);
    let bytes = |votes: &Votes| {
        let held = [&votes.aware, &votes.boot, &votes.pairs, &votes.quadrants];
        held.map(|tally| tally.capacity()).iter().sum::<usize>()
    };
    let mut one = Votes::new();
    vote(5, mode, &prepare(&texture, mode), &tables, &mut one, false);
    let mut many = Votes::new();
    for _ in 0..50 {
        vote(5, mode, &prepare(&texture, mode), &tables, &mut many, false);
    }
    assert_eq!(bytes(&one), bytes(&many));
    assert!(many.pairs.iter().sum::<u32>() == 50 * one.pairs.iter().sum::<u32>());

    // Forty copies read by as many workers as the machine gives, at most one texture each at a
    // time: the tables are the same from one run to the next, and no more than the workers' textures are held.
    let (held, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let read = |_: usize, _: bool| {
        let now = held.fetch_add(1, Ordering::SeqCst) + 1;
        most.fetch_max(now, Ordering::SeqCst);
        // A worker asks for its next texture only after it is done with the last.
        std::thread::sleep(std::time::Duration::from_millis(1));
        held.fetch_sub(1, Ordering::SeqCst);
        vec![again(&texture)]
    };
    let (of_many, _) = calibrate(40, &read, &mut |_, _| {}, &|| false).expect("not stopped");
    let (again_of_many, _) = calibrate(40, &read, &mut |_, _| {}, &|| false).expect("not stopped");
    assert!(of_many == again_of_many);
    assert!(of_many.covers(5));
    assert!(most.load(Ordering::SeqCst) <= MAX_WORKERS);
}
