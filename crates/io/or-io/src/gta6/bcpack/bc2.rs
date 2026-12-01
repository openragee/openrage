//! BC2 blocks from the 15 lanes of a BCPack body, two symbols of each lane for each block.
//!
//! Lanes 0 and 1 give two distances back, to the block its colour indices and to the block its
//! explicit alpha values and colour endpoints are differences from; lanes 2 to 9 carry the 16
//! explicit 4-bit alpha values, lanes 10 to 12 the two 5:6:5 colours, and lanes 13 and 14 the
//! colour index quadrants.

use super::bc1::difference;
use super::bc2_tables::{PRESET_BLOCKS, QUADRANT_RANKS};
use super::planes::{interleave, QUADRANTS};
use super::BcPackError;

/// One block's state kept for later references: biased 4-bit alpha, 5:6:5 endpoints, and linear colour-index places.
type BlockState = ([u8; 16], [u8; 6], [u8; 16]);

/// Maps linear place `place` (`0..=3`) to BC1 index code (`[0, 2, 3, 1]`).
#[inline(always)]
fn place_to_code(place: u8) -> u32 {
    const CODES: [u32; 4] = [0, 2, 3, 1];
    CODES[usize::from(place & 3)]
}

/// The state reference `back` blocks before `block` points to: zero for none, ring history for `1..=block`, else preset.
#[inline(always)]
fn pick<'a>(
    block: usize,
    back: usize,
    history: &'a [BlockState],
    zero: &'a BlockState,
) -> &'a BlockState {
    if back == 0 {
        zero
    } else if back <= block {
        &history[(block - back) % 256]
    } else {
        &PRESET_BLOCKS[back - block - 1]
    }
}

/// Reconstructs BC2 blocks from `lanes` directly into `out`, 16 bytes a block.
pub(super) fn blocks_into(lanes: &[Vec<u16>], out: &mut [u8]) -> Result<(), BcPackError> {
    let symbols = lanes.first().map_or(0, Vec::len);
    let whole = lanes.len() == 15
        && symbols.is_multiple_of(2)
        && lanes.iter().all(|lane| lane.len() == symbols);
    if !whole {
        return Err(BcPackError::Size {
            size: 8 * symbols as u64,
        });
    }
    let blocks = symbols / 2;
    if out.len() != 16 * blocks {
        return Err(BcPackError::Size {
            size: out.len() as u64,
        });
    }
    let zero: BlockState = ([0; 16], [0; 6], [0; 16]);
    let mut history = vec![zero; 256];
    for (block, dst) in out.as_chunks_mut::<16>().0.iter_mut().enumerate() {
        let at = 2 * block;
        let index_back = usize::from(interleave(lanes[1][at], lanes[1][at + 1]) & 0xFF);
        let moved = difference(interleave(lanes[0][at], lanes[0][at + 1]));
        let end_back = ((index_back as i32 + moved) & 0xFF) as usize;

        let ep_ref = *pick(block, end_back, &history, &zero);
        let ix_ref = *pick(block, index_back, &history, &zero);

        let mut next = zero;
        let mut alpha_word = 0u64;
        for pixel in 0..16 {
            let val = ((i32::from(ep_ref.0[pixel])
                + difference(lanes[2 + pixel / 2][at + pixel % 2]))
                & 0xF) as u8;
            next.0[pixel] = val;
            alpha_word |= u64::from(val ^ 8) << (4 * pixel);
        }
        for ch in 0..3 {
            let mask = if ch == 1 { 0x3F } else { 0x1F };
            for end in 0..2 {
                let idx = 3 * end + ch;
                next.1[idx] = ((i32::from(ep_ref.1[idx]) + difference(lanes[10 + ch][at + end]))
                    & mask) as u8;
            }
        }
        let mut index_word = 0u32;
        for (q, (left, top)) in QUADRANTS.into_iter().enumerate() {
            let ranks = QUADRANT_RANKS[usize::from(lanes[13 + q / 2][at + q % 2]) & 0xFF];
            for (j, rank) in ranks.into_iter().enumerate() {
                let pixel = 4 * (top + j / 2) + left + j % 2;
                let place = (ix_ref.2[pixel].wrapping_add(rank)) & 3;
                next.2[pixel] = place;
                index_word |= place_to_code(place) << (2 * pixel);
            }
        }
        history[block % 256] = next;

        let c0 = u16::from(next.1[0]) << 11 | u16::from(next.1[1]) << 5 | u16::from(next.1[2]);
        let c1 = u16::from(next.1[3]) << 11 | u16::from(next.1[4]) << 5 | u16::from(next.1[5]);
        dst[..8].copy_from_slice(&alpha_word.to_le_bytes());
        dst[8..10].copy_from_slice(&c0.to_le_bytes());
        dst[10..12].copy_from_slice(&c1.to_le_bytes());
        dst[12..16].copy_from_slice(&index_word.to_le_bytes());
    }
    Ok(())
}

/// The BC2 blocks of `lanes`, 16 bytes each.
pub(super) fn blocks(lanes: &[Vec<u16>]) -> Result<Vec<u8>, BcPackError> {
    let symbols = lanes.first().map_or(0, Vec::len);
    let mut out = vec![0u8; 8 * symbols];
    blocks_into(lanes, &mut out)?;
    Ok(out)
}
