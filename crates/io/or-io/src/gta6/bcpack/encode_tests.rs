//! Blocks coded here and read back through the tree's own decoder, bit for bit.

use super::super::bc6h::{shapes, write, FIELDS};
use super::super::bptc::anchors;
use super::super::calibrate::BUNDLED_TABLES;
use super::super::{decode_checked, lane_widths, lanes as read_lanes, supplied};
use super::of_bc7::{parse, Parsed, LAYOUTS};
use super::*;

/// A xorshift generator, so that a test draws the same values every run.
struct Rng(u64);

impl Rng {
    fn draw(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.draw() % n
    }

    fn bits(&mut self, bits: u32) -> u32 {
        (self.draw() & ((1u64 << bits) - 1)) as u32
    }
}

/// The coder's tables as the tree holds them.
fn tables() -> Tables {
    supplied::read(BUNDLED_TABLES).expect("the tree's tables read")
}

/// `blocks` coded, checked to read back through `tables`, and the body.
fn round_trip(kind: u8, blocks: &[u8], tables: Option<&Tables>) -> Vec<u8> {
    let body = encode(kind, blocks, tables).unwrap_or_else(|e| panic!("BC{kind}: {e}"));
    let (back, _) = decode_checked(kind, &body, blocks.len() as u64, tables, false)
        .unwrap_or_else(|e| panic!("BC{kind}: {e}"));
    assert!(back == blocks, "BC{kind} reads back otherwise");
    body
}

/// A BC7 block of the fields `parsed` holds, in the format's order.
fn bc7(parsed: &Parsed) -> [u8; 16] {
    let layout = LAYOUTS[parsed.mode];
    let (mut word, mut at) = (0u128, 0u32);
    let mut put = |value: u32, bits: u32| {
        word |= u128::from(value & ((1u32 << bits) - 1)) << at;
        at += bits;
    };
    put(1 << parsed.mode, parsed.mode as u32 + 1);
    put(parsed.partition as u32, layout.partition);
    put(parsed.rotation as u32, layout.rotation);
    put(parsed.selection as u32, layout.selection);
    for channel in 0..3 {
        for subset in &parsed.ends[..layout.subsets] {
            subset[channel]
                .iter()
                .for_each(|&value| put(value, layout.colour));
        }
    }
    if layout.alpha > 0 {
        for subset in &parsed.ends[..layout.subsets] {
            subset[3].iter().for_each(|&value| put(value, layout.alpha));
        }
    }
    for p in &parsed.p[..layout.subsets] {
        match layout.p {
            1 => p.iter().for_each(|&bit| put(bit, 1)),
            2 => put(p[0], 1),
            _ => {}
        }
    }
    let anchors = anchors(layout.subsets, parsed.partition);
    for (pixel, &index) in parsed.first.iter().enumerate() {
        put(index, layout.index - u32::from(anchors.contains(&pixel)));
    }
    if layout.second > 0 {
        for (pixel, &index) in parsed.second.iter().enumerate() {
            put(index, layout.second - u32::from(pixel == 0));
        }
    }
    word.to_le_bytes()
}

/// A BC7 block of mode 6 with no field set.
fn mode_6() -> Parsed {
    Parsed {
        mode: 6,
        partition: 0,
        rotation: 0,
        selection: 0,
        ends: [[[0; 2]; 4]; 3],
        p: [[0; 2]; 3],
        first: [0; 16],
        second: [0; 16],
    }
}

#[test]
fn the_entropy_layer_codes_lanes_of_every_width_back_to_their_symbols() {
    let mut rng = Rng(0x5EED);
    // Past one fragment, so that a lane holds several, each under its own model.
    let target = 5000;
    for kind in [1, 6, 7] {
        let widths = lane_widths(kind).expect("a mode");
        let lanes: Vec<Vec<u16>> = (widths.iter().enumerate())
            .map(|(lane, &width)| {
                (0..target)
                    .map(|at| match lane % 3 {
                        0 => 0,
                        1 => rng.bits(u32::from(width).min(2)) as u16,
                        _ if at > target / 2 => rng.bits(u32::from(width)) as u16,
                        _ => rng.bits(1) as u16,
                    })
                    .collect()
            })
            .collect();
        let stream = entropy::stream(kind, &lanes).expect("codes");
        let read = read_lanes(kind, &stream, 8 * target as u64).expect("decodes");
        assert!(read == lanes, "kind {kind}");
    }
}

