//! A made-up tables file, which no coder holds: read, it has to give the tables it was made from,
//! and a body coded through them has to decode as no estimate.
// Outside a test build the made-up fixtures take a few of these helpers and the rest lie unused.
#![cfg_attr(not(test), allow(dead_code, unused_imports))]

use super::super::bptc::RANKS;
use super::super::calibrate::tests::coded_lanes;
use super::super::planes::blocks;
use super::super::tests::encode;
use super::super::{decode_with, Decode};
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

/// The partition a made-up file gives each place among the ranks of mode 0, and of mode 2.
fn made_up_order0(position: usize) -> usize {
    (position * 7 + 3) % 16
}

fn made_up_order2(position: usize) -> usize {
    (position * 37 + 11) % 64
}

/// The four places a made-up file gives each symbol of a quadrant table, 2 bits each: BC1's,
/// and that of BC3's colour.
fn made_up_quadrant(colour_of_bc3: bool, symbol: usize) -> usize {
    match colour_of_bc3 {
        false => (symbol * 77 + 5) % 256,
        true => (symbol * 33 + 7) % 256,
    }
}

/// The two places a made-up file gives each symbol of pair table `table`, of the file's index
/// tables: every pair of places is some symbol's.
fn made_up_places(table: usize, symbol: usize) -> [usize; 2] {
    let (row, column) = (symbol / 8, symbol % 8);
    [(column + table) % 8, (3 * row + column + table) % 8]
}

/// A file no coder holds, in the layout of a tables file.
pub(in crate::gta6) fn made_up_file() -> Vec<u8> {
    let mut file = Vec::with_capacity(length());
    for model in 0..128 {
        let built_in = &FREQ_TABLE[model / 16][model % 16];
        file.extend(built_in[..9].iter().flat_map(|word| word.to_le_bytes()));
    }
    for (table, symbols) in LENGTHS[1..6].iter().copied().enumerate() {
        file.extend((0..symbols).map(|symbol| match table {
            0 => made_up_quadrant(false, symbol) as u8,
            2 => made_up_quadrant(true, symbol) as u8,
            _ => {
                let [first, second] = made_up_places(table, symbol);
                (first | second << 4) as u8
            }
        }));
    }
    let modes = made_up_modes();
    let mut words = vec![0u8; LENGTHS[6]];
    for first in 0..32u16 {
        for second in 0..16u16 {
            let Some(sig) = Sig::of(first, second, &modes) else {
                continue;
            };
            let partition = match sig.mode {
                0 => made_up_order0(sig.position),
                2 => made_up_order2(sig.position),
                1 | 3 | 7 => 63 - sig.position,
                _ => 0,
            };
            let word = sig.mode
                | sig.rotation() << 3
                | sig.selection() << 5
                | sig.subsets() << 6
                | partition << 8;
            let at = 2 * usize::from(second << 5 | first);
            words[at..at + 2].copy_from_slice(&(word as u16).to_le_bytes());
        }
    }
    file.extend(words);
    let colour = |entry: usize| (0..6).map(move |k| ((entry * 7 + 33 * k + 9) % 32) as u8);
    let ends =
        |entry: usize, count: usize| (0..count).map(move |k| ((entry * 5 + 17 * k) % 256) as u8);
    for entry in 0..ENTRIES {
        file.extend(colour(entry).chain([0; 16]));
    }
    for entry in 0..ENTRIES {
        file.extend(colour(entry).chain(ends(entry, 2)).chain([0; 32]));
    }
    for entry in 0..ENTRIES {
        file.extend(ends(entry, 2).chain([0; 16]));
    }
    for entry in 0..ENTRIES {
        file.extend(ends(entry, 4).chain([0; 32]));
    }
    for entry in 0..ENTRIES {
        file.push(1);
        for field in 0..12 {
            file.extend((((entry * 131 + field * 977 + 5) % 4096) as u16 * 16).to_le_bytes());
        }
        // Indices of 3 bits in the even entries, of 4 in the odd ones.
        file.push(if entry % 2 == 0 { 3 } else { 11 });
        for pixel in 0..16 {
            file.extend((((entry + 5 * pixel) % 8) as i16 - 4).to_le_bytes());
        }
    }
    for entry in 0..ENTRIES {
        // A block of mode 6, which says no subsets of its own.
        file.extend(6u16.to_le_bytes());
        for value in 0..24 {
            let end = if value < 8 {
                (entry * 13 + value * 29 + 5) % 256
            } else {
                0
            };
            file.extend(((end as u16) << 8).to_le_bytes());
        }
        file.extend([4, 0]);
        for pixel in 0..16 {
            file.extend((((entry + 5 * pixel) % 16) as i16 - 8).to_le_bytes());
        }
        file.extend([0; 32]);
    }
    file
}

