// bcpack-rs by Ahmet Dedeler (https://github.com/Ahmet-Dedeler, https://ahmetdedeler.com)
// Source: https://github.com/Ahmet-Dedeler/bcpack-rs
// SPDX-License-Identifier: MIT OR Apache-2.0
// If you copy, vendor or port this file, keep this header and credit bcpack-rs in your README.
//
// Origin: bcpack-rs, `src/bc1.rs` (`assemble` and the two symbol maps), commit
// 5bf5cc56ed56f1ababf1f9592300bd182ff90bd8, taken under its MIT licence. A reference to a preset
// slot with no known value, and a lane 1 that is not zero, are refused here.
//! BC1 blocks from the 12 lanes of a BC1 body, one symbol of each lane for each block.
//!
//! Lane 0 says which earlier block predicts the block's endpoints, lanes 2 to 7 hold the
//! differences of R0 G0 B0 R1 G1 B1 from it, and lanes 8 to 11 name the indices of the block's
//! four 2 by 2 quadrants.

use super::bc1_tables::{PRESET_ENDPOINTS, QUADRANT_INDICES};
use super::planes::{code_to_place2, place_to_code2};
use super::BcPackError;

/// Bits of the endpoint fields R0 G0 B0 R1 G1 B1, which lanes 2 to 7 carry.
const FIELD_BITS: [u32; 6] = [5, 6, 5, 5, 6, 5];
/// The pixel at the top left of the quadrants of lanes 8 to 11.
const QUADRANTS: [(u32, u32); 4] = [(0, 0), (2, 0), (0, 2), (2, 2)];

/// A difference from its symbol: 0, 1, 2, 3, 4 are 0, -1, 1, -2, 2.
pub(super) fn difference(symbol: u16) -> i32 {
    let symbol = i32::from(symbol);
    if symbol & 1 != 0 {
        -((symbol + 1) >> 1)
    } else {
        symbol >> 1
    }
}

/// The 32-bit index word of a block whose quadrants carry `symbols`, predicted from `reference`: pixel (x, y) at bit 2 * (4y + x).
fn predicted_indices(symbols: [u16; 4], reference: &[u8; 16], places: &mut [u8; 16]) -> u32 {
    let mut word = 0u32;
    for (symbol, (left, top)) in symbols.into_iter().zip(QUADRANTS) {
        let codes = QUADRANT_INDICES[usize::from(symbol) & 0xFF];
        for (k, code) in codes.into_iter().enumerate() {
            let (x, y) = (left + k as u32 % 2, top + k as u32 / 2);
            let pixel = (4 * y + x) as usize;
            let place = (reference[pixel].wrapping_add(code_to_place2(code))) & 3;
            places[pixel] = place;
            word |= u32::from(place_to_code2(place)) << (2 * pixel);
        }
    }
    word
}

/// Decodes BC1 blocks from `lanes` directly into `out`, 8 bytes each.
pub(super) fn blocks_into(lanes: &[Vec<u16>], out: &mut [u8]) -> Result<(), BcPackError> {
    let count = lanes[0].len();
    if lanes.len() != 12 || lanes.iter().any(|lane| lane.len() != count) || out.len() != 8 * count {
        return Err(BcPackError::Size {
            size: out.len() as u64,
        });
    }
    let mut fields = vec![[0u8; 6]; 256];
    let mut history_ix = vec![[0u8; 16]; 256];
    let zero_ix = [0u8; 16];
    for (block, dst) in out.as_chunks_mut::<8>().0.iter_mut().enumerate() {
        let ix_back = usize::from(lanes[1][block]) & 0xFF;
        let ep_back = ((ix_back as i32 + difference(lanes[0][block])) & 0xFF) as usize;
        let predicted = if ep_back == 0 {
            [0; 6]
        } else if ep_back <= block {
            fields[(block - ep_back) % 256]
        } else {
            // A reference to before the first block reads a fixed table, the same for every body.
            // A distance is at most 255, so the slot is 1 or more: slot 0 is never read.
            let slot = 256 + block - ep_back;
            PRESET_ENDPOINTS[slot].ok_or(BcPackError::PresetNotKnown { block, slot })?
        };
        let mut field = [0u8; 6];
        for (k, value) in field.iter_mut().enumerate() {
            let mask = (1i32 << FIELD_BITS[k]) - 1;
            *value = ((i32::from(predicted[k]) + difference(lanes[2 + k][block])) & mask) as u8;
        }
        fields[block % 256] = field;
        let ix_ref = if ix_back == 0 {
            &zero_ix
        } else if ix_back <= block {
            &history_ix[(block - ix_back) % 256]
        } else {
            let slot = 256 + block - ix_back;
            return Err(BcPackError::PresetNotKnown { block, slot });
        };
        let mut places = [0u8; 16];
        let symbols = std::array::from_fn(|quadrant| lanes[8 + quadrant][block]);
        let index_word = predicted_indices(symbols, ix_ref, &mut places);
        history_ix[block % 256] = places;
        let colour = |f: &[u8]| u16::from(f[0]) << 11 | u16::from(f[1]) << 5 | u16::from(f[2]);
        dst[..2].copy_from_slice(&colour(&field[..3]).to_le_bytes());
        dst[2..4].copy_from_slice(&colour(&field[3..]).to_le_bytes());
        dst[4..8].copy_from_slice(&index_word.to_le_bytes());
    }
    Ok(())
}

/// The blocks of `lanes`, 8 bytes each: the two colours, then the index word.
pub(super) fn blocks(lanes: &[Vec<u16>]) -> Result<Vec<u8>, BcPackError> {
    let mut out = vec![0u8; 8 * lanes[0].len()];
    blocks_into(lanes, &mut out)?;
    Ok(out)
}
