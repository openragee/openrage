//! A batch's instances as the game binds them where it draws a batch's programs with no batch of
//! its own: one instance, in place.

use super::shading::Feed;

/// The list of the instances a draw takes, a dword each: the low sixteen bits are the instance's
/// record, the next eight a byte the mesh program takes as well.
pub const LIST: u32 = 0x1AB3_F264;
/// The instances' records, 64 bytes each, and the same records as the frame before placed them.
pub const RECORDS: u32 = 0x9707_1119;
pub const RECORDS_BEFORE: u32 = 0xC978_0FFF;
/// Dwords the pass that culls a batch's instances writes, nought at rest.
pub const CULLED: u32 = 0xF0B6_7341;

/// The bytes of one record.
pub const BYTES: u32 = 64;
/// The entries of the list the game binds at rest.
pub const LIST_ENTRIES: u32 = 0x2000;
/// What the game puts above the instance's number in each entry of the list it binds at rest.
pub const LIST_HIGH: u32 = 0xFFFF_0000;
/// The dwords of the culling pass's buffer the game binds at rest.
pub const CULLED_WORDS: usize = 256;

/// One instance's record.
// ⚠ The words past the rows hold what the game's own record for a draw with no batch holds;
// what they state is not read, but for the top byte of `word13`: a flag in its bit 7 and a
// number in its low seven bits, which the mesh program takes.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BatchRecord {
    /// Three rows of four floats that place the instance.
    pub rows: [[f32; 4]; 3],
    /// One at rest.
    pub word12: f32,
    /// All ones at rest.
    pub word13: u32,
    /// One at rest.
    pub word14: f32,
    /// Nought at rest.
    pub word15: u32,
}

impl BatchRecord {
    /// The record the game binds for a draw with no batch: the instance where it is placed.
    pub const AT_REST: Self = Self {
        rows: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ],
        word12: 1.0,
        word13: u32::MAX,
        word14: 1.0,
        word15: 0,
    };

    /// The record's bytes, as a buffer of records holds them.
    pub fn bytes(&self) -> Vec<u8> {
        let mut words: Vec<u32> = self.rows.iter().flatten().map(|f| f.to_bits()).collect();
        words.extend([
            self.word12.to_bits(),
            self.word13,
            self.word14.to_bits(),
            self.word15,
        ]);
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }
}

/// The list the game binds at rest: entry `i` names instance `i`.
// A mesh program takes the entry of its group over the geometry's meshlets, so every group of a
// draw of one geometry takes entry nought.
pub fn list_at_rest() -> Vec<u32> {
    (0..LIST_ENTRIES).map(|i| LIST_HIGH | i).collect()
}

/// What the game binds at `hash` for a draw with no batch, where it is one of a batch's buffers.
pub(super) fn stated(hash: u32) -> Option<Feed> {
    let words =
        |words: Vec<u32>| -> Vec<u8> { words.iter().flat_map(|w| w.to_le_bytes()).collect() };
    match hash {
        LIST => Some(Feed::Stated(words(list_at_rest()))),
        RECORDS | RECORDS_BEFORE => Some(Feed::Stated(BatchRecord::AT_REST.bytes())),
        CULLED => Some(Feed::Stated(vec![0; 4 * CULLED_WORDS])),
        _ => None,
    }
}