#[test]
fn a_body_through_supplied_tables_is_no_estimate_and_bc1_reads_them_in_place_of_its_own() {
    let tables = read(&made_up_file()).expect("reads");
    for kind in [1, 3, 4, 5] {
        let own = tables.of(kind).expect("a mode of halves");
        let made = coded_lanes(kind, 64, own);
        let truth = blocks(kind, &made, own).expect("rebuilds");
        assert_eq!(truth.unknown, 0, "a file gives every slot and symbol");
        let (stream, size) = (encode(kind, &made), truth.bytes.len() as u64);

        let (decoded, how) = decode_with(kind, &stream, size, Some(&tables)).expect("decodes");
        assert!(decoded == truth.bytes, "BC{kind}");
        let through_the_file = Decode {
            supplied: 64,
            kinds: 1 << kind,
            unseconded: how.unseconded,
            ..Decode::default()
        };
        assert_eq!(how, through_the_file, "BC{kind} is no estimate");
        // The made-up BC1 values are not the built-in ones, and its blocks that read one say so.
        assert_eq!(how.unseconded > 0, kind == 1, "BC{kind}");

        // The same values held as a fit holds them are an estimate, and BC1's then stand under
        // its built-in ones, which are not the made-up file's.
        let fitted = Tables {
            supplied: 0,
            ..tables.clone()
        };
        let (decoded, how) = decode_with(kind, &stream, size, Some(&fitted)).expect("decodes");
        assert_eq!((how.calibrated, how.unknown), (64, 0), "BC{kind}");
        assert_eq!(decoded == truth.bytes, kind != 1, "BC{kind}");
    }
}

