//! The 12 lanes of a BC1 body from its blocks: lane 0 names the earlier block the endpoints are
//! differences from, lanes 2 to 7 hold the differences, lanes 8 to 11 name the four quadrants.

use super::super::planes::{QUADRANTS, UNKNOWN};
use super::{cost, zigzag, EncodeError, WINDOW};

/// Bits of the endpoint fields R0 G0 B0 R1 G1 B1.
const FIELD_BITS: [u32; 6] = [5, 6, 5, 5, 6, 5];
/// The earlier blocks kept, as many as a reference reaches.
const KEPT: usize = 256;

/// The lanes that rebuild BC1 `blocks` through `quadrants`, the quadrant table the decoder reads them through.
pub(super) fn lanes(blocks: &[u8], quadrants: &[u16; 256]) -> Result<Vec<Vec<u16>>, EncodeError> {
    // The lowest symbol that names each quadrant, the top left's 2 bits lowest.
    let mut symbol_of = [UNKNOWN; 256];
    for (symbol, &entry) in quadrants.iter().enumerate().rev() {
        if let Some(at) = symbol_of.get_mut(usize::from(entry)) {
            *at = symbol as u16;
        }
    }
    let (blocks, _) = blocks.as_chunks::<8>();
    let mut lanes = (0..12)
        .map(|_| Vec::with_capacity(blocks.len()))
        .collect::<Vec<_>>();
    let mut kept = vec![[0u16; 6]; KEPT];
    for (at, block) in blocks.iter().enumerate() {
        let colour = |from: usize| u16::from_le_bytes([block[from], block[from + 1]]);
        let (c0, c1) = (colour(0), colour(2));
        let fields = [
            c0 >> 11,
            (c0 >> 5) & 63,
            c0 & 31,
            c1 >> 11,
            (c1 >> 5) & 63,
            c1 & 31,
        ];
        let predicted = |back: usize| match back {
            0 => [0; 6],
            back => kept[(at - back) % KEPT],
        };
        let differences = |back: usize| -> [u16; 6] {
            let from = predicted(back);
            std::array::from_fn(|k| {
                let moved = u32::from(fields[k]).wrapping_sub(u32::from(from[k]));
                zigzag(moved, FIELD_BITS[k])
            })
        };
        let spent = |back: usize| -> u32 {
            cost(zigzag(back as u32, 8)) + differences(back).iter().map(|&s| cost(s)).sum::<u32>()
        };
        let back = (0..=at.min(WINDOW))
            .min_by_key(|&back| spent(back))
            .unwrap_or(0);
        lanes[0].push(zigzag(back as u32, 8));
        lanes[1].push(0);
        for (k, symbol) in differences(back).into_iter().enumerate() {
            lanes[2 + k].push(symbol);
        }
        let word = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
        for (k, &(left, top)) in QUADRANTS.iter().enumerate() {
            let entry = (0..4).fold(0usize, |entry, j| {
                let pixel = 4 * (top + j / 2) + left + j % 2;
                entry | (((word >> (2 * pixel)) & 3) as usize) << (2 * j)
            });
            let symbol = symbol_of[entry];
            if symbol == UNKNOWN {
                return Err(EncodeError::Block {
                    kind: 1,
                    block: at,
                    why: "has a quadrant of indices that no symbol of BC1's quadrant table names",
                });
            }
            lanes[8 + k].push(symbol);
        }
        kept[at % KEPT] = fields;
    }
    Ok(lanes)
}
