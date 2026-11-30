//! A lighting pass of the frame: a pixel program of the game's that reads the targets the
//! deferred passes wrote and writes the lit frame, drawn over the whole screen. What fills each
//! binding of the standard material's program, by the hash of its name.

use std::collections::BTreeSet;

use or_io::gta5::shaders::sgd5::Sgd5Table;

use super::forward::{floats_at, CascadeRecord, EntityRecord};
use super::forward_frame::Frame;
use super::shading::{Feed, Unfed};
use super::{join, numbered, place, Join, Native};
use crate::rdna::{Loc, Lowered, Options, Resource, ResourceKind};
use crate::rdna_cache::Cached;

/// A target written whole, the two channels of the second target, and the first export target
/// that is no colour target.
const WHOLE: u8 = 0xF;
const TWO: u8 = 0b0011;
const COLOUR_TARGETS: u8 = 8;

/// Whether `exports` are a lighting pass's: the lit frame written whole, and two channels of a
/// second target that carries the matte light to the pass that blurs skin.
pub fn lighting_of(exports: &[(u8, u8)]) -> bool {
    let mut colour: Vec<(u8, u8)> = (exports.iter().copied())
        .filter(|(target, _)| *target < COLOUR_TARGETS)
        .collect();
    colour.sort_unstable();
    colour.dedup();
    colour == [(0, WHOLE), (1, TWO)]
}

/// Whether `exports` are those of a pass that bakes a table a lighting pass reads: two channels
/// of one target.
pub fn table_of(exports: &[(u8, u8)]) -> bool {
    let mut colour = (exports.iter()).filter(|(target, _)| *target < COLOUR_TARGETS);
    colour.next() == Some(&(0, TWO)) && colour.all(|export| *export == (0, TWO))
}

/// The lights' constant buffer, 544 bytes.
const LIGHTS: u32 = 0xBC56_297B;
const LIGHTS_BYTES: usize = 544;
/// The dword of it that turns the directional light on: nought passes the whole of it over.
const LIGHTS_DIRECTIONAL: usize = 0x30;
/// The view's own constant buffer, 480 bytes, of which a lighting program reads the eye's place.
const VIEW: u32 = 0x0748_7391;
const VIEW_BYTES: usize = 480;
const FRAME_RECORD_BYTES: usize = 2048;

/// The textures a lighting program loads integers of: the lights by cell, the stencil plane and
/// the water's mask. A texel loaded as floats loses a word that is no number, as the cell that
/// holds no light is.
const INTEGERS: [u32; 3] = [0xB95E_05A2, 0xAAB0_CCB1, 0xBC85_1C9B];

/// What fills the binding named `hash` of the standard material's lighting program.
#[derive(Debug, Clone, PartialEq)]
enum Rest {
    /// Noughts, which are the game's own state while what writes the binding is off, or which
    /// the stated bytes of another binding keep the program from reading.
    Noughts,
    Bytes(Vec<u8>),
    /// The game's one white texel.
    White,
    /// What the renderer fills from the frame it lights.
    Frame(Frame),
}

