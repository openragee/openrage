//! A mip of BC blocks coded through BCPack, the inverse of [`super::decode_checked`] for BC1, BC6H
//! and BC7, the modes it reads exactly; every body is read back through it before it is given out.
//!
//! ⚠ A block refers only to earlier blocks of its body and never to a preset, so a body reads
//! BC1's quadrant table or BC7's table of lane 15's pairs and nothing else. BC3, BC4 and BC5 have
//! no encoder: no read of them is called exact ([`super::Reading::Unruled`]).

use super::calibrate::Tables;
use super::planes::{ModeTables, UNKNOWN};
use super::{block_bytes, decode_checked, BcPackError};

#[path = "encode_rans.rs"]
mod entropy;
#[path = "encode_bc1.rs"]
mod of_bc1;
#[path = "encode_bc6h.rs"]
mod of_bc6h;
#[path = "encode_bc7.rs"]
mod of_bc7;

/// The blocks back a block looks for the one its endpoints, or its indices, are differences from.
const WINDOW: usize = 16;

/// Why a mip of blocks is not coded through BCPack.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EncodeError {
    #[error("codec kind {kind} is not a BCPack mode: the modes are 1 and 3 to 7")]
    NotAMode { kind: u8 },
    #[error(
        "{} has no encoder: no rule of its format holds its tables, so no read of it is called \
         exact",
        name(*kind)
    )]
    NotExact { kind: u8 },
    #[error(
        "{} is coded only through the coder's tables as a file gives them, and these are fitted \
         on this machine or absent",
        name(*kind)
    )]
    NoTables { kind: u8 },
    #[error(
        "a {} block is {block} bytes, and {len} bytes are not a whole, non-zero number of them",
        name(*kind)
    )]
    Size { kind: u8, block: usize, len: usize },
    #[error("block {block} of the {} mip {why}", name(*kind))]
    Block {
        kind: u8,
        block: usize,
        why: &'static str,
    },
    #[error("symbol {symbol} is too wide for lane {lane} of {}", name(*kind))]
    Wide { kind: u8, lane: usize, symbol: u16 },
    #[error("no entropy model codes the symbols of lane {lane} of {}", name(*kind))]
    Unmodelled { kind: u8, lane: usize },
    #[error("the decoder leaves {left} bytes of the lanes coded for {} unread", name(*kind))]
    Unread { kind: u8, left: usize },
    #[error("the decoder does not read back the {} body coded here: {source}", name(*kind))]
    Stream {
        kind: u8,
        #[source]
        source: BcPackError,
    },
    #[error(
        "the {} body coded here reads back otherwise from block {block}, so it is not given out",
        name(*kind)
    )]
    ReadBack { kind: u8, block: usize },
}

/// Codec kind `kind` as its blocks' format is named.
fn name(kind: u8) -> String {
    match kind {
        6 => "BC6H".to_string(),
        kind => format!("BC{kind}"),
    }
}

/// Whether [`encode`] codes a mip of codec kind `kind` through `tables`: BC1 always, BC6H and BC7 through tables the user supplied.
pub fn encodable(kind: u8, tables: Option<&Tables>) -> Result<(), EncodeError> {
    match kind {
        1 => Ok(()),
        3..=5 => Err(EncodeError::NotExact { kind }),
        6 | 7 if tables.is_some_and(|tables| tables.supplied(kind)) => Ok(()),
        6 | 7 => Err(EncodeError::NoTables { kind }),
        _ => Err(EncodeError::NotAMode { kind }),
    }
}

/// The BCPack body of codec kind `kind` that [`super::decode_checked`] reads back through `tables` as `blocks`, bit for bit.
pub fn encode(kind: u8, blocks: &[u8], tables: Option<&Tables>) -> Result<Vec<u8>, EncodeError> {
    encodable(kind, tables)?;
    let block = block_bytes(kind).ok_or(EncodeError::NotAMode { kind })?;
    if blocks.is_empty() || !blocks.len().is_multiple_of(block) {
        return Err(EncodeError::Size {
            kind,
            block,
            len: blocks.len(),
        });
    }
    let given = tables.filter(|tables| tables.supplied(kind));
    let lanes = match (kind, given) {
        (6, _) => of_bc6h::lanes(blocks)?,
        (7, Some(tables)) => of_bc7::lanes(blocks, tables.bptc())?,
        (7, None) => return Err(EncodeError::NoTables { kind }),
        _ => {
            // ⚠ Only symbols the supplied table and the built-in one read alike: a reader with
            // either table, the save's among them, then reads the body as the same blocks.
            let mut agreed = ModeTables::empty().with_built_in(1).quadrants;
            if let Some(table) = given.and_then(|tables| tables.resolved(1)) {
                for (mine, theirs) in agreed.iter_mut().zip(table.quadrants) {
                    if *mine != theirs {
                        *mine = UNKNOWN;
                    }
                }
            }
            of_bc1::lanes(blocks, &agreed)?
        }
    };
    let stream = entropy::stream(kind, &lanes)?;
    let (back, _) = decode_checked(kind, &stream, blocks.len() as u64, tables, false)
        .map_err(|source| EncodeError::Stream { kind, source })?;
    if back != blocks {
        let block = (back.chunks(block).zip(blocks.chunks(block)))
            .position(|(read, given)| read != given)
            .unwrap_or(back.len().min(blocks.len()) / block);
        return Err(EncodeError::ReadBack { kind, block });
    }
    Ok(stream)
}

/// The symbol of the difference that moves a field of `bits` bits by `moved`, modulo 2^`bits`: 0, -1, 1, -2, 2 are 0, 1, 2, 3, 4.
fn zigzag(moved: u32, bits: u32) -> u16 {
    if bits == 0 {
        return 0;
    }
    let moved = moved & ((1 << bits) - 1);
    if moved < 1 << (bits - 1) {
        (2 * moved) as u16
    } else {
        (2 * ((1 << bits) - moved) - 1) as u16
    }
}

/// The two symbols whose bits, the first's on the even bits, make `symbol` of `2 * bits` bits.
fn split(symbol: u16, bits: u32) -> (u16, u16) {
    let pick = |from: u32| {
        (0..bits).fold(0u16, |all, bit| {
            all | ((symbol >> (2 * bit + from)) & 1) << bit
        })
    };
    (pick(0), pick(1))
}

/// The bits a symbol takes, which stands for what the entropy layer spends on it.
fn cost(symbol: u16) -> u32 {
    u16::BITS - symbol.leading_zeros()
}

/// The two symbols of lanes 0 and 1 that name `index_back` for a block's indices and `end_back` for its endpoints, in BC6H and BC7.
///
/// Lane 1 states the indices' distance, and lane 0 what the endpoints' adds to it.
fn backs(end_back: usize, index_back: usize) -> [(u16, u16); 2] {
    let moved = end_back.wrapping_sub(index_back) as u32;
    [
        split(zigzag(moved, 8), 4),
        split((index_back & 0xFF) as u16, 4),
    ]
}

#[cfg(test)]
#[path = "encode_tests.rs"]
mod tests;
