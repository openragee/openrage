//! A lighting pass of the frame: a pixel program of the game's that reads the targets the
//! deferred passes wrote and writes the lit frame, drawn over the whole screen. What fills each
//! binding of the programs of the kinds the editor's models write, by the hash of its name, and
//! the guard that has each program light the pixels of its own kind.

use std::collections::BTreeSet;

use or_io::gta5::shaders::sgd5::Sgd5Table;

use super::forward::{floats_at, EntityRecord};
use super::forward_frame::Frame;
use super::shading::{Fed, Feed, Unfed};
use super::{join, numbered, place, Join, Native, Place, Record};
use crate::dxil::ShaderKind;
use crate::rdna::{IndexSource, Loc, Lowered, Options, Resource, ResourceKind};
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

/// The lights' constant buffer, 544 bytes, which the frame keeps: the directional light on, how
/// the occlusion weighs, and the size of the occlusion's target.
pub const LIGHTS: u32 = 0xBC56_297B;
/// The view's own constant buffer, 480 bytes, which the frame keeps: a lighting program reads
/// the eye's place of it, and the occlusion's program the view's axes and its two scales.
pub const VIEW: u32 = 0x0748_7391;
const FRAME_RECORD_BYTES: usize = 2048;
/// The frame record's word that lets every pixel take the nearest cascade of the sun's shadow:
/// at one, the program that resolves the shadow reads no bit a pixel of the buffer that would
/// say which may.
const EVERY_PIXEL_NEAREST: (usize, f32) = (0x52C, 1.0);

/// The frame record: every flag clear and no count, and every pixel let into the nearest
/// cascade. The size it holds the water mask's place to is nought too, which leaves the place
/// as it is.
fn frame_record() -> Vec<u8> {
    floats_at(
        FRAME_RECORD_BYTES,
        EVERY_PIXEL_NEAREST.0,
        &[EVERY_PIXEL_NEAREST.1],
    )
}

/// The textures a lighting program loads integers of: the lights by cell, the stencil plane and
/// the water's mask. A texel loaded as floats loses a word that is no number, as the cell that
/// holds no light is.
const INTEGERS: [u32; 3] = [0xB95E_05A2, 0xAAB0_CCB1, 0xBC85_1C9B];

/// What fills the binding named `hash` of a lighting program.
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
    // The stencil plane: no interior, class nought.
    0xAAB0_CCB1,
    // The clouds' density map: a depth of nought through them, the share carried by the view's
    // lighting record as a forward pass has it.
    0xC6F8_AAEE,
    // What the occlusion's program reads only of a frame before this one, which its constants
    // say there is none of: the motion, the depth and the visibility before.
    0x01F4_DEF2,
    0xBCA9_72D6,
    0xE6BD_3E4E,
    // The water's coarse mask, read only where two words of the scattering block are set.
    0xA601_70D6,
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
    // Skin's tables of materials and profiles: profile nought, one lobe and no subsurface flag,
    // with which the program adds nothing of them.
    0x124C_2194,
    0x3B31_6B01,
    0x8311_FF80,
    0x7216_1051,
    0x880B_9F1C,
    0xCE94_CDE4,
    // The frame without its surfaces' colours, which the meter reads only where its constants
    // state an amount of it: none.
    0xE714_702C,
    // The curve a frame metered by a key luminance is compensated by, which the exposure's
    // program samples only where its constants state no fixed compensation: they state one.
    0x723A_07E6,
    // What the program that resolves the sun's shadow reads beside the map. The bucket of tiles
    // a dispatch resolves and where each bucket's tiles begin: the first bucket, from the first
    // tile.
    0x00AF_7035,
    0x5D60_8F34,
    // A basis and three textures read only of a surface whose kind states one: kind nought
    // states none.
    0xB2D1_C3BC,
    0x64CD_CF0B,
    0xC596_7399,
    // A bit a pixel that lets the nearest cascade be taken, read unless the frame record lets
    // every pixel, and a texture read only where the march's block says so: neither is read.
    0x668C_BC76,
    0x8144_66D0,
    // The colour translucent casters leave, sampled only where their own map holds something
    // before the pixel: that map is white, the farthest.
    0xE108_D4E3,
    // The shadow at half the frame's size, read only for a tile whose word asks for it.
    0x0165_AF8A,
    0x42B2_34AF,
];

