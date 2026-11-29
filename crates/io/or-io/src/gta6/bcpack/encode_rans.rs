// bcpack-rs by Ahmet Dedeler (https://github.com/Ahmet-Dedeler, https://ahmetdedeler.com)
// Source: https://github.com/Ahmet-Dedeler/bcpack-rs
// SPDX-License-Identifier: MIT OR Apache-2.0
// If you copy, vendor or port this file, keep this header and credit bcpack-rs in your README.
//
// Origin: bcpack-rs, `src/encode.rs` (the fragment coder and the interleave), commit
// 5bf5cc56ed56f1ababf1f9592300bd182ff90bd8, taken under its MIT licence. The choice of a model
// for each fragment is OpenRage's.
//! The entropy layer coded: each lane as flushed fragments under the model that spends the fewest
//! bits on them, and the lanes' bytes interleaved in the order the decoder takes them.

use std::sync::OnceLock;

use super::super::lane_widths;
use super::super::rans::{decode_lanes, Model, L};
use super::EncodeError;

/// The symbols of a lane one fragment holds at most: its bytes stay far under the 65,792 a fragment's length can state.
const FRAGMENT: usize = 4096;
/// The most bits a fragment's header narrows its lane's symbols by.
const NARROWEST: u8 = 3;
/// The alphabet indices and the models of each.
const ALPHABETS: usize = 9;
const MODELS: usize = 16;

/// The model a fragment is coded under: its alphabet index, its number and how many bits it narrows the lane's symbols by.
#[derive(Debug, Clone, Copy)]
struct Choice {
    eab: u8,
    q: u8,
    z: u8,
}

/// What each symbol costs under each model, in bits, by alphabet index times 16 plus model; infinite for a symbol the model does not code.
fn costs() -> &'static [Vec<f64>] {
    static KEPT: OnceLock<Vec<Vec<f64>>> = OnceLock::new();
    KEPT.get_or_init(|| {
        (0..ALPHABETS * MODELS)
            .map(|at| {
                let (eab, q) = (at / MODELS, at % MODELS);
                let model = Model::of(eab, q);
                (0..1u32 << (eab + 1))
                    .map(|symbol| {
                        let (frequency, start) = model.forward(symbol as u16);
                        // The state's low 16 bits must hold the symbol's whole interval.
                        if frequency == 0 || start + frequency > 1 << 16 {
                            f64::INFINITY
                        } else {
                            16.0 - f64::from(frequency).log2()
                        }
                    })
                    .collect()
            })
            .collect()
    })
}

/// The model that codes `symbols`, of a lane of `alphabet_bits + 1` bits, in the fewest bits.
fn choose(alphabet_bits: u8, symbols: &[u16]) -> Option<Choice> {
    let mut counts = vec![0u32; 1 << (alphabet_bits + 1)];
    for &symbol in symbols {
        counts[usize::from(symbol)] += 1;
    }
    let widest = symbols.iter().copied().max().unwrap_or(0);
    let mut best: Option<(f64, Choice)> = None;
    for z in 0..=NARROWEST.min(alphabet_bits) {
        let eab = alphabet_bits - z;
        if u32::from(widest) >> (eab + 1) != 0 {
            break;
        }
        for q in 0..MODELS as u8 {
            let cost = &costs()[usize::from(eab) * MODELS + usize::from(q)];
            let bits: f64 = (counts.iter().zip(cost))
                .filter(|&(&count, _)| count > 0)
                .map(|(&count, &each)| f64::from(count) * each)
                .sum();
            if bits.is_finite() && best.is_none_or(|(least, _)| bits < least) {
                best = Some((bits, Choice { eab, q, z }));
            }
        }
    }
    best.map(|(_, choice)| choice)
}

/// One flushed fragment of `symbols`, at least one, under `choice`: its header, then its bytes.
///
/// A fragment is a rANS stream coded backwards from the state it ends in.
fn fragment(choice: Choice, symbols: &[u16]) -> Vec<u8> {
    let model = Model::of(choice.eab.into(), choice.q.into());
    let last = symbols.len() - 1;
    let mut x = u64::from(L);
    let mut reversed = Vec::new();
    let mut before_last = 0;
    for (k, &symbol) in symbols.iter().enumerate().rev() {
        let (frequency, start) = model.forward(symbol);
        let frequency = u64::from(frequency);
        while x >= frequency << 16 {
            reversed.push(x as u8);
            x >>= 8;
        }
        if k == last {
            before_last = reversed.len();
        }
        x = ((x / frequency) << 16) + x % frequency + u64::from(start);
    }
    // The bytes pushed while coding the last symbol are zeros a decoder need not read: up to two go.
    let mut trimmed = 0;
    while trimmed < 2 && trimmed < before_last && reversed[trimmed] == 0 {
        trimmed += 1;
    }
    let mut payload = (x as u32).to_be_bytes().to_vec();
    payload.extend(reversed[trimmed..].iter().rev());

    let len = payload.len();
    let long = len > 256;
    let first = choice.z << 6 | u8::from(long) << 5 | 1 << 4 | choice.q;
    let mut out = if long {
        vec![first, (len - 257) as u8, ((len - 257) >> 8) as u8]
    } else {
        vec![first, (len - 1) as u8]
    };
    out.extend(payload);
    out
}

/// The body of codec kind `kind` whose lanes carry `lanes`, as many symbols in each.
pub(super) fn stream(kind: u8, lanes: &[Vec<u16>]) -> Result<Vec<u8>, EncodeError> {
    let widths = lane_widths(kind).ok_or(EncodeError::NotAMode { kind })?;
    let target = lanes.first().map_or(0, Vec::len);
    let mut coded = Vec::with_capacity(lanes.len());
    for (lane, (symbols, &width)) in lanes.iter().zip(widths).enumerate() {
        if let Some(&symbol) = symbols.iter().find(|&&s| u32::from(s) >> width != 0) {
            return Err(EncodeError::Wide { kind, lane, symbol });
        }
        let mut bytes = Vec::new();
        for chunk in symbols.chunks(FRAGMENT) {
            let choice = choose(width - 1, chunk).ok_or(EncodeError::Unmodelled { kind, lane })?;
            bytes.extend(fragment(choice, chunk));
        }
        coded.push(bytes);
    }
    let alphabet_bits: Vec<u8> = widths.iter().map(|width| width - 1).collect();
    interleave(kind, &alphabet_bits, target, &coded)
}

/// The one stream a decoder of `target` symbols a lane reads `lanes`' bytes from: the decoder is
/// run over a queue for each lane, and each byte goes where it takes it.
fn interleave(
    kind: u8,
    alphabet_bits: &[u8],
    target: usize,
    lanes: &[Vec<u8>],
) -> Result<Vec<u8>, EncodeError> {
    let total: usize = lanes.iter().map(Vec::len).sum();
    let mut cursors = vec![0usize; lanes.len()];
    let mut stream = Vec::with_capacity(total);
    let next = |lane: usize| {
        let byte = lanes.get(lane)?.get(cursors[lane]).copied();
        if let Some(byte) = byte {
            cursors[lane] += 1;
            stream.push(byte);
        }
        byte
    };
    decode_lanes(next, alphabet_bits, target, total)
        .map_err(|source| EncodeError::Stream { kind, source })?;
    match total - stream.len() {
        0 => Ok(stream),
        left => Err(EncodeError::Unread { kind, left }),
    }
}
