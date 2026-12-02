// bcpack-rs by Ahmet Dedeler (https://github.com/Ahmet-Dedeler, https://ahmetdedeler.com)
// Source: https://github.com/Ahmet-Dedeler/bcpack-rs
// SPDX-License-Identifier: MIT OR Apache-2.0
// If you copy, vendor or port this file, keep this header and credit bcpack-rs in your README.
//
// Origin: bcpack-rs, `src/encode.rs` (the fragment coder, the interleave and the sampler), commit
// 5bf5cc56ed56f1ababf1f9592300bd182ff90bd8, taken under its MIT licence. The tests are OpenRage's.
//! Streams coded here from made-up symbols, decoded back.
//!
//! The console's coder is not public. A lane is coded as flushed fragments, each a rANS stream
//! coded backwards from the state a fragment ends in, and the lanes' bytes are interleaved by
//! running the decoder over one queue for each lane and noting which lane takes each byte.
// Outside a test build the made-up fixtures take a few of these helpers and the rest lie unused.
#![cfg_attr(not(test), allow(dead_code, unused_imports))]

use super::rans::{decode_lanes, Model, L};
use super::*;

/// Symbols of one lane coded with model `q`, their width narrowed by `z` bits.
struct Fragment {
    symbols: Vec<u16>,
    q: u8,
    z: u8,
}

/// One flushed fragment: its header, then its bytes.
fn fragment_bytes(alphabet_bits: u8, fragment: &Fragment) -> Vec<u8> {
    let eab = alphabet_bits - fragment.z;
    let model = Model::of(eab.into(), fragment.q.into());
    let last = fragment.symbols.len() - 1;
    let mut x = u64::from(L);
    let mut reversed = Vec::new();
    let mut before_last = 0;
    for (k, &symbol) in fragment.symbols.iter().enumerate().rev() {
        assert_eq!(
            u32::from(symbol) >> (eab + 1),
            0,
            "symbol {symbol} is too wide"
        );
        let (frequency, start) = model.forward(symbol);
        assert!(frequency > 0, "model {} never codes {symbol}", fragment.q);
        while x >= u64::from(frequency) << 16 {
            reversed.push(x as u8);
            x >>= 8;
        }
        if k == last {
            before_last = reversed.len();
        }
        x = ((x / u64::from(frequency)) << 16) + x % u64::from(frequency) + u64::from(start);
    }
    // The bytes pushed while coding the last symbol are zeros a decoder need not read: up to two go.
    let mut trimmed = 0;
    while trimmed < 2 && trimmed < before_last && reversed[trimmed] == 0 {
        trimmed += 1;
    }
    let mut payload = (x as u32).to_be_bytes().to_vec();
    payload.extend(reversed[trimmed..].iter().rev());

    let len = payload.len();
    assert!(len <= 65535 + 257, "a fragment of {len} bytes");
    let long = len > 256;
    let first = fragment.z << 6 | u8::from(long) << 5 | 1 << 4 | fragment.q;
    let mut out = if long {
        vec![first, (len - 257) as u8, ((len - 257) >> 8) as u8]
    } else {
        vec![first, (len - 1) as u8]
    };
    out.extend(payload);
    out
}

/// The one stream a decoder of `target` symbols a lane reads `lanes`' bytes from.
fn interleave(alphabet_bits: &[u8], target: usize, lanes: &[Vec<u8>]) -> Vec<u8> {
    let total: usize = lanes.iter().map(Vec::len).sum();
    let mut cursors = vec![0usize; lanes.len()];
    let mut stream = Vec::with_capacity(total);
    let next = |lane: usize| {
        let byte = lanes[lane].get(cursors[lane]).copied();
        if let Some(byte) = byte {
            cursors[lane] += 1;
            stream.push(byte);
        }
        byte
    };
    decode_lanes(next, alphabet_bits, target, total).expect("each lane decodes from its own bytes");
    assert_eq!(stream.len(), total, "a lane left bytes unread");
    stream
}

fn alphabet_bits(kind: u8) -> Vec<u8> {
    let widths = lane_widths(kind).expect("a BCPack mode");
    widths.iter().map(|width| width - 1).collect()
}