/// What the frame keeps for the programs that meter it, by the names they bind: the lit frame
/// they read, the texel of its least and greatest luminance, the meter's constants, the bins
/// the first program counts into, and the means and the contrast weights the second writes.
pub const METERED: u32 = 0x8CD7_EA24;
pub const LEAST_AND_GREATEST: u32 = 0x40D6_CB7B;
pub const METER_CONSTANTS: u32 = 0x3916_9F08;
pub const BINS: u32 = 0xFD8F_6AF7;
pub const MEANS: u32 = 0x629C_DEC0;
pub const CONTRAST: u32 = 0x4453_E49C;
/// And for the passes that expose and tone it: the scale the frame's light is held in, the
/// means as the exposure's program reads them, the texel of the stops (the frame before's
/// where that program reads it, this frame's where the tone's vertex program does), the buffer
/// the exposure's program leaves the frame's curve in, the constants of both, the frame the
/// tone's program reads, and the constants that place the triangle a pass draws.
pub const FRAME_SCALE: u32 = 0xDAAF_2AC8;
pub const MEANS_READ: u32 = 0x1688_0484;
pub const STOPS: u32 = 0xD5B8_A0FD;
pub const CURVE_LEFT: u32 = 0xE9AD_7A01;
pub const TONE_CONSTANTS: u32 = 0x4EE7_C63F;
pub const TONED: u32 = 0xE218_4FED;
pub const PLACED: u32 = 0x6771_6450;
/// And for the three programs that take the least and the greatest luminance of the lit frame,
/// a texel a group of sixteen by sixteen each time: the sums of the frame's thirds down and
/// across and the least, the greatest and the mean as one step writes them, and the two
/// thirds as the next reads them. The third is read under the lit frame's own name, and the
/// last step's is the texel the meter reads.
pub const RANGE_DOWN: u32 = 0x0866_6A56;
pub const RANGE_ACROSS: u32 = 0x7250_C6B2;
pub const RANGE: u32 = 0xE012_5631;
pub const RANGE_DOWN_READ: u32 = 0x1315_D709;
pub const RANGE_ACROSS_READ: u32 = 0xF087_ED7A;
/// And for the program that takes each pixel's occlusion from the depth about it: its
/// constants, the noise it turns its taps by, the copies of the normals and of the depth it
/// reads, the target it writes (which the lighting programs read under a name of their own) and
/// the texel a tile of eight by eight it writes beside it.
pub const CONES_CONSTANTS: u32 = 0x22E3_06C7;
pub const CONES_NOISE: u32 = 0x2618_E66D;
pub const NORMAL_COPY: u32 = 0xA85B_7345;
pub const DEPTH_COPY: u32 = 0xCD7F_345E;
pub const CONES_WRITTEN: u32 = 0x5AF0_39AA;
pub const CONES: u32 = 0x90E2_5369;
pub const CONES_TILES: u32 = 0x2CAA_5D1F;
/// And for the program that resolves the sun's shadow into the mask the lighting reads: the
/// cascades' constants, the block that states the view and the march through the screen, the
/// tiles it resolves (read under another name by the lighting, which rebuilds a pixel's share
/// where a tile's word asks), the map, the noise it turns its taps by, and the two textures it
/// writes: the root of the share of the light that arrives, and the colour translucent casters
/// leave.
pub const CASCADES: u32 = 0xA6D7_79F9;
pub const SHADOW_VIEW: u32 = 0x37F2_F968;
pub const SHADOW_TILES: u32 = 0x7BBD_A276;
pub const SUN_TILES: u32 = 0x5414_EF43;
pub const SHADOW_MAP: u32 = 0x7826_2FB4;
pub const SHADOW_NOISE: u32 = 0x12A7_C75B;
pub const SUN_ROOTS: u32 = 0xD21D_C24E;
pub const SUN_TINT: u32 = 0x9982_2A87;
const KEPT: [u32; 35] = [
    CASCADES,
    SHADOW_VIEW,
    SHADOW_TILES,
    SUN_TILES,
    SHADOW_MAP,
    SHADOW_NOISE,
    SUN_ROOTS,
    SUN_TINT,
    LIGHTS,
    VIEW,
    CONES_CONSTANTS,
    CONES_NOISE,
    NORMAL_COPY,
    DEPTH_COPY,
    CONES_WRITTEN,
    CONES,
    CONES_TILES,
    RANGE_DOWN,
    RANGE_ACROSS,
    RANGE,
    RANGE_DOWN_READ,
    RANGE_ACROSS_READ,
    METERED,
    LEAST_AND_GREATEST,
    METER_CONSTANTS,
    BINS,
    MEANS,
    CONTRAST,
    FRAME_SCALE,
    MEANS_READ,
    STOPS,
    CURVE_LEFT,
    TONE_CONSTANTS,
    TONED,
    PLACED,
];
/// The constants of the frame's output, 160 bytes: no flag of a display of high range set.
const OUTPUT: u32 = 0xC153_FE56;
const OUTPUT_BYTES: usize = 160;

