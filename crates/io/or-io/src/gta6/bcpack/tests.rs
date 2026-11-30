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

use super::bc1_tables::QUADRANT_INDICES;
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
            let at = |x: u32, y: u32| ((indices >> (2 * (4 * (top + y) + left + x))) & 3) as u8;
            let wanted = [at(0, 0), at(1, 0), at(0, 1), at(1, 1)];
            let symbol = QUADRANT_INDICES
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