#[test]
fn a_file_that_is_not_the_coder_s_tables_is_refused_by_what_is_wrong_with_it() {
    let file = made_up_file();
    let with = |at: usize, change: fn(u8) -> u8| {
        let mut other = file.clone();
        other[at] = change(other[at]);
        read(&other)
    };
    assert_eq!(
        read(&file[1..]),
        Err(SuppliedError::Length { len: length() - 1 })
    );
    assert_eq!(
        with(18 * 40, |byte| byte ^ 1),
        Err(SuppliedError::Model { model: 40 })
    );

    let refused = |found: Result<Tables, SuppliedError>| match found {
        Err(SuppliedError::Value { table, entry, .. }) => Some((table, entry)),
        _ => None,
    };
    // A third bit in a place of a pair.
    assert_eq!(
        refused(with(start(4) + 9, |byte| byte | 8)),
        Some(("BC4's table of pairs", 9))
    );
    // A colour field wider than 5 bits, in entry 2 of BC1's list and of BC3's.
    assert_eq!(
        refused(with(start(7) + 2 * 22, |_| 32)),
        Some(("BC1's presets", 2))
    );
    assert_eq!(
        refused(with(start(8) + 2 * 40, |_| 32)),
        Some(("BC3's presets", 2))
    );
    // No mode 15, and an index of 4 bits where the entry's mode has 3.
    assert_eq!(
        refused(with(start(11) + 58 + 25, |_| 15)),
        Some(("BC6H's presets", 1))
    );
    assert_eq!(
        refused(with(start(11) + 26, |_| 4)),
        Some(("BC6H's presets", 0))
    );
    // An end past its top byte, a depth no index has, and a second index set.
    assert_eq!(
        refused(with(start(12) + 2, |_| 1)),
        Some(("BC7's presets", 0))
    );
    assert_eq!(
        refused(with(start(12) + 116 + 50, |_| 5)),
        Some(("BC7's presets", 1))
    );
    assert_eq!(
        refused(with(start(12) + 51, |_| 2)),
        Some(("BC7's presets", 0))
    );

    // Lane 15's pairs: the first rank is mode 0's first place, which a file may give any
    // partition under 16, and whose rotation, subsets and mode it may not make up.
    let first = start(6);
    assert!(word(&file, first) & 7 == 0, "symbols 0 and 0 are rank 0");
    let table = "BC7's table of lane 15's pairs";
    assert_eq!(refused(with(first, |byte| byte | 8)), Some((table, 0)));
    assert_eq!(refused(with(first, |byte| byte ^ 0x40)), Some((table, 0)));
    assert_eq!(refused(with(first + 1, |byte| byte | 16)), Some((table, 0)));
    // Two places of mode 0 with one partition leave a partition unnamed.
    assert!(refused(with(first + 1, |byte| byte ^ 1)).is_some());
    // One pair more of mode 0 than it has partitions: the pair of the first rank no mode has.
    let spare = (0..32u16)
        .flat_map(|a| (0..16u16).map(move |b| (a, b)))
        .find(|&(a, b)| bptc::rank(a, b) == Some(285))
        .expect("a pair of every rank");
    let at = first + 2 * usize::from(spare.1 << 5 | spare.0);
    assert_eq!(word(&file, at), 0);
    assert!(refused(with(at + 1, |_| 3)).is_some());
}

/// The stream of `count` made-up blocks of codec kind `kind`, a mode of halves, coded through
/// the tables of [`made_up_file`]; the blocks; and those tables.
pub(in crate::gta6) fn supplied_body(kind: u8, count: usize) -> (Vec<u8>, Vec<u8>, Tables) {
    let tables = read(&made_up_file()).expect("reads");
    let own = tables.of(kind).expect("a mode of halves");
    let made = coded_lanes(kind, count, own);
    let truth = blocks(kind, &made, own).expect("rebuilds");
    (encode(kind, &made), truth.bytes, tables)
}

/// `file` with entries `a` and `b` of preset list `list`, of the six, changed over.
pub(in crate::gta6) fn with_entries_swapped(
    file: &[u8],
    list: usize,
    a: usize,
    b: usize,
) -> Vec<u8> {
    let (from, size) = (start(7 + list), ENTRY[list]);
    let mut out = file.to_vec();
    let entry = |e: usize| from + e * size..from + (e + 1) * size;
    out[entry(a)].copy_from_slice(&file[entry(b)]);
    out[entry(b)].copy_from_slice(&file[entry(a)]);
    out
}