/// The bindings left at nought: the game's own state while what writes each is off, or what the
/// stated bytes of another binding keep the program from reading. A loop may count to a number
/// of theirs.
pub(super) const AT_REST: &[u32] = &[
    // A word a tile of the mask: with bit 14 at nought no pixel's share is rebuilt from the
    // pixels about it. No writer of the editor's sets a bit of its own tile words either.
    0x5414_EF43,
    // The stencil plane: no interior, class nought.
    0xAAB0_CCB1,
    // The clouds' density map: a depth of nought through them, the share carried by the view's
    // lighting record as a forward pass has it.
    0xC6F8_AAEE,
    // The bent-cone target, not read while the view's record states no occlusion strength.
    0x90E2_5369,
    // Read only in the block the lights' buffer closes at +0x1D8 and +0x1DC.
    0xBB02_FEF2,
    0xA11A_E320,
    0x861C_93F6,
    0x8E5A_09E4,
    // The water's mask and targets, the underwater windows, the scattering block and the water
    // windows' buffer: no water, every flag clear.
    0xBC85_1C9B,
    0xC1D1_03A8,
    0x71E7_A83B,
    0x47EC_835D,
    0x11C7_55B3,
    0x9E85_79C5,
    0x1C19_0CD1,
    0x3E80_38DB,
    0xB78C_557C,
    0xADED_FF3F,
    // The local lights' shadow masks and records, inside the loop no cell enters.
    0xE6E8_2359,
    0xF6EA_1860,
    0x738C_9838,
    0xBFCD_9D5A,
    0x8B4F_7D5F,
    0x03E5_2E1C,
    // A frame record read under an instance flag the entity's record leaves clear.
    0x9280_A9BF,
    // The draws' records, of which record nought is picked.
    0xE9DA_8713,
];

/// The feed of each binding the standard material's lighting program names; `None` for a name
/// it does not bind, which another kind's program may.
fn rest_of(hash: u32) -> Option<Rest> {
    use Rest::{Bytes, Noughts, White};
    let frame = |frame| Some(Rest::Frame(frame));
    match hash {
        _ if AT_REST.contains(&hash) => Some(Noughts),
        // The four targets, the depth twice (the second for the mask's rebuild) and the mask.
        0xFE00_AECB => frame(Frame::Target(0)),
        0x25CD_C3C1 => frame(Frame::Target(1)),
        0x8FDE_7540 => frame(Frame::Target(2)),
        0x819F_BAEC => frame(Frame::Target(3)),
        0x0CDE_1598 | 0x4CE9_4B63 => frame(Frame::Depth),
        0x7549_43FC => frame(Frame::SunMask),
        // The tint translucent casters leave on the sun: white leaves the light as it is.
        0x1609_AB73 => Some(White),
        // The air's transmittance by height: white, the editor's sun being stated whole.
        0x136D_4AF8 => Some(White),
        0xF10E_2D76 => frame(Frame::Falloff),
        // The light from all around, matte and gloss: one texel each of the probe's mean, which
        // switches off its direction, what stands close and any reflection of the surroundings.
        0x8128_44E6 | 0x28F6_C2DF => frame(Frame::MeanAround),
        0xB95E_05A2 => frame(Frame::NoLights),
        // The ambient cube's scalar that multiplies the directional light, and the frame's
        // scale: one, where nothing pre-exposes.
        0xBD93_BF83 => Some(Bytes(floats_at(32 * 12, 0x54, &[1.0]))),
        0xDAAF_2AC8 => Some(Bytes(floats_at(16, 0, &[1.0; 3]))),
        // The directional light on; every local light, the occlusion's three floats, the
        // desaturation and the bent target's size at nought.
        LIGHTS => {
            let mut bytes = vec![0; LIGHTS_BYTES];
            bytes[LIGHTS_DIRECTIONAL..LIGHTS_DIRECTIONAL + 4].copy_from_slice(&1u32.to_le_bytes());
            Some(Bytes(bytes))
        }
        // The frame record: every flag clear and no count. The size it holds the water mask's
        // place to is nought too, which leaves the place as it is.
        0x6E87_25E4 => Some(Bytes(vec![0; FRAME_RECORD_BYTES])),
        0x314B_8C17 => frame(Frame::ViewRecord),
        // The eye at the origin: the view's record takes a pixel to a place about the eye.
        VIEW => Some(Bytes(vec![0; VIEW_BYTES])),
        0xA6D7_79F9 => Some(Bytes(CascadeRecord::AT_REST.bytes())),
        0x598E_AD6B => Some(Bytes(EntityRecord::AT_REST.bytes())),
        _ => super::forward_frame::frame_of(hash).map(Rest::Frame),
    }
}