/// The feed of each binding the lighting programs of the kinds the editor's models write name
/// (the standard, clear coat, emissive, translucency and skin), and of each the compute
/// programs that meter the lit frame name; `None` for any other name.
fn rest_of(hash: u32) -> Option<Rest> {
    use Rest::{Bytes, Noughts, White};
    let frame = |frame| Some(Rest::Frame(frame));
    match hash {
        _ if AT_REST.contains(&hash) => Some(Noughts),
        _ if KEPT.contains(&hash) => frame(Frame::Kept(hash)),
        // The four targets, the depth twice (the second for the mask's rebuild) and the mask.
        0xFE00_AECB => frame(Frame::Target(0)),
        0x25CD_C3C1 => frame(Frame::Target(1)),
        0x8FDE_7540 => frame(Frame::Target(2)),
        0x819F_BAEC => frame(Frame::Target(3)),
        0x0CDE_1598 | 0x4CE9_4B63 => frame(Frame::Depth),
        0x7549_43FC => frame(Frame::SunMask),
        // The fifth target: a clear coat's roughness and normal, an emissive surface's light.
        0x26AC_6217 => frame(Frame::Target(5)),
        // The tint translucent casters leave on the sun: white leaves the light as it is.
        0x1609_AB73 => Some(White),
        // The air's transmittance by height: white, the editor's sun being stated whole.
        0x136D_4AF8 => Some(White),
        0xF10E_2D76 => frame(Frame::Falloff),
        // The light from all around, matte and gloss, which the game gathers by rays and the
        // editor writes from its own surroundings.
        0x8128_44E6 => frame(Frame::AroundMatte),
        0x28F6_C2DF => frame(Frame::AroundGloss),
        0xFC3B_DE55 => frame(Frame::AroundGlossUnder),
        0xB95E_05A2 => frame(Frame::NoLights),
        // The ambient cube's scalar that multiplies the directional light.
        0xBD93_BF83 => Some(Bytes(floats_at(32 * 12, 0x54, &[1.0]))),
        OUTPUT => Some(Bytes(vec![0; OUTPUT_BYTES])),
        0x6E87_25E4 => Some(Bytes(frame_record())),
        0x314B_8C17 => frame(Frame::ViewRecord),
        // The map of the translucent casters: white, with nothing before any pixel.
        0x7FF6_261C => Some(White),
        0x598E_AD6B => Some(Bytes(EntityRecord::AT_REST.bytes())),
        _ => super::forward_frame::frame_of(hash).map(Rest::Frame),
    }
}

/// The user registers a pass of the frame holds the heap in: a lighting program's, and a compute
/// program's.
const HEAPS: [u8; 2] = [14, 6];
/// The dword of the lights' buffer that numbers the heap entry the shadow's march through the
/// screen samples.
const MARCHED: u32 = 0x218;