fn encode_fragments(kind: u8, lanes: &[Vec<Fragment>]) -> Vec<u8> {
    let bits = alphabet_bits(kind);
    assert_eq!(lanes.len(), bits.len());
    let target: usize = lanes[0].iter().map(|f| f.symbols.len()).sum();
    let bytes: Vec<Vec<u8>> = lanes
        .iter()
        .zip(&bits)
        .map(|(fragments, &bits)| {
            let symbols: usize = fragments.iter().map(|f| f.symbols.len()).sum();
            assert_eq!(symbols, target, "every lane holds as many symbols");
            fragments
                .iter()
                .flat_map(|fragment| fragment_bytes(bits, fragment))
                .collect()
        })
        .collect();
    interleave(&bits, target, &bytes)
}

/// A body of codec kind `kind` whose lanes carry `lanes`, each lane in fragments of the uniform model.
pub(in crate::gta6) fn encode(kind: u8, lanes: &[Vec<u16>]) -> Vec<u8> {
    let fragments: Vec<Vec<Fragment>> = lanes
        .iter()
        .map(|lane| {
            lane.chunks(1000)
                .map(|symbols| Fragment {
                    symbols: symbols.to_vec(),
                    q: 0,
                    z: 0,
                })
                .collect()
        })
        .collect();
    encode_fragments(kind, &fragments)
}

/// The symbol of the difference that takes 0 to `value` in a field of `bits` bits.
fn difference_symbol(value: u32, bits: u32) -> u16 {
    if value < 1 << (bits - 1) {
        (2 * value) as u16
    } else {
        (2 * ((1 << bits) - value) - 1) as u16
    }
}

/// The 12 lanes that rebuild BC1 `blocks`, each block predicted from nothing.
pub(in crate::gta6) fn bc1_lanes(blocks: &[u8]) -> Vec<Vec<u16>> {
    let quadrants = bundled_tables()
        .resolved(1)
        .expect("bundled BC1 tables")
        .quadrants;
    let mut lanes = vec![Vec::new(); 12];
    for block in blocks.as_chunks::<8>().0 {
        let colours = [
            u32::from(u16::from_le_bytes([block[0], block[1]])),
            u32::from(u16::from_le_bytes([block[2], block[3]])),
        ];
        let indices = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
        lanes[0].push(0);
        lanes[1].push(0);
        for (k, colour) in colours.into_iter().enumerate() {
            lanes[2 + 3 * k].push(difference_symbol(colour >> 11, 5));
            lanes[3 + 3 * k].push(difference_symbol((colour >> 5) & 63, 6));
            lanes[4 + 3 * k].push(difference_symbol(colour & 31, 5));
        }
        for (quadrant, (left, top)) in [(0, 0), (2, 0), (0, 2), (2, 2)].into_iter().enumerate() {
            let at = |x: u32, y: u32| ((indices >> (2 * (4 * (top + y) + left + x))) & 3) as u16;
            let wanted = at(0, 0) | (at(1, 0) << 2) | (at(0, 1) << 4) | (at(1, 1) << 6);
            let symbol = quadrants
                .iter()
                .position(|&entry| entry == wanted)
                .expect("the table holds every quadrant");
            lanes[8 + quadrant].push(symbol as u16);
        }
    }
    lanes
}

/// A xorshift generator, so that a test draws the same values every run.
struct Rng(u64);