/// The user register a lighting program holds the heap in.
const HEAP: u8 = 14;

/// What fills `resource`, which a lighting stage picks by a number it computes: the lights' own
/// textures, arrays of the heap picked by a light's number. Bound as the heap is with no
/// material's numbers, each lowers to its first entry, a blank texel, which no light reads
/// while no cell holds one.
pub(super) fn picked(resource: &Resource) -> Option<Feed> {
    let at = resource.at.as_ref()?;
    match (&resource.kind, resource.count) {
        (ResourceKind::Texture { dim, .. }, Some(_)) if at.root == HEAP && at.path.is_empty() => {
            Some(Feed::Heap { dim: *dim })
        }
        _ => None,
    }
}

/// `feed`, one binding of a lighting stage, as [`rest_of`] states it. `Err` names a binding the
/// table does not state, which no noughts are known to be the rest of.
pub(super) fn at_rest(feed: Feed) -> Result<Feed, Unfed> {
    let hash = match &feed {
        Feed::Zero(Some(hash)) => *hash,
        Feed::View(_) => VIEW,
        // The records a deferred pass is given of the same names.
        Feed::Stated(_) if feed == super::trees::view_at_rest() => {
            super::forward_frame::VIEW_LIGHTING
        }
        Feed::Stated(_) if feed == super::trees::frame_at_rest() => super::trees::FRAME_RECORD,
        _ => return Ok(feed),
    };
    match rest_of(hash).ok_or(Unfed::Unlit(hash))? {
        Rest::Noughts => Ok(Feed::Zero(Some(hash))),
        Rest::Bytes(bytes) => Ok(Feed::Stated(bytes)),
        Rest::White => Ok(Feed::White),
        Rest::Frame(frame) => Ok(Feed::Frame(frame)),
    }
}

/// The place of the view's lighting record a lighting stage reads beside a lit forward one's:
/// the occlusion's strength, which the frame leaves at nought.
pub(super) const VIEW_LIGHTING_READ: (u32, u32) = (0x228, 0x22C);