#[test]
fn a_lane_of_zeros_codes_in_a_few_bytes_a_fragment() {
    let target = 3 * 4096;
    let lanes = vec![vec![0u16; target]; 12];
    let stream = entropy::stream(1, &lanes).expect("codes");
    // Three fragments a lane, each a header and a state of a few bytes.
    assert!(stream.len() < 12 * 3 * 8, "{} bytes", stream.len());
    assert_eq!(read_lanes(1, &stream, 8 * target as u64), Ok(lanes));
}

#[test]
fn a_symbol_too_wide_for_its_lane_is_refused() {
    let mut lanes = vec![vec![0u16; 4]; 12];
    // Lane 2 of BC1 is 5 bits wide.
    lanes[2][1] = 32;
    assert_eq!(
        entropy::stream(1, &lanes),
        Err(EncodeError::Wide {
            kind: 1,
            lane: 2,
            symbol: 32
        })
    );
}

#[test]
fn random_bc1_blocks_come_back_bit_for_bit_through_either_table() {
    let mut rng = Rng(0xB1);
    let blocks: Vec<u8> = (0..8 * 3000).map(|_| rng.draw() as u8).collect();
    let tables = tables();
    round_trip(1, &blocks, None);
    // Through supplied tables a body takes only symbols both tables read alike, so the built-in
    // read gives the same blocks; a quadrant no such symbol names is refused by name.
    match encode(1, &blocks, Some(&tables)) {
        Ok(body) => {
            let plain = super::super::decode(1, &body, blocks.len() as u64).ok();
            assert!(
                plain.as_deref() == Some(&blocks[..]),
                "the built-in read differs"
            );
            round_trip(1, &blocks, Some(&tables));
        }
        Err(e) => {
            let apart = tables
                .bc1_apart_counts()
                .is_some_and(|(_, symbols)| symbols > 0);
            assert!(
                matches!(e, EncodeError::Block { kind: 1, .. }) && apart,
                "{e}"
            );
        }
    }
}

#[test]
fn random_bc7_blocks_of_every_mode_come_back_bit_for_bit() {
    let mut rng = Rng(0xB7);
    let mut seen = [0usize; 8];
    let blocks: Vec<u8> = (0..4000)
        .flat_map(|_| {
            // Any bits after a mode's own are a block of that mode.
            let mode = rng.below(8) as u32;
            let word = u128::from(rng.draw()) << 64 | u128::from(rng.draw());
            let block = (word << (mode + 1)) | 1 << mode;
            seen[mode as usize] += 1;
            block.to_le_bytes()
        })
        .collect();
    assert!(seen.iter().all(|&n| n > 0));
    round_trip(7, &blocks, Some(&tables()));
}

#[test]
fn random_bc6h_blocks_of_every_mode_come_back_bit_for_bit() {
    let mut rng = Rng(0xB6);
    let mut blocks = Vec::new();
    for _ in 0..300 {
        for shape in shapes() {
            let fields: [u16; FIELDS] = std::array::from_fn(|field| {
                let depth = shape.depth(field);
                match depth {
                    0 => 0,
                    depth => (rng.bits(depth) << (16 - depth)) as u16,
                }
            });
            let partition = match shape.regions {
                2 => rng.below(32) as usize,
                _ => 0,
            };
            let depth = shape.index_depth();
            let anchors = anchors(shape.regions, partition);
            let indices: [u8; 16] = std::array::from_fn(|pixel| {
                let bits = depth - u32::from(anchors.contains(&pixel));
                rng.bits(bits) as u8
            });
            blocks.extend(write(shape, &fields, partition, &indices));
        }
    }
    round_trip(6, &blocks, Some(&tables()));
}