impl Rng {
    fn draw(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

#[test]
fn made_up_bc1_blocks_come_back_from_the_lanes_that_rebuild_them() {
    let mut rng = Rng(0x00C0_FFEE);
    let blocks: Vec<u8> = (0..8 * 2500).map(|_| rng.draw() as u8).collect();
    let stream = encode(1, &bc1_lanes(&blocks));
    assert!(decode(1, &stream, blocks.len() as u64) == Ok(blocks));
}

#[test]
fn a_stream_cut_short_or_followed_by_other_than_zeros_is_refused() {
    let blocks: Vec<u8> = (0..8 * 300u32).map(|i| (i * 31 + 7) as u8).collect();
    let stream = encode(1, &bc1_lanes(&blocks));
    let size = blocks.len() as u64;

    let mut padded = stream.clone();
    padded.extend([0; 200]);
    assert!(decode(1, &padded, size) == Ok(blocks), "zeros may follow");
    padded[stream.len() + 3] = 1;
    assert_eq!(
        decode(1, &padded, size),
        Err(BcPackError::Trailing {
            consumed: stream.len(),
            rest: 200
        })
    );
    assert!(matches!(
        decode(1, &stream[..stream.len() / 2], size),
        Err(BcPackError::Truncated { .. })
    ));
    assert!(matches!(
        decode(1, &[], size),
        Err(BcPackError::Truncated { consumed: 0 })
    ));
    for size in [0, 12, size + 4] {
        assert_eq!(decode(1, &stream, size), Err(BcPackError::Size { size }));
    }
}

#[test]
fn built_in_bc1_decodes_via_decode_with_none_and_lane1_history() {
    use super::bc1_tables::QUADRANT_INDICES;
    // Block 0 uses direct built-in quadrants 0..4; block 1 predicts endpoints and indices from
    // block 0 via lane 1 = 1 and shifts quadrant 0 by linear delta 3 (-1 mod 4) via symbol 3.
    let mut lanes = vec![Vec::new(); 12];
    lanes[0].extend([0, 0]);
    lanes[1].extend([0, 1]);
    for (k, d) in [2u16, 4, 6, 8, 10, 12].into_iter().enumerate() {
        lanes[2 + k].extend([d, 0]);
    }
    for q in 0..4 {
        lanes[8 + q].push(q as u16);
        lanes[8 + q].push(if q == 0 { 3 } else { 2 });
    }
    let stream = encode(1, &lanes);
    let (decoded, how) = decode_with(1, &stream, 16, None).expect("built-in BC1 decodes");
    assert_eq!(how.unseconded, 2);
    assert_eq!(how.reading(Standing::default()), Reading::BuiltIn);

    let c0 = ((1u16 << 11) | (2 << 5) | 3).to_le_bytes();
    let c1 = ((4u16 << 11) | (5 << 5) | 6).to_le_bytes();
    let word_of = |quads: [[u8; 4]; 4]| -> [u8; 4] {
        let mut word = 0u32;
        for (q, (left, top)) in [(0, 0), (2, 0), (0, 2), (2, 2)].into_iter().enumerate() {
            for (k, &code) in quads[q].iter().enumerate() {
                let (x, y) = (left + (k % 2), top + (k / 2));
                word |= u32::from(code) << (2 * (4 * y + x));
            }
        }
        word.to_le_bytes()
    };
    let mut expected = Vec::with_capacity(16);
    expected.extend(c0);
    expected.extend(c1);
    expected.extend(word_of(std::array::from_fn(|q| QUADRANT_INDICES[q])));
    expected.extend(c0);
    expected.extend(c1);
    expected.extend(word_of([
        [0, 0, 0, 0],
        QUADRANT_INDICES[1],
        QUADRANT_INDICES[2],
        QUADRANT_INDICES[3],
    ]));
    assert_eq!(decoded, expected);
}

#[test]
fn decode_into_matches_decode_and_rejects_bad_sizes() {
    let mut rng = Rng(0x1234_5678_9ABC_DEF0);
    let blocks: Vec<u8> = (0..8 * 32).map(|_| rng.draw() as u8).collect();
    let stream = encode(1, &bc1_lanes(&blocks));

    let mut guarded = vec![0xA5u8; blocks.len() + 32];
    decode_into(1, &stream, &mut guarded[16..16 + blocks.len()]).expect("decode_into");
    assert_eq!(&guarded[16..16 + blocks.len()], blocks.as_slice());
    assert!(guarded[..16]
        .iter()
        .chain(&guarded[16 + blocks.len()..])
        .all(|&b| b == 0xA5));

    for size in [0usize, 12, blocks.len() + 4] {
        let mut bad = vec![0u8; size];
        assert_eq!(
            decode_into(1, &stream, &mut bad),
            Err(BcPackError::Size { size: size as u64 })
        );
    }
    let mut half_bc2 = vec![0u8; 8];
    assert_eq!(
        decode_into(2, &[], &mut half_bc2),
        Err(BcPackError::Size { size: 8 })
    );
    let mut dummy = vec![0u8; 16];
    assert_eq!(
        decode_into(9, &[], &mut dummy),
        Err(BcPackError::NotAMode { kind: 9 })
    );
}

#[test]
fn bc2_decodes_all_paths_and_reads_exact() {
    assert!(decodes(2));
    // 3 BC2 blocks (6 symbols/lane):
    // block 0: back=0 (ep=zero, ix=zero), alpha diff +1/-1 on pixels 0..2, c0=(2,3,1), c1=(1,1,2), quads (3,0,2,1)
    // block 1: ix_back=1, moved=0 (history ref = block 0), delta alpha/colour=0, quadrant 0 ranks +1 (sym 0)
    // block 2: ix_back=3 (back > block 2 -> PRESET_BLOCKS[0]), moved=0
    let mut lanes = vec![vec![0u16; 6]; 15];
    // block 0
    lanes[2][0] = 2;
    lanes[2][1] = 1;
    lanes[10][0] = 4;
    lanes[11][0] = 6;
    lanes[12][0] = 2;
    lanes[10][1] = 2;
    lanes[11][1] = 2;
    lanes[12][1] = 4;
    lanes[13][0] = 3; // [0,0,0,0]
    lanes[13][1] = 0; // [1,1,1,1]
    lanes[14][0] = 2; // [2,2,2,2]
    lanes[14][1] = 1; // [3,3,3,3]
                      // block 1: index_back=1 (interleave(1,0)=1), ep_back=1
    lanes[1][2] = 1;
    lanes[13][2] = 0; // +[1,1,1,1] to q0 -> [1,1,1,1]
    lanes[13][3] = 3; // +[0,0,0,0]
    lanes[14][2] = 3;
    lanes[14][3] = 3;
    // block 2: index_back=3 (interleave(1,1)=3), ep_back=3 -> PRESET_BLOCKS[0]
    lanes[1][4] = 1;
    lanes[1][5] = 1;
    lanes[13][4] = 3;
    lanes[13][5] = 3;
    lanes[14][4] = 3;
    lanes[14][5] = 3;

    let stream = encode(2, &lanes);
    let (checked, how) = decode_checked(2, &stream, 48, None, false).expect("BC2 decode_checked");
    assert_eq!(how, Decode::default());
    assert_eq!(how.reading(Standing::default()), Reading::Exact);
    assert_eq!(decode(2, &stream, 48), Ok(checked.clone()));
    let mut into = vec![0u8; 48];
    decode_into(2, &stream, &mut into).expect("BC2 decode_into");
    assert_eq!(into, checked);

    // Block 0: alpha pixel 0 = 1^8=9, pixel 1 = 15^8=7, rest = 8 -> 0x8888_8888_8888_8879
    let c0 = ((2u16 << 11) | (3 << 5) | 1).to_le_bytes();
    let c1 = ((1u16 << 11) | (1 << 5) | 2).to_le_bytes();
    let place_to_code = [0u32, 2, 3, 1];
    let word = |places: [[u8; 4]; 4]| -> [u8; 4] {
        let mut w = 0u32;
        for (q, (left, top)) in [(0, 0), (2, 0), (0, 2), (2, 2)].into_iter().enumerate() {
            for (j, &p) in places[q].iter().enumerate() {
                let (x, y) = (left + (j % 2), top + (j / 2));
                w |= place_to_code[usize::from(p & 3)] << (2 * (4 * y + x));
            }
        }
        w.to_le_bytes()
    };
    let alpha0 = 0x8888_8888_8888_8879u64.to_le_bytes();
    let b0_ix = word([[0; 4], [1; 4], [2; 4], [3; 4]]);
    let b1_ix = word([[1; 4], [1; 4], [2; 4], [3; 4]]);
    let (pa, pc, pix) = super::bc2_tables::PRESET_BLOCKS[0];
    let mut pa_word = 0u64;
    for (p, &v) in pa.iter().enumerate() {
        pa_word |= u64::from(v ^ 8) << (4 * p);
    }
    let pc0 = ((u16::from(pc[0]) << 11) | (u16::from(pc[1]) << 5) | u16::from(pc[2])).to_le_bytes();
    let pc1 = ((u16::from(pc[3]) << 11) | (u16::from(pc[4]) << 5) | u16::from(pc[5])).to_le_bytes();
    let mut b2_ix = 0u32;
    for (p, &pl) in pix.iter().enumerate() {
        b2_ix |= place_to_code[usize::from(pl & 3)] << (2 * p);
    }
    let mut expected = Vec::with_capacity(48);
    expected.extend(alpha0);
    expected.extend(c0);
    expected.extend(c1);
    expected.extend(b0_ix);
    expected.extend(alpha0);
    expected.extend(c0);
    expected.extend(c1);
    expected.extend(b1_ix);
    expected.extend(pa_word.to_le_bytes());
    expected.extend(pc0);
    expected.extend(pc1);
    expected.extend(b2_ix.to_le_bytes());
    assert_eq!(checked, expected);
}

#[test]
fn rans_restores_flushed_trailing_zeros_resets_state_and_rejects_errors() {
    // Flushed fragment whose encoded stream naturally ends in at least two 0x00 bytes:
    // header declares the trimmed byte count (`bytes_left` drops by 1 or 2) so rANS restores
    // up to 2 omitted zeros both at EOF and mid-stream before a second flushed fragment.
    let frag = (0u8..16)
        .find_map(|q| {
            let model = Model::of(8, q.into());
            // Keep `s0`'s frequency above L >> 16 (256) so `fragment_bytes` pushes nothing before
            // it (`before_last == 0`, trimming 0 zeros itself) and ends cleanly at `x == L`.
            (0u16..256)
                .filter(|&s0| model.forward(s0).0 > (L >> 16))
                .find_map(|s0| {
                    let b1 = fragment_bytes(
                        8,
                        &Fragment {
                            symbols: vec![255, s0],
                            q,
                            z: 0,
                        },
                    );
                    if !b1.ends_with(&[0]) {
                        return None;
                    }
                    (0u16..256)
                        .map(|s1| Fragment {
                            symbols: vec![255, s1, s0],
                            q,
                            z: 0,
                        })
                        .find(|f| {
                            let b = fragment_bytes(8, f);
                            b.len() >= 8 && b.ends_with(&[0, 0])
                        })
                })
        })
        .expect("a flushed fragment ending in [0, 0] with before_last == 0 exists");
    let full = fragment_bytes(8, &frag);
    let n = frag.symbols.len();
    let second = fragment_bytes(
        8,
        &Fragment {
            symbols: vec![1, 2, 3, 4],
            q: 0,
            z: 0,
        },
    );

    for omit in [1usize, 2] {
        let mut trimmed = full[..full.len() - omit].to_vec();
        trimmed[1] -= omit as u8;
        let mut iter = trimmed.iter().copied();
        let (out, consumed) =
            decode_lanes(|_| iter.next(), &[8], n, trimmed.len()).expect("restores omitted zeros");
        assert_eq!(consumed, trimmed.len());
        assert_eq!(out, vec![frag.symbols.clone()]);

        // Mid-stream before a second flushed fragment (tests phase0/phase1 reset & x == L check).
        let mut two = trimmed.clone();
        two.extend(&second);
        let mut iter2 = two.iter().copied();
        let (out2, consumed2) = decode_lanes(|_| iter2.next(), &[8], n + 4, two.len())
            .expect("mid-stream flushed fragment decodes");
        assert_eq!(consumed2, two.len());
        assert_eq!(
            out2,
            vec![[frag.symbols.clone(), vec![1, 2, 3, 4]].concat()]
        );
    }

    // Omitting 3 trailing bytes exceeds the 2-zero limit and must fail.
    let mut too_short = full[..full.len() - 3].to_vec();
    too_short[1] -= 3;
    too_short.extend(&second);
    let mut iter3 = too_short.iter().copied();
    let res3 = decode_lanes(|_| iter3.next(), &[8], n + 4, too_short.len());
    assert!(
        matches!(
            res3,
            Err(BcPackError::Truncated { .. }
                | BcPackError::EndState { .. }
                | BcPackError::ReservedSlot { .. })
        ),
        "unexpected result for full={full:02x?}: {res3:?}"
    );

    // Reserved slot 0: flushed 1-lane fragment whose state > L has low 16 bits zero (x == 0x0101_0000).
    let zero_slot = [0x10u8, 3, 0x01, 0x01, 0x00, 0x00];
    let mut z_iter = zero_slot.iter().copied();
    assert_eq!(
        decode_lanes(|_| z_iter.next(), &[8], 1, zero_slot.len()),
        Err(BcPackError::ReservedSlot { lane: 0 })
    );

    // Corrupt final state (x != L) in a single-symbol flushed fragment.
    let mut bad_end = fragment_bytes(
        8,
        &Fragment {
            symbols: vec![0],
            q: 0,
            z: 0,
        },
    );
    *bad_end.last_mut().expect("payload byte") ^= 1;
    let mut b_iter = bad_end.iter().copied();
    assert_eq!(
        decode_lanes(|_| b_iter.next(), &[8], 1, bad_end.len()),
        Err(BcPackError::EndState { lanes: vec![0] })
    );
}

#[test]
fn bc6h_and_bc7_nibble_zigzag_keeps_all_four_bits() {
    let tables = bundled_tables();

    // BC6H mode 0 has index_depth = 3. Block 1 predicts from block 0 (ix_back = 1) with
    // pixel 1 carrying 4-bit nibble 9 (even bits of lane 11 symbol 2 -> 0x41).
    // With full 4-bit zigzag: difference(9) = -5, ((-5) << 1) & 0xF = 6, (8 + 6) >> 1 = 7.
    let mut lanes6 = vec![vec![0u16; 4]; 16];
    lanes6[1][2] = 1; // index_back = 1 on block 1
    lanes6[11][2] = 0x41; // pixel 1 (odd=0): nibble 9 (bits 0 and 3 set)
    let stream6 = encode(6, &lanes6);
    let (decoded6, _) = decode_checked(6, &stream6, 32, Some(tables), false).expect("BC6H decodes");
    let word6 = u128::from_le_bytes(decoded6[16..32].try_into().expect("16 bytes"));
    // Mode 0 payload is 82 bits before pixel 0 (2-bit anchor), so pixel 1 starts at bit 84 (3 bits).
    assert_eq!((word6 >> 84) & 7, 7);

    // BC7 mode 4 emits the 2-bit set (SECOND_LANES, lane 6) first at bits 50..81 and the
    // 3-bit set (FIRST_LANES, lane 11) second at bits 81..128.
    // Find a lane 15 symbol pair that selects mode 4.
    let mut rank_of = [0usize; 512];
    let mut pairs: Vec<(u16, u16)> = (0..32).flat_map(|a| (0..16).map(move |b| (a, b))).collect();
    pairs.sort_by_key(|&(a, b)| ((a + 1) * (b + 1), a));
    for (rank, &(a, b)) in pairs.iter().enumerate() {
        rank_of[usize::from(16 * a + b)] = rank;
    }
    let (s15_a, s15_b) = (0..32u16)
        .flat_map(|a| (0..16u16).map(move |b| (a, b)))
        .find(|&(a, b)| {
            let r = rank_of[usize::from(16 * a + b)];
            let m = tables.bptc().modes[r];
            let pos = tables.bptc().modes[..r].iter().filter(|&&x| x == m).count();
            m == 4 && pos.is_multiple_of(2)
        })
        .expect("mode 4 symbol pair exists");

    let mut lanes7 = vec![vec![0u16; 4]; 16];
    for at in [0, 2] {
        lanes7[15][at] = s15_a;
        lanes7[15][at + 1] = s15_b;
    }
    lanes7[1][2] = 1; // index_back = 1 on block 1
                      // 2-bit set (SECOND_LANES, lane 6): nibble 5 (even bits 0x11) gives difference(5) = -3 (-3 & 3 == 1),
                      // whereas truncating to 2 bits gives difference(1) = -1 (-1 & 3 == 3).
                      // 3-bit set (FIRST_LANES, lane 11): nibble 9 (even bits 0x41) gives difference(9) = -5 (-5 & 7 == 3),
                      // whereas truncating to 3 bits gives difference(1) = -1 (-1 & 7 == 7).
    lanes7[6][2] = 0x11; // 2-bit set pixel 1 (bits 50..81)
    lanes7[11][2] = 0x41; // 3-bit set pixel 1 (bits 81..128)
    let stream7 = encode(7, &lanes7);
    let (decoded7, _) = decode_checked(7, &stream7, 32, Some(tables), false).expect("BC7 decodes");
    let word7 = u128::from_le_bytes(decoded7[16..32].try_into().expect("16 bytes"));
    // Mode 4 layout: 5 mode + 2 rotation + 1 selection + 6*5 colour + 2*6 alpha = 50 bits before
    // 2-bit indices (1 + 15*2 = 31 bits) then 3-bit indices (2 + 15*3 = 47 bits).
    // 2-bit pixel 1 starts at bit 50 + 1 = 51 (2 bits). 3-bit pixel 1 starts at bit 81 + 2 = 83 (3 bits).
    assert_eq!((word7 >> 51) & 3, 1);
    assert_eq!((word7 >> 83) & 7, 3);
}
