//! The table of skin tone records a ped's pixel program takes its skin's colour from, and the
//! look-up texture the colour is found in.

use or_io::gta6::hash::name_hash32;

use super::shading::Feed;

/// The buffer of skin tone records, [`SkinToneRecord`] after [`SkinToneRecord`]; a part picks
/// its record by a number of its material, nought for a part drawn alone.
pub const SKIN_TONES: u32 = 0x8311_FF80;

/// The binding of the skin albedo look-up table, a volume texture the game binds by its name.
pub const ALBEDO_LUT: u32 = 0x76F8_D61D;

/// The name the game finds the skin albedo look-up table by among its global textures.
pub const ALBEDO_LUT_NAME: u32 = name_hash32(b"skinAlbedoLUT");

/// The name of the tone the game builds where none is loaded, and the tone record nought names.
pub const DEFAULT_TONE: u32 = name_hash32(b"default");

/// A skin tone as the game holds it, of the fields the record is built from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinTone {
    /// The colour of the skin the albedo is authored for.
    pub colour: [f32; 3],
    /// Where in the look-up table the tone is found: across, down and in depth.
    pub at: [f32; 3],
    /// Three more numbers the record carries; nought for the built-in tone.
    pub extra: [f32; 3],
    /// What a ped wearing it is given as the weight of the per-pixel term of the look-up's
    /// depth ([`super::ped_layers::ObjectData::depth_weight`]); nought for the built-in tone.
    pub depth_weight: f32,
}

impl SkinTone {
    /// The tone the game builds where no tone is loaded under the name a record asks for.
    pub const DEFAULT: Self = Self {
        colour: [
            f32::from_bits(0x3F5F_88B4),
            f32::from_bits(0x3F23_E4BA),
            f32::from_bits(0x3F06_2B88),
        ],
        at: [0.0, 1.0, 0.0],
        extra: [0.0; 3],
        depth_weight: 0.0,
    };
}

/// The tone a preset falls back to where the one it names is not loaded.
pub const FALLBACK_TONE: u32 = 0xC28F_3ECD;
/// The preset a ped takes where the one it names, or none, is not loaded.
pub const FALLBACK_PRESET: u32 = 0xAC23_15DA;

/// A preset of the loaded skin tones: its name, the tone it names, and its entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinPreset {
    pub name: u32,
    pub tone: u32,
    pub entry: SkinToneEntry,
}

/// The loaded tones by name, and the presets in the order they are loaded.
#[derive(Debug, Clone, Copy)]
pub struct Loaded<'a> {
    pub tones: &'a [(u32, SkinTone)],
    pub presets: &'a [SkinPreset],
}

impl Loaded<'_> {
    /// The tone named `name`, else the fallback tone, else the built-in one.
    // The built-in tone is held under its own name before the loaded ones, which a loaded tone
    // of that name shadows.
    fn tone(&self, name: u32) -> SkinTone {
        let named = |name| (self.tones.iter()).find_map(|(n, t)| (*n == name).then_some(*t));
        let built_in = (name == DEFAULT_TONE).then_some(SkinTone::DEFAULT);
        (named(name).or(built_in))
            .or_else(|| named(FALLBACK_TONE))
            .unwrap_or(SkinTone::DEFAULT)
    }

    /// The record table: record nought the default entry's, then one for each preset.
    pub fn table(&self) -> Vec<u8> {
        let mut bytes =
            SkinToneRecord::of(&self.tone(DEFAULT_TONE), &SkinToneEntry::DEFAULT).bytes();
        for preset in self.presets {
            bytes.extend(SkinToneRecord::of(&self.tone(preset.tone), &preset.entry).bytes());
        }
        bytes
    }

    /// The number of the record of the preset named `name`: its place plus one, else the
    /// fallback preset's, else nought.
    pub fn slot(&self, name: u32) -> u32 {
        let place = |name| (self.presets.iter()).position(|p| p.name == name);
        (place(name).or_else(|| place(FALLBACK_PRESET))).map_or(0, |at| at as u32 + 1)
    }

    /// The depth weight a ped whose record is number `slot` is given: its preset's tone's.
    pub fn depth_weight(&self, slot: u32) -> f32 {
        let preset = slot
            .checked_sub(1)
            .and_then(|at| self.presets.get(at as usize));
        self.tone(preset.map_or(DEFAULT_TONE, |p| p.tone))
            .depth_weight
    }
}