#[test]
fn bc7_blocks_that_refer_across_modes_come_back_bit_for_bit() {
    let mut rng = Rng(0x7E7);
    let mut blocks = Vec::new();
    for _ in 0..40 {
        // Mode 6, its indices under 8 so that the blocks after it can take their top bits.
        let mut a = mode_6();
        for end in &mut a.ends[0] {
            *end = [rng.bits(7), rng.bits(7)];
        }
        a.p[0] = [rng.bits(1), rng.bits(1)];
        a.first = std::array::from_fn(|_| rng.bits(3));
        a.first[1] = 4 + rng.bits(2);
        // Mode 5, whose every field is the top bits of the block before.
        let mut b = Parsed {
            mode: 5,
            ..mode_6()
        };
        for channel in 0..3 {
            b.ends[0][channel] = a.ends[0][channel];
        }
        b.ends[0][3] = a.ends[0][3].map(|alpha| alpha << 1);
        b.first = a.first.map(|index| index >> 2);
        // Mode 7, two subsets of five bits and a p-bit at each end, the second repeating the first.
        let mut c = Parsed {
            mode: 7,
            ..mode_6()
        };
        for subset in 0..2 {
            for channel in 0..4 {
                c.ends[subset][channel] = a.ends[0][channel].map(|value| value >> 2);
            }
            c.p[subset] = a.ends[0][0].map(|value| (value >> 1) & 1);
        }
        c.first = a.first.map(|index| index >> 2);
        for parsed in [&a, &b, &c] {
            let block = bc7(parsed);
            assert_eq!(parse(&block).as_ref(), Some(parsed));
            blocks.extend(block);
        }
    }
    let tables = tables();
    let lanes = of_bc7::lanes(&blocks, tables.bptc()).expect("lanes");
    // Blocks 1 and 2 name an earlier block for their indices.
    for block in [1, 2] {
        assert!(
            lanes[1][2 * block] | lanes[1][2 * block + 1] != 0,
            "block {block}"
        );
    }
    round_trip(7, &blocks, Some(&tables));
}

#[test]
fn bc6h_blocks_that_refer_across_modes_come_back_bit_for_bit() {
    let mut rng = Rng(0x6E6);
    let one = (shapes().iter())
        .position(|shape| shape.regions == 1 && shape.transformed)
        .expect("a mode of one region whose ends are differences");
    let two = (shapes().iter())
        .position(|shape| shape.regions == 2)
        .expect("a mode of two regions");
    let (one, two) = (&shapes()[one], &shapes()[two]);
    let mut blocks = Vec::new();
    for _ in 0..40 {
        let fields: [u16; FIELDS] = std::array::from_fn(|field| match one.depth(field) {
            0 => 0,
            depth => (rng.bits(depth) << (16 - depth)) as u16,
        });
        let indices: [u8; 16] = std::array::from_fn(|_| rng.bits(3) as u8);
        blocks.extend(write(one, &fields, 0, &indices));
        // Every field of the second region is what the block before leaves there.
        let held = of_bc6h::held(one, &fields, &indices);
        let next: [u16; FIELDS] = std::array::from_fn(|field| match two.depth(field) {
            0 => 0,
            depth => held.fields[field] & (0xFFFFu32 << (16 - depth)) as u16,
        });
        let next_indices = indices.map(|index| index >> 1);
        blocks.extend(write(two, &next, 0, &next_indices));
    }
    let lanes = of_bc6h::lanes(&blocks).expect("lanes");
    assert!(lanes[1][2] | lanes[1][3] != 0, "block 1 names block 0");
    round_trip(6, &blocks, Some(&tables()));
}

