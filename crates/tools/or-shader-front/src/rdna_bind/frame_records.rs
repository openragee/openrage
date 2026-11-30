//! What the game leaves, for a model drawn alone, in the frame's wind constants and its wind field
//! records: no field, since each lies over a region of the world a model drawn alone is in none of.

/// The frame's wind constants, 680 bytes: dword 0 is how many records of [`RECORDS`] the frame
/// holds, the fields a settings file lists that the world's fields hold.
pub const FRAME: u32 = 0x06AD_2A7A;
/// The frame's wind field records, 144 bytes each ([`WindField`]).
pub const RECORDS: u32 = 0xD108_AEFF;

/// The buffers only the game fills whose noughts are their state for a model drawn alone: no wind
/// field, and a stage skips its walk of the records on a count of nought.
// ponytail: stated per buffer, as `trees::AT_REST` is: only dword 0 of the constants is
// established at rest, so a loop counted to another dword of them would be let through as well.
// Split it by dword when such a loop is met.
pub const AT_REST: &[u32] = &[FRAME];

/// One wind field record as the game writes it each frame, a dword a field.
// A field adds to the wind only inside its box; outside every box the walk adds nothing, which is
// what a count of nought gives.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindField {
    /// The box's near corner in world metres; its height is the field's band's where it has one.
    pub min: [f32; 3],
    /// The box's far corner.
    pub max: [f32; 3],
    /// One over the box's size on each axis.
    pub inverse_size: [f32; 3],
    /// The band's scales of the horizontal wind near its floor and near its top, and of the
    /// vertical wind; ones where the field has no band.
    pub band_scales: [f32; 3],
    /// The height above the ground the band's top fade ends at.
    pub band_top: f32,
    /// One over the depth of the band's top fade; nought where it has none.
    pub band_top_fade: f32,
    /// The height above the ground the band's floor fade starts at.
    pub band_floor: f32,
    /// One over the depth of the band's floor fade; nought where it has none.
    pub band_floor_fade: f32,
    /// What is taken from each channel of the field's map before it is scaled.
    pub map_bias: [f32; 4],
    /// What each channel is scaled by before it is clamped to nought and one.
    pub map_scale: [f32; 4],
    /// The wind each channel gives at nought.
    pub low: [f32; 4],
    /// What the wind each channel gives rises by from nought to one.
    pub range: [f32; 4],
    /// The field's strength, which the weather scales.
    pub strength: f32,
    /// One over the time a slice of the field's map lasts; nought where it has one slice.
    pub inverse_slice_time: f32,
    /// 1 makes the horizontal wind a direction, 2 the whole wind; any other value leaves it.
    pub normalise: u32,
    /// The heap number of the field's map.
    pub map: u32,
}

const _: () = assert!(std::mem::size_of::<WindField>() == 144);
