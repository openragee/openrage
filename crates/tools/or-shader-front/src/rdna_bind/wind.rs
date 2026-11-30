//! What the game leaves, for a plant drawn alone in still air, in the bindings of the wind
//! effects' mesh stages that only the game fills.

use super::shading::Feed;

/// The plant's wind records, 80 bytes each ([`WindRecord`]): a geometry's vertex picks its
/// record, and a record lists the records of the branches it hangs from.
pub const RECORDS: u32 = 0x1948_E9AA;
/// How many records the buffer the game binds for a plant with no wind data of its own holds.
pub const RECORDS_AT_REST: usize = 256;

/// The one-dimensional falloff a render-graph callback binds by the plant's key, from the set
/// a data file of its own fills: 128 texels sampled from a curve, noughts for a curve with no
/// key.
pub const FALLOFF: u32 = 0x569D_8396;

/// One wind record as the game makes it for a plant that has none of its own.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindRecord {
    /// How many branch levels the record hangs from: a stage walks that many records of
    /// `ancestors` and bends the vertex by none where it is nought.
    // ⚠ A stage counts its walk up to this byte and leaves on an exact hit: it is entered only
    // where the byte is not nought.
    pub levels: u8,
    /// Written 2 by the game; what it states is not read.
    pub flags: u8,
    /// A half float, 1.0.
    pub scale: u16,
    /// The record of each level the record hangs from, a byte each, nearest first.
    pub ancestors: [u8; 8],
    /// Two half floats, 1.0 each.
    pub bend: [u16; 2],
    /// Noughts in the game's default record.
    pub rest: [u32; 16],
}

const _: () = assert!(std::mem::size_of::<WindRecord>() == 80);

/// The half float 1.0.
const HALF_ONE: u16 = 0x3C00;

impl WindRecord {
    /// The record the game fills its default buffer with.
    pub const AT_REST: Self = Self {
        levels: 0,
        flags: 2,
        scale: HALF_ONE,
        ancestors: [0; 8],
        bend: [HALF_ONE; 2],
        rest: [0; 16],
    };

    /// The record's bytes as the stage reads them.
    pub fn bytes(&self) -> Vec<u8> {
        let mut bytes = vec![self.levels, self.flags];
        bytes.extend(self.scale.to_le_bytes());
        bytes.extend(self.ancestors);
        bytes.extend(self.bend.iter().flat_map(|h| h.to_le_bytes()));
        bytes.extend(self.rest.iter().flat_map(|w| w.to_le_bytes()));
        bytes
    }
}

/// The buffer of records the game binds for a plant with no wind data of its own.
pub fn records_at_rest() -> Vec<u8> {
    WindRecord::AT_REST.bytes().repeat(RECORDS_AT_REST)
}

/// What the game leaves in the binding named `hash`, where it is the wind system's and its
/// noughts are not that.
pub(super) fn stated(hash: u32) -> Option<Feed> {
    (hash == RECORDS).then(|| Feed::Stated(records_at_rest()))
}