/// What fills `resource`, which a stage of the frame's own picks by a number it computes: the
/// lights' own textures, arrays of the heap picked by a light's number, and the texture the
/// shadow's march through the screen samples. Bound as the heap is with no material's numbers,
/// each lowers to its first entry, a blank texel, which no light reads while no cell holds one
/// and which the march adds nothing by while its opacities are nought.
pub(super) fn picked(
    resource: &Resource,
    kind: ShaderKind,
    records: &[Record],
    table: &Sgd5Table,
) -> Option<Feed> {
    let at = resource.at.as_ref()?;
    if !HEAPS.contains(&at.root) || !at.path.is_empty() {
        return None;
    }
    match (&resource.kind, resource.count, &at.index) {
        (ResourceKind::Texture { dim, .. }, Some(_), _) => Some(Feed::Heap { dim: *dim }),
        // One entry, by the number the lights' buffer states for the march.
        (ResourceKind::Texture { .. }, None, Some(index)) => {
            let IndexSource::Data {
                buffer,
                offset: MARCHED,
                plus: None,
            } = &index.source
            else {
                return None;
            };
            let place = Place::Table {
                root: buffer.root,
                offset: buffer.offset,
            };
            let lights = matches!(
                join(numbered(place, kind), records, table),
                Join::Named { named, .. } if named.name_hash == LIGHTS
            );
            (lights && buffer.path.is_empty() && buffer.index.is_none()).then_some(Feed::Zero(None))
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

/// The places of the view's lighting record a lighting stage reads beside a lit forward one's:
/// the sheen desaturation (+0x140), the sheen roughness boost (+0x1AC) and its packed half-float
/// ramp (+0x1C0), and the occlusion's strength (+0x228).
pub(super) const VIEW_LIGHTING_READ: &[(u32, u32)] = &[
    (0x140, 0x144),
    (0x1AC, 0x1B0),
    (0x1C0, 0x1C4),
    (0x228, 0x22C),
];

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

/// The kinds of material whose pixels one lighting pass lights.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lights {
    /// The pixels of this kind, by its own program.
    Only(u32),
    /// Every pixel but those of these kinds: the standard program, which lights each kind that
    /// has no program of its own drawn beside it.
    AllBut(Vec<u32>),
}

impl Lights {
    /// What the pass of `kind`'s program lights where the programs of `drawn` are drawn in one
    /// frame: kind nought's is the standard program.
    pub fn of(kind: u32, drawn: &[u32]) -> Self {
        match kind {
            0 => Self::AllBut(drawn.iter().copied().filter(|kind| *kind != 0).collect()),
            kind => Self::Only(kind),
        }
    }

    /// Whether the pass lights a pixel of `kind`.
    pub fn lights(&self, kind: u32) -> bool {
        match self {
            Self::Only(only) => *only == kind,
            Self::AllBut(others) => !others.contains(&kind),
        }
    }
}

/// The low bits of the colour target's fourth channel, as a byte, that hold a pixel's kind.
const KIND_BITS: u32 = 31;

/// Have the pixel stage `module`, a lighting pass fed as `feeds`, light only the pixels `lights`
/// says: its entry point first loads the colour target's texel under the pixel and discards one
/// of another kind, before the translated program runs, which is left as it is.
// The editor's own selection: the game draws each kind over the tiles a compute pass lists for
// it, at a depth its engine tests, and neither that pass nor that state is the editor's.
pub fn guard(module: &mut naga::Module, feeds: &[Fed], lights: &Lights) -> Result<(), String> {
    use naga::{BinaryOperator as Op, Expression as E, Literal, ScalarKind, Span, Statement};
    let colour = (feeds.iter())
        .find(|fed| fed.feed == Feed::Frame(Frame::Target(0)))
        .ok_or("the stage binds no colour target to tell a pixel's kind by")?;
    let (texture, _) = (module.global_variables.iter())
        .find(|(_, global)| {
            (global.binding.as_ref())
                .is_some_and(|at| (at.group, at.binding) == (colour.group, colour.binding))
        })
        .ok_or("the colour target's binding is not the module's")?;
    let entry = (module.entry_points.iter_mut())
        .find(|entry| entry.stage == naga::ShaderStage::Fragment)
        .ok_or("the module has no pixel stage")?;
    let function = &mut entry.function;
    let position = (function.arguments.iter())
        .position(|argument| {
            matches!(
                argument.binding,
                Some(naga::Binding::BuiltIn(naga::BuiltIn::Position { .. }))
            )
        })
        .ok_or("the pixel stage takes no position")?;
    let mut add = |expression: E| function.expressions.append(expression, Span::UNDEFINED);
    // What no statement emits: the argument, the texture and the numbers.
    let at = add(E::FunctionArgument(position as u32));
    let texture = add(E::GlobalVariable(texture));
    let level = add(E::Literal(Literal::I32(0)));
    let byte = add(E::Literal(Literal::F32(255.0)));
    let bits = add(E::Literal(Literal::U32(KIND_BITS)));
    let kinds: Vec<_> = match lights {
        Lights::Only(kind) => vec![add(E::Literal(Literal::U32(*kind)))],
        Lights::AllBut(others) => (others.iter())
            .map(|kind| add(E::Literal(Literal::U32(*kind))))
            .collect(),
    };
    let binary = |op, left, right| E::Binary { op, left, right };
    let pixel = add(E::Swizzle {
        size: naga::VectorSize::Bi,
        vector: at,
        pattern: [
            naga::SwizzleComponent::X,
            naga::SwizzleComponent::Y,
            naga::SwizzleComponent::X,
            naga::SwizzleComponent::X,
        ],
    });
    let first = pixel;
    let texel = add(E::As {
        expr: pixel,
        kind: ScalarKind::Sint,
        convert: Some(4),
    });
    let held = add(E::ImageLoad {
        image: texture,
        coordinate: texel,
        array_index: None,
        sample: None,
        level: Some(level),
    });
    let fourth = add(E::AccessIndex {
        base: held,
        index: 3,
    });
    let scaled = add(binary(Op::Multiply, fourth, byte));
    let cut = add(E::As {
        expr: scaled,
        kind: ScalarKind::Uint,
        convert: Some(4),
    });
    let kind = add(binary(Op::And, cut, bits));
    // Discarded: a pixel of another kind than the one, or of any of the others.
    let mut discarded = None;
    for other in kinds {
        let op = match lights {
            Lights::Only(_) => Op::NotEqual,
            Lights::AllBut(_) => Op::Equal,
        };
        let test = add(binary(op, kind, other));
        discarded = Some(match discarded {
            Some(before) => add(binary(Op::LogicalOr, before, test)),
            None => test,
        });
    }
    let Some(discarded) = discarded else {
        return Ok(());
    };
    let emitted = function.expressions.range_from(first.index());
    let mut body = naga::Block::new();
    body.push(Statement::Emit(emitted), Span::UNDEFINED);
    body.push(
        Statement::If {
            condition: discarded,
            accept: naga::Block::from_vec(vec![Statement::Kill]),
            reject: naga::Block::new(),
        },
        Span::UNDEFINED,
    );
    body.extend_block(std::mem::take(&mut function.body));
    function.body = body;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rdna_bind::forward_frame::tests::{exporting, lowered};
    use crate::rdna_bind::forward_frame::{DIRECTIONAL_LIGHT, VIEW_LIGHTING};
    use crate::rdna_bind::shading::feed;

    const FRAME_RECORD: u32 = 0x6E87_25E4;
    /// A name of the game's no lighting program of these kinds binds.
    const UNSTATED: u32 = 0xA000_0001;
    const LIGHTING: [(u32, u32); 3] = [(9, 0), (0, 15), (1, 3)];
    /// The occlusion's strength in the view's lighting record, +0x228: row 34, its third dword.
    const OCCLUSION: &str = "cb0_[34].z";

    #[test]
    fn a_lighting_stage_is_fed_whole_and_one_of_other_targets_or_names_is_not() {
        let names = [VIEW_LIGHTING, LIGHTS, FRAME_RECORD, DIRECTIONAL_LIGHT];
        let (native, table) = exporting(&LIGHTING, &names);
        let none = Sgd5Table::default();
        let stage = feed(&native, lowered(OCCLUSION), &table, &none, false)
            .expect("a lighting stage is fed whole");
        let feeds: Vec<Feed> = stage.feeds.into_iter().map(|fed| fed.feed).collect();
        assert_eq!(feeds[0], Feed::Frame(Frame::ViewLighting));
        assert_eq!(feeds[1], Feed::Frame(Frame::Kept(LIGHTS)));
        assert_eq!(feeds[2], Feed::Stated(frame_record()));
        assert_eq!(feeds[3], Feed::Frame(Frame::DirectionalLight));
        // One channel fewer of the second target is no lighting pass, and no pass the frame knows.
        let (other, table) = exporting(&[(9, 0), (0, 15), (1, 1)], &names);
        let fed = feed(&other, lowered(OCCLUSION), &table, &none, false);
        assert_eq!(fed.err(), Some(Unfed::Targets));
        // A name the table does not state is refused by that name.
        let other = [VIEW_LIGHTING, LIGHTS, FRAME_RECORD, UNSTATED];
        let (native, table) = exporting(&LIGHTING, &other);
        let fed = feed(&native, lowered(OCCLUSION), &table, &none, false);
        assert_eq!(fed.err(), Some(Unfed::Unlit(UNSTATED)));
        // A pass that bakes a table is fed whatever one target it writes, and only when asked.
        let (bake, table) = exporting(&[(0, 15)], &[UNSTATED; 4]);
        let fed =
            crate::rdna_bind::shading::feed_table(&bake, lowered(OCCLUSION), &table, &none, false);
        assert_eq!(fed.err(), Some(Unfed::Unlit(UNSTATED)));
        let (bake, table) = exporting(&[(0, 3)], &[LIGHTS; 4]);
        assert_eq!(
            feed(&bake, lowered(OCCLUSION), &table, &none, false).err(),
            Some(Unfed::Targets)
        );
        // The occlusion's strength is a lighting pass's to read: a lit forward one is refused it,
        // and a lighting pass is refused a place of the record nothing states.
        let (forward, table) = exporting(&[(9, 0), (0, 15), (1, 15)], &names);
        let fed = feed(&forward, lowered(OCCLUSION), &table, &none, false);
        assert_eq!(fed.err(), Some(Unfed::Unread(VIEW_LIGHTING)));
        let (native, table) = exporting(&LIGHTING, &names);
        let fed = feed(&native, lowered("cb0_[4].x"), &table, &none, false);
        assert_eq!(fed.err(), Some(Unfed::Unread(VIEW_LIGHTING)));
    }

    /// A compute program that reads constants and adds to a buffer of bins, and writes a
    /// texture: its three bindings named `names`, in that order.
    fn computing(names: [u32; 3]) -> (Native, Sgd5Table, Lowered) {
        use crate::rdna::{Loc, Program, Resource, ResourceKind};
        use crate::rdna_bind::{Class, Record};
        use or_io::gta5::shaders::sgd5::Sgd5Resource;
        const WGSL: &str = "@group(0) @binding(0) var<uniform> cb0_: array<vec4<u32>, 15>;
@group(0) @binding(1) var<storage, read_write> buf0_: array<atomic<u32>>;
@group(0) @binding(2) var target0_: texture_storage_2d<rgba16float, write>;
@compute @workgroup_size(16, 16, 1) fn main(@builtin(local_invocation_id) thread: vec3<u32>) {
    atomicAdd(&buf0_[thread.x], cb0_[2].x);
    textureStore(target0_, vec2<i32>(thread.xy), vec4<f32>(1.0));
}";
        // The constants, an unordered buffer and an unordered texture, by their codes.
        let shapes = [
            (Class::Cbv, 0x30, ResourceKind::ConstantBuffer { rows: 15 }),
            (Class::Uav, 0x14, ResourceKind::Buffer { stride: None }),
            (
                Class::Uav,
                0x1C,
                ResourceKind::StorageTexture {
                    dim: 1,
                    format: naga::StorageFormat::Rgba16Float,
                },
            ),
        ];
        let (mut records, mut named, mut resources) = (Vec::new(), Vec::new(), Vec::new());
        for (at, (class, code, kind)) in (0u32..).zip(shapes) {
            records.push(Record {
                class,
                register: at,
                root: 5,
                offset: 0x20 * at,
                dwords: 4,
                stride: 4,
            });
            named.push(Sgd5Resource {
                code,
                flags: 0,
                slot: at as u16,
                members: 0,
                buffer_size: 240,
                name_hash: names[at as usize],
                semantic_hash: names[at as usize],
            });
            resources.push(Resource {
                kind,
                at: Some(Loc {
                    root: 5,
                    path: Vec::new(),
                    offset: 0x20 * at,
                    index: None,
                }),
                words: None,
                group: 0,
                binding: at,
                count: None,
                written: at > 0,
            });
        }
        let native = Native {
            program: Program {
                kind: crate::dxil::ShaderKind::Compute,
                slot: 11,
                words: Vec::new(),
                wave32: false,
                inputs: Vec::new(),
                vertex_inputs: Vec::new(),
                position_read: 0,
                front_face: false,
                launch: None,
            },
            records,
            inputs: Vec::new(),
            outputs: Vec::new(),
        };
        let table = Sgd5Table {
            resources: named,
            ..Sgd5Table::default()
        };
        let lowered = Lowered {
            module: naga::front::wgsl::parse_str(WGSL).expect("the WGSL parses"),
            resources,
            approximations: Default::default(),
            half_slots: Default::default(),
            subgroups: false,
            intersections: Vec::new(),
            region: None,
        };
        (native, table, lowered)
    }

    #[test]
    fn a_compute_program_is_fed_what_the_frame_keeps_and_one_of_an_unstated_name_is_not() {
        let (native, table, lowered) = computing([METER_CONSTANTS, BINS, MEANS]);
        // A compute program is a step of the frame whether or not a caller says it bakes.
        let stage =
            feed(&native, lowered, &table, &table, false).expect("a compute program is fed");
        let feeds: Vec<Feed> = (stage.feeds.iter()).map(|fed| fed.feed.clone()).collect();
        let kept = |hash| Feed::Frame(Frame::Kept(hash));
        assert_eq!(feeds, [kept(METER_CONSTANTS), kept(BINS), kept(MEANS)]);
        // Its bindings stay in the first group, and the texture is still one it writes.
        assert!(stage.feeds.iter().all(|fed| fed.group == 0));
        let text = crate::rdna_bind::shading::wgsl(&stage.module).expect("the stage is valid");
        assert!(
            text.contains("texture_storage_2d<rgba16float,write>"),
            "{text}"
        );
        assert!(text.contains("@compute"), "{text}");
        // A texture it writes under a name nothing states is refused by that name.
        let (native, table, lowered) = computing([METER_CONSTANTS, BINS, UNSTATED]);
        let fed = feed(&native, lowered, &table, &table, false);
        assert_eq!(fed.err(), Some(Unfed::Unlit(UNSTATED)));
        // The frame without its surfaces' colours is at rest: the meter's constants state none.
        assert_eq!(rest_of(0xE714_702C), Some(Rest::Noughts));
        // The frame's scale is the frame's to state: a lighting pass and the tone's read it.
        assert_eq!(
            rest_of(FRAME_SCALE),
            Some(Rest::Frame(Frame::Kept(FRAME_SCALE)))
        );
        assert_eq!(rest_of(OUTPUT), Some(Rest::Bytes(vec![0; OUTPUT_BYTES])));
    }

    #[test]
    fn the_shadow_s_resolve_is_fed_what_the_frame_keeps_and_its_march_a_blank_texture() {
        use crate::rdna::{Index, Loc};
        let kept = [
            CASCADES,
            SHADOW_VIEW,
            SHADOW_TILES,
            SUN_TILES,
            SHADOW_MAP,
            SHADOW_NOISE,
            SUN_ROOTS,
            SUN_TINT,
        ];
        for name in kept {
            assert_eq!(rest_of(name), Some(Rest::Frame(Frame::Kept(name))));
        }
        // No translucent caster stands before any pixel, and the first bucket's tiles are resolved.
        assert_eq!(rest_of(0x7FF6_261C), Some(Rest::White));
        for rest in [0x00AF_7035, 0x5D60_8F34, 0xE108_D4E3] {
            assert_eq!(rest_of(rest), Some(Rest::Noughts));
        }
        // The march's texture: one entry of the heap, by the number the lights' buffer states.
        let (native, table, _) = computing([LIGHTS, BINS, MEANS]);
        let marched = |root: u8, offset: u32, buffer: u32| Resource {
            kind: ResourceKind::Texture {
                dim: 1,
                compared: false,
            },
            at: Some(Loc {
                root,
                path: Vec::new(),
                offset: 0,
                index: Some(Index {
                    source: IndexSource::Data {
                        buffer: Box::new(Loc {
                            root: 5,
                            path: Vec::new(),
                            offset: buffer,
                            index: None,
                        }),
                        offset,
                        plus: None,
                    },
                    shift: 5,
                }),
            }),
            words: None,
            group: 0,
            binding: 9,
            count: None,
            written: false,
        };
        let fed =
            |resource: Resource| picked(&resource, ShaderKind::Compute, &native.records, &table);
        assert_eq!(fed(marched(6, MARCHED, 0)), Some(Feed::Zero(None)));
        // No other table than the heap, no other dword, no other buffer than the lights'.
        assert_eq!(fed(marched(7, MARCHED, 0)), None);
        assert_eq!(fed(marched(6, MARCHED + 4, 0)), None);
        assert_eq!(fed(marched(6, MARCHED, 0x20)), None);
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
    }

    #[test]
    fn every_binding_of_the_standard_program_is_stated_and_no_other_name_is() {
        for name in NAMES {
            assert!(rest_of(name).is_some(), "0x{name:08X} is not stated");
        }
        // The names the other kinds' programs add: the fifth target, the gloss under a coat,
        // and skin's tables, at nought.
        assert_eq!(rest_of(0x26AC_6217), Some(Rest::Frame(Frame::Target(5))));
        assert_eq!(
            rest_of(0xFC3B_DE55),
            Some(Rest::Frame(Frame::AroundGlossUnder))
        );
        for skin in [0x124C_2194, 0x3B31_6B01, 0x8311_FF80] {
            assert_eq!(rest_of(skin), Some(Rest::Noughts));
        }
        for skin in [0x7216_1051, 0x880B_9F1C, 0xCE94_CDE4] {
            assert_eq!(rest_of(skin), Some(Rest::Noughts));
        }
        // A name no table states is refused by that name.
        assert_eq!(rest_of(UNSTATED), None);
        assert_eq!(
            at_rest(Feed::Zero(Some(UNSTATED))),
            Err(Unfed::Unlit(UNSTATED))
        );
        // A binding with no name of the game's stays what it was.
        assert_eq!(at_rest(Feed::Sampler), Ok(Feed::Sampler));
        assert_eq!(at_rest(Feed::Zero(None)), Ok(Feed::Zero(None)));
    }

    #[test]
    fn the_directional_light_is_on_and_the_frame_fills_what_it_holds() {
        let frame = |hash| at_rest(Feed::Zero(Some(hash)));
        // The lights' buffer, the view's and the occlusion's target are the frame's to keep.
        for kept in [LIGHTS, VIEW, CONES] {
            assert_eq!(frame(kept), Ok(Feed::Frame(Frame::Kept(kept))));
        }
        assert_eq!(frame(0xFE00_AECB), Ok(Feed::Frame(Frame::Target(0))));
        assert_eq!(frame(0x819F_BAEC), Ok(Feed::Frame(Frame::Target(3))));
        assert_eq!(frame(0x0CDE_1598), frame(0x4CE9_4B63));
        assert_eq!(frame(0xB95E_05A2), Ok(Feed::Frame(Frame::NoLights)));
        assert_eq!(frame(0x8128_44E6), Ok(Feed::Frame(Frame::AroundMatte)));
        assert_eq!(frame(0x28F6_C2DF), Ok(Feed::Frame(Frame::AroundGloss)));
        assert_eq!(frame(0xA96F_368C), Ok(Feed::Frame(Frame::DirectionalLight)));
        // A deferred pass's record of the view's lighting gives way to the frame's.
        assert_eq!(
            at_rest(crate::rdna_bind::trees::view_at_rest()),
            Ok(Feed::Frame(Frame::ViewLighting))
        );
        assert_eq!(frame(SUN_TILES), Ok(Feed::Frame(Frame::Kept(SUN_TILES))));
        assert!(INTEGERS.iter().all(|name| NAMES.contains(name)));
        assert!(AT_REST
            .iter()
            .all(|name| rest_of(*name) == Some(Rest::Noughts)));
    }

    /// A pixel stage that binds the colour target and runs a program of its own.
    const GUARDED: &str = "@group(1) @binding(8) var colour: texture_2d<f32>;
fn main_body() {}
@fragment fn main(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    main_body();
    return vec4<f32>(1.0);
}";

    #[test]
    fn each_kind_is_lit_once_and_a_kind_with_no_program_by_the_standard_one() {
        let drawn = [0, 1, 4];
        assert_eq!(Lights::of(1, &drawn), Lights::Only(1));
        let standard = Lights::of(0, &drawn);
        assert_eq!(standard, Lights::AllBut(vec![1, 4]));
        // Hair has no program here, and skin's is not drawn: both are the standard one's.
        assert!(standard.lights(0) && standard.lights(6) && standard.lights(29));
        assert!(!standard.lights(1) && !standard.lights(4));
        for kind in 0..32 {
            let lit = (drawn.iter()).filter(|pass| Lights::of(**pass, &drawn).lights(kind));
            assert_eq!(lit.count(), 1, "kind {kind}");
        }
    }

    #[test]
    fn the_guard_discards_a_pixel_of_another_kind_before_the_program_runs() {
        use crate::rdna_bind::shading::{wgsl, Fed};
        let parsed = || naga::front::wgsl::parse_str(GUARDED).expect("the WGSL parses");
        let feeds = [Fed {
            group: 1,
            binding: 8,
            feed: Feed::Frame(Frame::Target(0)),
            header: None,
        }];
        let mut only = parsed();
        guard(&mut only, &feeds, &Lights::Only(5)).expect("the stage is guarded");
        let text = wgsl(&only).expect("the guarded stage is valid");
        let (discard, program) = (text.find("discard"), text.rfind("main_body()"));
        assert!(discard.is_some() && discard < program, "{text}");
        assert!(
            text.contains("textureLoad(colour") && text.contains("& 31u"),
            "{text}"
        );
        assert!(text.contains("!= 5u"), "{text}");
        // The standard pass leaves the kinds that have a program of their own.
        let mut standard = parsed();
        guard(&mut standard, &feeds, &Lights::AllBut(vec![1, 4])).expect("guarded");
        let text = wgsl(&standard).expect("the guarded stage is valid");
        assert!(text.contains("== 1u") && text.contains("== 4u"), "{text}");
        assert!(text.contains("||") && text.contains("discard"), "{text}");
        // Alone, it lights every pixel and nothing is added.
        let mut alone = parsed();
        guard(&mut alone, &feeds, &Lights::AllBut(Vec::new())).expect("guarded");
        assert!(!wgsl(&alone).expect("valid").contains("discard"));
        // A stage that binds no colour target has no kind to tell.
        assert!(guard(&mut parsed(), &[], &Lights::Only(5)).is_err());
    }
}