/// One of the game's list of tones a record is built for, of the fields the record takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinToneEntry {
    /// The colour the record states where its look-up falls on [`SkinToneRecord::at`].
    pub colour: [f32; 3],
    /// What is added to the tone's place in the look-up table.
    pub offset: [f32; 3],
}

impl SkinToneEntry {
    /// The entry record nought is built for, which names [`DEFAULT_TONE`].
    pub const DEFAULT: Self = Self {
        colour: [0.0; 3],
        offset: [0.0; 3],
    };
}

/// One 60-byte record of [`SKIN_TONES`], a dword a field.
// The pixel program multiplies the albedo by the colour its look-up gives times
// `colour_scale`, weighted by the part's skin weight; where both coordinates of the look-up
// equal `at` it takes `colour` and samples nothing.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinToneRecord {
    /// One over the tone's colour, so the tone's own colour leaves the albedo as it is.
    pub colour_scale: [f32; 3],
    /// The entry's colour.
    pub colour: [f32; 3],
    /// Not written.
    pub zeros_18: [f32; 3],
    /// The look-up's first and third coordinates at which `colour` stands in for it.
    pub at: [f32; 2],
    /// The look-up's second coordinate: which tone of the table.
    pub row: f32,
    /// The tone's [`SkinTone::extra`].
    pub extra: [f32; 3],
}

const _: () = assert!(std::mem::size_of::<SkinToneRecord>() == 60);

impl SkinToneRecord {
    /// The record nought: the built-in tone's for the default entry.
    pub const AT_REST: Self = Self::of(&SkinTone::DEFAULT, &SkinToneEntry::DEFAULT);

    /// The record the game builds for `entry` from the tone it names.
    pub const fn of(tone: &SkinTone, entry: &SkinToneEntry) -> Self {
        let [across, down, depth] = [
            tone.at[0] + entry.offset[0],
            tone.at[1] + entry.offset[1],
            tone.at[2] + entry.offset[2],
        ];
        Self {
            colour_scale: [
                1.0 / tone.colour[0],
                1.0 / tone.colour[1],
                1.0 / tone.colour[2],
            ],
            colour: entry.colour,
            zeros_18: [0.0; 3],
            at: [across, depth],
            row: down,
            extra: tone.extra,
        }
    }

    /// The record's bytes.
    pub fn bytes(&self) -> Vec<u8> {
        let floats = [
            self.colour_scale.as_slice(),
            &self.colour,
            &self.zeros_18,
            &self.at,
            &[self.row],
            &self.extra,
        ];
        floats
            .concat()
            .iter()
            .flat_map(|f| f.to_le_bytes())
            .collect()
    }
}

/// What the game binds as `hash` for a part drawn alone: record nought of the skin tones, and
/// the look-up table from its own dictionaries.
pub(super) fn stated(hash: u32) -> Option<Feed> {
    match hash {
        SKIN_TONES => Some(Feed::SkinTones),
        ALBEDO_LUT => Some(Feed::GameTexture(ALBEDO_LUT_NAME)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_nought_undoes_the_built_in_tone_and_looks_up_its_row() {
        let rest = SkinToneRecord::AT_REST;
        for (scale, colour) in rest.colour_scale.iter().zip(SkinTone::DEFAULT.colour) {
            assert!((scale * colour - 1.0).abs() < 1e-6);
        }
        assert_eq!(rest.colour, [0.0; 3]);
        assert_eq!((rest.at, rest.row), ([0.0, 0.0], 1.0));
        assert_eq!(DEFAULT_TONE, 0xE4DF_46D5);
        assert_eq!(ALBEDO_LUT_NAME, 0xBC20_EC5C);
    }
}
