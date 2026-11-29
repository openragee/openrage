//! A replaced texture's rows written through the BCPack coder again where the file stores them
//! through it, so each keeps its codec and a size near the one the file gives it; where the
//! encoder does not code one row, every row of the texture is a zlib stream, and the save says why.

use std::fs::File;
use std::ops::Range;

use super::super::TexturePack;
use crate::gta6::bcpack::{self, encode};

/// Why a pack whose rows moved writes a replaced row as a zlib stream.
pub(super) const MOVED: &str = "a texture of the pack changed its size, format or mips, so the \
                                rows are laid out anew and a replaced row is a zlib stream";

/// Why a signed BC6H texture's rows are zlib streams.
const SIGNED: &str = "the BCPack encoder codes unsigned BC6H blocks, and this texture's are signed";

/// A replaced texture's rows through the coder, where the file stores them through it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Coded {
    /// The coder's mode of the texture's first coded row.
    pub(super) kind: u8,
    /// For each row of the texture, its body through the coder; `None` for a row written as a zlib stream.
    pub(super) bodies: Vec<Option<Vec<u8>>>,
    /// Why a row the file stores through the coder is a zlib stream, the first such.
    pub(super) why: Option<String>,
}

impl TexturePack {
    /// The coder's mode of the first of `rows` the file stores through it.
    pub(super) fn coded_kind(&self, rows: &Range<usize>) -> Option<u8> {
        (self.rows[rows.clone()].iter())
            .map(|row| row.kind)
            .find(|&kind| bcpack::lane_widths(kind).is_some())
    }

    /// Whether a texture whose first coded row is of mode `kind` is coded again, and if not why.
    pub(super) fn recodes(&self, kind: u8, signed: bool) -> Result<(), String> {
        if self.moved.is_some() {
            return Err(MOVED.into());
        }
        if signed {
            return Err(SIGNED.into());
        }
        encode::encodable(kind, self.calibration.as_deref()).map_err(|e| e.to_string())
    }

    /// Each of `rows` the file stores through the coder decoded into `memory`, the texture's range from `start`, so a byte no level covers stays as the file has it; a row that does not decode, or only through tables fitted on this machine, stays zero.
    pub(super) fn read_coded(&self, rows: &Range<usize>, start: u64, memory: &mut [u8]) {
        let Ok(mut file) = File::open(&self.path) else {
            return;
        };
        for row in rows.clone() {
            let kind = self.rows[row].kind;
            if bcpack::lane_widths(kind).is_none() {
                continue;
            }
            // ⚠ An estimate is never written back as if the file stored it.
            let tables = (self.calibration.as_deref()).filter(|tables| tables.supplied(kind));
            let Ok(stored) = self.stored(&mut file, row) else {
                continue;
            };
            let decoded = bcpack::decode_checked(kind, &stored, self.size(row), tables, false);
            let Ok((blocks, _)) = decoded else {
                continue;
            };
            let at = (self.rows[row].virtual_address - start) as usize;
            if let Some(slot) = memory.get_mut(at..at + blocks.len()) {
                slot.copy_from_slice(&blocks);
            }
        }
    }

    /// Each of `rows` the file stores through the coder coded again from `memory`, the texture's range from `start`, unless `why` says it is not.
    pub(super) fn recode(
        &self,
        kind: u8,
        rows: &Range<usize>,
        start: u64,
        memory: &[u8],
        why: Option<String>,
    ) -> Coded {
        let mut coded = Coded {
            kind,
            bodies: vec![None; rows.len()],
            why,
        };
        if coded.why.is_some() {
            return coded;
        }
        let tables = self.calibration.as_deref();
        for (body, row) in coded.bodies.iter_mut().zip(rows.clone()) {
            let mode = self.rows[row].kind;
            if bcpack::lane_widths(mode).is_none() {
                continue;
            }
            let at = (self.rows[row].virtual_address - start) as usize;
            let Some(blocks) = memory.get(at..at + self.size(row) as usize) else {
                coded
                    .why
                    .get_or_insert_with(|| "a row lies past the texture's range".into());
                continue;
            };
            match encode::encode(mode, blocks, tables) {
                Ok(written) => *body = Some(written),
                Err(e) => {
                    coded.why.get_or_insert_with(|| e.to_string());
                }
            }
        }
        // All or none: a texture whose rows a save writes half coded would be said wholly zlib.
        if coded.why.is_some() {
            coded.bodies.fill(None);
        }
        coded
    }
}