#[test]
fn a_smooth_picture_codes_smaller_than_its_blocks_in_every_mode() {
    let side = 64usize;
    let cells = || (0..side * side).map(move |at| (at % side, at / side));
    // BC1: two colours drifting over the picture, each block shaded left to right.
    let rgb = |r: usize, g: usize, b: usize| ((r & 31) << 11 | (g & 63) << 5 | (b & 31)) as u16;
    let shade = (0..16).fold(0u32, |word, pixel| {
        word | [0, 2, 3, 1][pixel % 4] << (2 * pixel)
    });
    let bc1: Vec<u8> = cells()
        .flat_map(|(x, y)| {
            let mut block = rgb(x / 2, y, (x + y) / 4).to_le_bytes().to_vec();
            block.extend(rgb(x / 2 + 4, y, (x + y) / 4).to_le_bytes());
            block.extend(shade.to_le_bytes());
            block
        })
        .collect();
    // BC7: mode 6, its ends drifting, each block shaded left to right.
    let bc7_blocks: Vec<u8> = cells()
        .flat_map(|(x, y)| {
            let mut block = mode_6();
            for (channel, end) in block.ends[0].iter_mut().enumerate().take(3) {
                *end = [((x + channel) & 127) as u32, ((x + y) / 2 + 10) as u32];
            }
            block.ends[0][3] = [127, 127];
            block.p[0] = [0, 1];
            block.first = std::array::from_fn(|pixel| 5 * (pixel % 4) as u32);
            bc7(&block)
        })
        .collect();
    // BC6H: one region of plain ends drifting, each block shaded left to right.
    let plain = (shapes().iter())
        .position(|shape| shape.regions == 1 && !shape.transformed)
        .map(|at| &shapes()[at])
        .expect("a mode of one region whose ends are not differences");
    let bc6h_blocks: Vec<u8> = cells()
        .flat_map(|(x, y)| {
            let fields: [u16; FIELDS] = std::array::from_fn(|field| match field {
                0..3 => (((4 * x + field) & 1023) << 6) as u16,
                3..6 => (((4 * y + 200) & 1023) << 6) as u16,
                _ => 0,
            });
            let indices = std::array::from_fn(|pixel| 5 * (pixel % 4) as u8);
            write(plain, &fields, 0, &indices)
        })
        .collect();
    let tables = tables();
    for (kind, blocks) in [(1, &bc1), (7, &bc7_blocks), (6, &bc6h_blocks)] {
        let body = round_trip(kind, blocks, Some(&tables));
        println!(
            "BC{kind}: {} bytes of blocks coded in {}",
            blocks.len(),
            body.len()
        );
        assert!(body.len() < blocks.len(), "BC{kind}");
    }
}

#[test]
fn modes_with_no_exact_read_and_blocks_of_no_mode_are_refused_by_name() {
    for kind in [3, 4, 5] {
        assert_eq!(encodable(kind, None), Err(EncodeError::NotExact { kind }));
        let why = EncodeError::NotExact { kind }.to_string();
        assert!(why.contains(&format!("BC{kind}")), "{why}");
    }
    let fitted = Tables::empty();
    for kind in [6, 7] {
        assert_eq!(encodable(kind, None), Err(EncodeError::NoTables { kind }));
        assert_eq!(
            encodable(kind, Some(&fitted)),
            Err(EncodeError::NoTables { kind })
        );
    }
    assert!(EncodeError::NoTables { kind: 6 }
        .to_string()
        .contains("BC6H"));
    for kind in [0, 2, 8] {
        assert_eq!(encodable(kind, None), Err(EncodeError::NotAMode { kind }));
    }
    assert_eq!(encodable(1, None), Ok(()));

    let tables = tables();
    assert_eq!(
        encode(1, &[0; 12], None),
        Err(EncodeError::Size {
            kind: 1,
            block: 8,
            len: 12
        })
    );
    let mut blocks = bc7(&mode_6()).to_vec();
    blocks.extend([0u8; 16]);
    assert!(matches!(
        encode(7, &blocks, Some(&tables)),
        Err(EncodeError::Block {
            kind: 7,
            block: 1,
            ..
        })
    ));
    // Header 0x13 is one the BC6H format reserves.
    let mut reserved = [0u8; 16];
    reserved[0] = 0x13;
    assert!(matches!(
        encode(6, &reserved, Some(&tables)),
        Err(EncodeError::Block {
            kind: 6,
            block: 0,
            ..
        })
    ));
}