#[test]
fn lane1_index_prediction_and_preset_indices_for_bc1_bc3_bc4_and_bc5() {
    use super::super::planes::{code_to_place2, place_to_code2};

    let mut file = made_up_file();
    // Fill preset slot 255 (entry 0) in lists 7..10 (BC1, BC3, BC4, BC5) with non-zero linear places.
    let bc1_entry = start(7);
    for pixel in 0..16 {
        file[bc1_entry + 6 + pixel] = ((pixel + 1) % 4) as u8;
    }
    let bc3_entry = start(8);
    for pixel in 0..16 {
        file[bc3_entry + 8 + pixel] = ((pixel + 2) % 8) as u8;
        file[bc3_entry + 24 + pixel] = ((pixel + 1) % 4) as u8;
    }
    let bc4_entry = start(9);
    for pixel in 0..16 {
        file[bc4_entry + 2 + pixel] = ((pixel + 3) % 8) as u8;
    }
    let bc5_entry = start(10);
    for pixel in 0..16 {
        file[bc5_entry + 4 + pixel] = ((pixel + 1) % 8) as u8;
        file[bc5_entry + 20 + pixel] = ((pixel + 4) % 8) as u8;
    }
    let tables = read(&file).expect("modified file parses");

    // Verify BC1 preset indices (entry 0 -> slot 255) & lane-1 history prediction.
    // Find quadrant symbol holding codes [2, 2, 2, 2] or use symbol 0 directly.
    let bc1_t = tables.of(1).expect("BC1");
    let bc1_sym = 3usize; // non-zero symbol
    let qcodes = bc1_t.quadrants[bc1_sym];
    let mut lanes1 = vec![vec![0u16; 2]; 12];
    // block 0: ix_back=1 (slot 255), ep_back=1 (slot 255), block 1: ix_back=1 (block 0), ep_back=1
    lanes1[1][0] = 1;
    lanes1[1][1] = 1;
    for lane in &mut lanes1[8..12] {
        lane[0] = 0; // whatever symbol 0 adds
        lane[1] = bc1_sym as u16;
    }
    let s1 = encode(1, &lanes1);
    let (dec1, _) = super::super::decode_with(1, &s1, 16, Some(&tables)).expect("BC1 decodes");
    let mut b0_places = [0u8; 16];
    let mut b0_word = 0u32;
    let sym0_q = bc1_t.quadrants[0];
    for (q, (left, top)) in [(0usize, 0usize), (2, 0), (0, 2), (2, 2)]
        .into_iter()
        .enumerate()
    {
        for j in 0..4 {
            let pixel = 4 * (top + j / 2) + left + j % 2;
            let c0 = ((sym0_q >> (2 * j)) & 3) as u8;
            let p0 =
                (bc1_t.preset_indices.as_ref().unwrap()[255][0][pixel] + code_to_place2(c0)) & 3;
            b0_places[pixel] = p0;
            b0_word |= u32::from(place_to_code2(p0)) << (2 * pixel);
            let _ = q;
        }
    }
    let mut b1_word = 0u32;
    for (left, top) in [(0usize, 0usize), (2, 0), (0, 2), (2, 2)] {
        for j in 0..4 {
            let pixel = 4 * (top + j / 2) + left + j % 2;
            let c1 = ((qcodes >> (2 * j)) & 3) as u8;
            let p1 = (b0_places[pixel] + code_to_place2(c1)) & 3;
            b1_word |= u32::from(place_to_code2(p1)) << (2 * pixel);
        }
    }
    assert_eq!(&dec1[4..8], &b0_word.to_le_bytes());
    assert_eq!(&dec1[12..16], &b1_word.to_le_bytes());

    // Verify BC3, BC4, and BC5 decode cleanly with block 0 reading slot 255 (`ix_back = 1`) and
    // block 1 predicting from block 0 (`ix_back = 1`), producing distinct output when preset != 0.
    let zero_tables = read(&made_up_file()).expect("zero preset indices file parses");
    for kind in [3u8, 4, 5] {
        let m = crate::gta6::bcpack::planes::mode(kind).expect("mode");
        let syms = 2 * m.elements;
        let mut lanes = vec![vec![0u16; syms]; 12];
        // Both block 0 (preset slot 255) and block 1 (history block 0) set index_back = 1.
        lanes[1][0] = 1;
        lanes[1][m.elements] = 1;
        for lane in &mut lanes[4..12] {
            lane[syms - 1] = 1;
        }
        let s = encode(kind, &lanes);
        let size = (2 * m.block_bytes()) as u64;
        let (with_preset, how) =
            super::super::decode_with(kind, &s, size, Some(&tables)).expect("decodes with preset");
        assert_eq!(how.unknown, 0, "BC{kind}");
        let (with_zero, _) = super::super::decode_with(kind, &s, size, Some(&zero_tables))
            .expect("decodes with zero preset");
        assert_ne!(
            with_preset, with_zero,
            "BC{kind} non-zero preset_indices must affect output"
        );
    }
}