/// `native`, a lighting pass's pixel program, lowered through the kept translations with the
/// kind of each texture it loads texels of stated: unsigned integers for [`INTEGERS`], floats
/// for the rest. `Err` is the refusal as it is said.
pub fn lower(native: &Native, table: &Sgd5Table) -> Result<Lowered, String> {
    let translate = |options: &Options| match &*super::kept::translations()
        .get_or_translate(&native.program, options)
        .0
    {
        Cached::Translated(lowered) => Ok((**lowered).clone()),
        Cached::Refused { message, .. } => Err(message.clone()),
    };
    let mut options = Options::default();
    let lowered = translate(&options)?;
    let loaded: BTreeSet<Loc> = lowered.image_loads();
    if loaded.is_empty() {
        return Ok(lowered);
    }
    let kind = native.program.kind;
    for resource in &lowered.resources {
        let Some(at) = resource.at.as_ref().filter(|at| loaded.contains(at)) else {
            continue;
        };
        let named = match join(numbered(place(resource), kind), &native.records, table) {
            Join::Named { named, .. } => Some(named.name_hash),
            _ => None,
        };
        let integers = named.is_some_and(|hash| INTEGERS.contains(&hash));
        let scalar = match integers {
            true => naga::ScalarKind::Uint,
            false => naga::ScalarKind::Float,
        };
        options.image_kinds.insert(at.clone(), scalar);
    }
    translate(&options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rdna_bind::forward_frame::tests::{exporting, lowered};
    use crate::rdna_bind::forward_frame::{DIRECTIONAL_LIGHT, VIEW_LIGHTING};
    use crate::rdna_bind::shading::feed;

    const FRAME_RECORD: u32 = 0x6E87_25E4;
    const LIGHTING: [(u32, u32); 3] = [(9, 0), (0, 15), (1, 3)];
    /// The occlusion's strength in the view's lighting record, +0x228: row 34, its third dword.
    const OCCLUSION: &str = "cb0_[34].z";

    #[test]
    fn a_lighting_stage_is_fed_whole_and_one_of_other_targets_or_names_is_not() {
        let names = [VIEW_LIGHTING, LIGHTS, FRAME_RECORD, DIRECTIONAL_LIGHT];
        let (native, table) = exporting(&LIGHTING, &names);
        let none = Sgd5Table::default();
        let stage = feed(&native, lowered(OCCLUSION), &table, &none)
            .expect("a lighting stage is fed whole");
        let feeds: Vec<Feed> = stage.feeds.into_iter().map(|fed| fed.feed).collect();
        assert_eq!(feeds[0], Feed::Frame(Frame::ViewLighting));
        assert_eq!(feeds[1], at_rest(Feed::Zero(Some(LIGHTS))).unwrap());
        assert_eq!(feeds[2], Feed::Stated(vec![0; FRAME_RECORD_BYTES]));
        assert_eq!(feeds[3], Feed::Frame(Frame::DirectionalLight));
        // One channel fewer of the second target is no lighting pass, and no pass the frame knows.
        let (other, table) = exporting(&[(9, 0), (0, 15), (1, 1)], &names);
        let fed = feed(&other, lowered(OCCLUSION), &table, &none);
        assert_eq!(fed.err(), Some(Unfed::Targets));
        // A name the table does not state is refused by that name: the clear coat's fifth target.
        let coated = [VIEW_LIGHTING, LIGHTS, FRAME_RECORD, 0x26AC_6217];
        let (native, table) = exporting(&LIGHTING, &coated);
        let fed = feed(&native, lowered(OCCLUSION), &table, &none);
        assert_eq!(fed.err(), Some(Unfed::Unlit(0x26AC_6217)));
        // The occlusion's strength is a lighting pass's to read: a lit forward one is refused it,
        // and a lighting pass is refused a place of the record nothing states.
        let (forward, table) = exporting(&[(9, 0), (0, 15), (1, 15)], &names);
        let fed = feed(&forward, lowered(OCCLUSION), &table, &none);
        assert_eq!(fed.err(), Some(Unfed::Unread(VIEW_LIGHTING)));
        let (native, table) = exporting(&LIGHTING, &names);
        let fed = feed(&native, lowered("cb0_[4].x"), &table, &none);
        assert_eq!(fed.err(), Some(Unfed::Unread(VIEW_LIGHTING)));
    }

    /// Every name the standard material's lighting program binds.
    const NAMES: [u32; 51] = [
        0x0048_742C,
        0x03E5_2E1C,
        0x0748_7391,
        0x0CDE_1598,
        0x11C7_55B3,
        0x136D_4AF8,
        0x1609_AB73,
        0x1C19_0CD1,
        0x25CD_C3C1,
        0x28F6_C2DF,
        0x3094_0D63,
        0x314B_8C17,
        0x3E80_38DB,
        0x410A_2FC7,
        0x47EC_835D,
        0x4CE9_4B63,
        0x5414_EF43,
        0x598E_AD6B,
        0x6E87_25E4,
        0x71E7_A83B,
        0x738C_9838,
        0x7549_43FC,
        0x8128_44E6,
        0x819F_BAEC,
        0x861C_93F6,
        0x8B4F_7D5F,
        0x8E5A_09E4,
        0x8FDE_7540,
        0x90E2_5369,
        0x9280_A9BF,
        0x9E85_79C5,
        0xA11A_E320,
        0xA6D7_79F9,
        0xA96F_368C,
        0xAAB0_CCB1,
        0xADED_FF3F,
        0xB78C_557C,
        0xB95E_05A2,
        0xBB02_FEF2,
        0xBC56_297B,
        0xBC85_1C9B,
        0xBD93_BF83,
        0xBFCD_9D5A,
        0xC1D1_03A8,
        0xC6F8_AAEE,
        0xDAAF_2AC8,
        0xE6E8_2359,
        0xE9DA_8713,
        0xF10E_2D76,
        0xF6EA_1860,
        0xFE00_AECB,
    ];

    #[test]
    fn a_lighting_pass_writes_the_lit_frame_whole_and_two_channels_of_a_second_target() {
        assert!(lighting_of(&[(0, 15), (1, 3)]));
        // The depth export beside them is no colour target.
        assert!(lighting_of(&[(9, 0), (1, 3), (0, 15), (0, 15)]));
        assert!(!lighting_of(&[(0, 15), (1, 15)]), "a lit forward pass");
        assert!(!lighting_of(&[(0, 15)]), "an emissive forward pass");
        let deferred = [(0, 15), (1, 15), (2, 15), (3, 15), (4, 3)];
        assert!(!lighting_of(&deferred));
        // A table's bake writes two channels of one target, and a lighting pass does not.
        assert!(table_of(&[(0, 3)]) && table_of(&[(0, 3), (9, 0)]));
        assert!(!table_of(&[(0, 15)]) && !table_of(&[(0, 3), (1, 3)]) && !table_of(&[]));
        assert!(!table_of(&[(0, 15), (1, 3)]) && !lighting_of(&[(0, 3)]));
    }

    #[test]
    fn every_binding_of_the_standard_program_is_stated_and_no_other_name_is() {
        for name in NAMES {
            assert!(rest_of(name).is_some(), "0x{name:08X} is not stated");
        }
        // The fifth target, which the clear-coat's program reads and the standard's does not.
        assert_eq!(rest_of(0x26AC_6217), None);
        assert_eq!(
            at_rest(Feed::Zero(Some(0x26AC_6217))),
            Err(Unfed::Unlit(0x26AC_6217))
        );
        // A binding with no name of the game's stays what it was.
        assert_eq!(at_rest(Feed::Sampler), Ok(Feed::Sampler));
        assert_eq!(at_rest(Feed::Zero(None)), Ok(Feed::Zero(None)));
    }

    #[test]
    fn the_directional_light_is_on_and_the_frame_fills_what_it_holds() {
        let Ok(Feed::Stated(lights)) = at_rest(Feed::Zero(Some(LIGHTS))) else {
            panic!("the lights' buffer is not stated");
        };
        assert_eq!(lights.len(), LIGHTS_BYTES);
        assert_eq!(lights[0x30..0x34], 1u32.to_le_bytes());
        assert!(lights[..0x30]
            .iter()
            .chain(&lights[0x34..])
            .all(|b| *b == 0));
        let frame = |hash| at_rest(Feed::Zero(Some(hash)));
        assert_eq!(frame(0xFE00_AECB), Ok(Feed::Frame(Frame::Target(0))));
        assert_eq!(frame(0x819F_BAEC), Ok(Feed::Frame(Frame::Target(3))));
        assert_eq!(frame(0x0CDE_1598), frame(0x4CE9_4B63));
        assert_eq!(frame(0xB95E_05A2), Ok(Feed::Frame(Frame::NoLights)));
        assert_eq!(frame(0x8128_44E6), frame(0x28F6_C2DF));
        assert_eq!(frame(0xA96F_368C), Ok(Feed::Frame(Frame::DirectionalLight)));
        // A deferred pass's record of the view's lighting gives way to the frame's.
        assert_eq!(
            at_rest(crate::rdna_bind::trees::view_at_rest()),
            Ok(Feed::Frame(Frame::ViewLighting))
        );
        assert_eq!(frame(0x5414_EF43), Ok(Feed::Zero(Some(0x5414_EF43))));
        assert!(INTEGERS.iter().all(|name| NAMES.contains(name)));
        assert!(AT_REST
            .iter()
            .all(|name| rest_of(*name) == Some(Rest::Noughts)));
    }
}