/// Coded bodies of an Xbox build's loose packs, read through the tree's tables, coded again and
/// read back as the same blocks; nothing is written.
#[test]
fn coded_bodies_of_the_build_code_again_to_their_own_blocks() {
    use std::io::{Read, Seek, SeekFrom};

    use crate::gta6::ttpf::{Envelope, TexturePack};

    /// The largest body read, and the most of each mode.
    const LARGEST: u64 = 64 << 10;
    const EACH_MODE: usize = 6;
    let root = std::env::var_os("OPENRAGE_GTA6_BUILD")
        .map(std::path::PathBuf::from)
        .filter(|root| root.join("data").is_dir() && !root.join("eboot.bin").is_file());
    let Some(root) = root else {
        or_test_support::skip_install(
            "coded bodies of an Xbox build coded again",
            format_args!("set OPENRAGE_GTA6_BUILD to an Xbox build"),
        );
        return;
    };
    let (mut packs, mut folders) = (Vec::new(), vec![root]);
    while let Some(folder) = folders.pop() {
        for path in (std::fs::read_dir(&folder).into_iter().flatten().flatten()).map(|e| e.path()) {
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|ext| ext == "ttpf") {
                packs.push(path);
            }
        }
    }
    packs.sort();
    let tables = tables();
    // By codec kind: bodies coded again, their stored bytes, the bytes coded here, and bodies the decoder refused.
    let mut counts: std::collections::BTreeMap<u8, [usize; 4]> = Default::default();
    let enough = |counts: &std::collections::BTreeMap<u8, [usize; 4]>, kind: u8| {
        counts.get(&kind).is_some_and(|n| n[0] + n[3] >= EACH_MODE)
    };
    'packs: for path in &packs {
        let Ok(pack) = TexturePack::open(path) else {
            continue;
        };
        if pack.envelope() != Envelope::Rows {
            continue;
        }
        let Ok(mut file) = std::fs::File::open(path) else {
            continue;
        };
        for row in 1..pack.rows.len().saturating_sub(1) {
            let (this, next) = (pack.rows[row], pack.rows[row + 1]);
            let kind = this.kind;
            let size = next.virtual_address.saturating_sub(this.virtual_address);
            let end = next.offset.saturating_sub(u64::from(this.pad));
            if !matches!(kind, 1 | 6 | 7)
                || enough(&counts, kind)
                || size == 0
                || size > LARGEST
                || end <= this.offset
                || next.offset > pack.size_on_disk()
            {
                continue;
            }
            let mut stored = vec![0u8; (end - this.offset) as usize];
            let read = file
                .seek(SeekFrom::Start(this.offset))
                .and_then(|_| file.read_exact(&mut stored));
            if read.is_err() {
                continue;
            }
            let at = format!("{} row {row}", path.display());
            let count = counts.entry(kind).or_default();
            let Ok((blocks, _)) = decode_checked(kind, &stored, size, Some(&tables), false) else {
                count[3] += 1;
                continue;
            };
            let body = encode(kind, &blocks, Some(&tables)).unwrap_or_else(|e| panic!("{at}: {e}"));
            let (back, _) = decode_checked(kind, &body, size, Some(&tables), false)
                .unwrap_or_else(|e| panic!("{at}: {e}"));
            assert!(back == blocks, "{at}: reads back otherwise");
            count[0] += 1;
            count[1] += stored.len();
            count[2] += body.len();
            if [1, 6, 7].into_iter().all(|kind| enough(&counts, kind)) {
                break 'packs;
            }
        }
    }
    for (kind, [bodies, stored, coded, refused]) in &counts {
        println!(
            "BC{kind}: {bodies} bodies coded again, {stored} bytes stored and {coded} coded here \
             ({:.1} %), {refused} the decoder refused",
            100.0 * *coded as f64 / (*stored).max(1) as f64
        );
    }
    assert!(
        counts.values().any(|n| n[0] > 0),
        "no coded body of the build was coded again"
    );
}
