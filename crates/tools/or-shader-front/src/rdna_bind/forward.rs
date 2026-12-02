//! A forward pass of a GTA VI model: a pixel program that colours or lights a surface itself and
//! is blended over the lit frame, and what the game leaves in the bindings only it fills while
//! the systems that write them are off.

use or_io::gta5::shaders::sgd5::Sgd5Table;

use super::forward_frame::{frame_of, Frame, VIEW_LIGHTING};
use super::shading::{Fed, Feed, Unfed};
use super::{join, numbered, Class, Join, Place, Record};
use crate::dxil::ShaderKind;
use crate::rdna::{Index, IndexSource, Resource, ResourceKind};

/// The colour targets a forward pixel program exports, by what they hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forward {
    /// One colour, already multiplied by its alpha, laid over what is behind it.
    Emissive,
    /// A light the surface adds and a colour what is behind it is multiplied by, in two targets.
    Lit,
}

/// A factor of a blend, as an effect's blend record numbers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Factor {
    Zero,
    One,
    OneMinusSourceAlpha,
    /// The second colour the pixel program exports (its target 1), blended with the first.
    SecondColour,
    /// That second colour's alpha.
    SecondAlpha,
}

/// The faces of a surface a forward pass draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Faces {
    /// Those whose corners run counter-clockwise on the screen: the engine's own rasterizer.
    Front,
    /// The others: a pass that draws a glass's inside before its outside.
    Back,
}

/// How a forward pass's colour is laid over the frame.
// The colour's source and destination factors, the alpha's, each summed, and the channels
// written, a bit each from red.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blend {
    pub colour: [Factor; 2],
    pub alpha: [Factor; 2],
    pub writes: u8,
    pub faces: Faces,
}

/// The engine's own state for a lit forward pass that states no blend of its own.
// The light the surface adds (target 0) plus the frame times what the surface lets through
// (target 1), every channel written, back faces culled; depth tested and not written.
const ENGINE_LIT: Blend = Blend {
    colour: [Factor::One, Factor::SecondColour],
    alpha: [Factor::One, Factor::SecondAlpha],
    writes: 0b1111,
    faces: Faces::Front,
};

/// The techniques whose lit passes the engine draws with [`ENGINE_LIT`], by name: the view's
/// alpha list (a technique of the plain draw group), and the mirror's forward list.
// Each of the alpha passes' own lists (`alphaPrepass`, `alphaTransmission`, `alphaOit`, their
// spatter and fire forms) and `fire_` set states of their own, which are not read.
const LIT_TECHNIQUES: [&str; 4] = [
    "drawmeshlets",
    "drawskinnedmeshlets",
    "forwardmirror_drawmeshlets",
    "forwardmirror_drawskinnedmeshlets",
];

/// The suffix of a lit pixel program's name that draws the back faces of its surface first.
const BACK_FACES: &str = "_BackFace";

/// `blend` for a pass whose pixel program is named `program`: one named for back faces draws those.
// As the pass's own rasterizer record states: `standard_glass`'s first pass culls the front.
pub fn faces_of(blend: Blend, program: &str) -> Blend {
    match program.ends_with(BACK_FACES) {
        true => Blend {
            faces: Faces::Back,
            ..blend
        },
        false => blend,
    }
}

/// A target written whole, and the first export target that is no colour target.
const WHOLE: u8 = 0xF;
const COLOUR_TARGETS: u8 = 8;

/// The forward pass `exports` are, where they are one: a colour target written whole, or two.
pub fn forward_of(exports: &[(u8, u8)]) -> Option<Forward> {
    let mut colour: Vec<(u8, u8)> = (exports.iter().copied())
        .filter(|(target, _)| *target < COLOUR_TARGETS)
        .collect();
    colour.sort_unstable();
    colour.dedup();
    match colour.as_slice() {
        [(0, WHOLE)] => Some(Forward::Emissive),
        [(0, WHOLE), (1, WHOLE)] => Some(Forward::Lit),
        _ => None,
    }
}

impl Forward {
    /// The blend its pass draws with in the view's own list of forward surfaces.
    // The one colour target is laid on by the blend record `standard_emissive`'s pass names:
    // ONE and ONE less the source's alpha on the colour, ZERO and ONE on the alpha, red, green and
    // blue written. A lit pass names no blend record: it draws with the engine's own state.
    pub fn blend(self) -> Result<Blend, Unfed> {
        self.blend_in(LIT_TECHNIQUES[0])
    }

    /// The blend of its pass in the technique `technique`; `Err` where that list's state is not read.
    pub fn blend_in(self, technique: &str) -> Result<Blend, Unfed> {
        match self {
            Self::Emissive => Ok(Blend {
                colour: [Factor::One, Factor::OneMinusSourceAlpha],
                alpha: [Factor::Zero, Factor::One],
                writes: 0b0111,
                faces: Faces::Front,
            }),
            Self::Lit if LIT_TECHNIQUES.contains(&technique) => Ok(ENGINE_LIT),
            Self::Lit => Err(Unfed::Blend),
        }
    }
}

/// The draw's fade record: the entity's fade at byte 0, four weights of a two by two stipple from
/// byte 16, and a pixel whose weight is under one is discarded; the rest at nought switches the
/// alpha system's depth test and the water's clip off.
// A lit program takes the light it adds and the colour it lets through towards nothing and towards
// one by the fade: at nought a lit surface is not there. Deferred cutout pixel stages also
// multiply alpha by byte 0 before testing it, so at nought every pixel is discarded. The engine
// sets it to one for a draw that is not fading.
pub(super) const FADE: u32 = 0xE688_861E;
/// The fade of an entity drawn whole, and the stipple's four weights.
const FADE_WHOLE: f32 = 1.0;

/// The draw's fade record as the game leaves it for a draw that is not fading: entity fade 1.0 at
/// byte 0 and four stipple weights of 1.0 at bytes 16..32.
pub(super) fn fade_at_rest() -> Vec<u8> {
    let mut bytes = floats_at(128, 16, &[FADE_WHOLE; 4]);
    bytes[..4].copy_from_slice(&FADE_WHOLE.to_le_bytes());
    bytes
}
/// The frame's scale, 16 bytes: what multiplies the colour a pass exports (+4), what it samples
/// of light the frame's size (+0) and the probe's light (+8). One where nothing pre-exposes.
pub(super) const FRAME_SCALE: u32 = 0xDAAF_2AC8;

/// The frame's scale at rest: 1.0 in the first three floats, matching `frame_light`.
pub(super) fn frame_scale_at_rest() -> Vec<u8> {
    floats_at(16, 0, &[1.0; 3])
}

/// `g_TransmittanceVolume`, the fog's transmittance, which multiplies the colour.
const TRANSMITTANCE: u32 = 0xBFBD_3BEC;
/// The screen layer's transmittance, which stands in for the fog's where that layer is entered.
const LAYER_TRANSMITTANCE: u32 = 0x8395_00C2;
/// The pools of an entity's records a forward or deferred emissive program multiplies its colour
/// by: a light's intensity, colour and two maps (24 bytes a record), and a scale in the high half
/// of +12 (32).
pub(super) const LIGHT_RECORDS: u32 = 0x7543_300E;
const ENTITY_RECORDS: u32 = 0x598E_AD6B;

/// The first record of the pool `0x7543300E` (24 bytes), which a draw whose record is noughts picks.
// The game makes it at start-up, before any entity takes a record of the pool.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightRecord {
    /// What the emissive colour is multiplied by; with its sign bit set the maps are passed over.
    pub intensity: f32,
    /// Red, green, blue and a fourth byte, each over 255, multiplying the colour.
    pub colour: [u8; 4],
    /// The place both maps are sampled at.
    pub at: [f32; 2],
    /// The heap entries of two maps: the first's colour times the second's first channel.
    pub maps: [u32; 2],
}

impl LightRecord {
    /// The record the game makes: one intensity, white, both maps the heap's first entry.
    pub const AT_REST: Self = Self {
        intensity: 1.0,
        colour: [0xFF; 4],
        at: [0.0, -1.0],
        maps: [0, 0],
    };

    pub fn bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(24);
        bytes.extend(self.intensity.to_le_bytes());
        bytes.extend(self.colour);
        self.at.iter().for_each(|at| bytes.extend(at.to_le_bytes()));
        self.maps
            .iter()
            .for_each(|map| bytes.extend(map.to_le_bytes()));
        bytes
    }
}

/// The first record of the pool `0x598EAD6B` (32 bytes), which a draw whose record is noughts picks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntityRecord {
    pub head: u32,
    /// Bit 2 asks for the light taken to grey, 0x8004 for the last fade by the water.
    pub flags: u32,
    /// A word no forward program reads.
    pub third: u32,
    /// Its high half over 65,535 scales the emissive colour.
    pub scales: u32,
    pub rest: [u32; 4],
}

impl EntityRecord {
    /// The record the game makes: no flag, the emissive colour at its whole.
    pub const AT_REST: Self = Self {
        head: 0,
        flags: 0,
        third: 0xFFFF_FF00,
        scales: 0xFFFF_0000,
        rest: [0; 4],
    };

    pub fn bytes(&self) -> Vec<u8> {
        let words = [[self.head, self.flags, self.third, self.scales], self.rest];
        words
            .iter()
            .flatten()
            .flat_map(|w| w.to_le_bytes())
            .collect()
    }
}

/// `g_AmbientCube`: 32 records of 12 bytes, of which a lit program reads one scalar, the x of the
/// eighth (+0x54), that multiplies the directional light.
const AMBIENT_CUBE: u32 = 0xBD93_BF83;
const AMBIENT_CUBE_BYTES: usize = 32 * 12;
/// The air's transmittance by height, a row of texels that multiplies the directional light.
const TRANSMITTANCE_ROW: u32 = 0x136D_4AF8;
// The directional light the frame hands a lit stage is the editor's whole sun, the air's
// transmittance at the model among it: so the cube's scalar is one and the row is white. The
// clouds' shadow `0xC6F8AAEE` stays noughts, a depth of nought through the clouds: what the
// program takes of it is then `saturate(1 + [+0x248])` of the view's record, which carries the
// editor's share.
// The probes' cell words `0xC44BE1D8` and records `0x669A6134` stay noughts: a cell's word of
// nought names the probe of the atlas's first tile, in no room, and the records are read only by
// the block of light from all around, which the second of the two probe levels the frame states
// keeps the pixel from. The visibility `0x856ACFEF` and the light the frame fills.
// The cascades' map `0x78262FB4` stays noughts too: a depth of nought is the game's own texel for
// it while its shadows are off, and every cascade [`CascadeRecord::AT_REST`] states compares in
// front of it.

/// The cascade shadows' constant buffer, 656 bytes.
const CASCADES: u32 = 0xA6D7_79F9;
const CASCADE_BYTES: usize = 656;
/// The frame record, 2,048 bytes.
const FRAME_RECORD: u32 = 0x6E87_25E4;
const FRAME_RECORD_BYTES: usize = 2048;
/// The frame record's scale of the roughness a surface's normal adds over a pixel, plus one: the
/// game's own setting at start-up.
const FRAME_NORMAL_ROUGHNESS: (usize, f32) = (0x620, 0.5);

/// The cascades' buffer for a sun whose map holds nothing nearer to it than any surface: every
/// tap a cascade compares is lit, so a lit surface takes the whole directional light.
// The one tile of the editor's own shadow is not handed to a forward pass: where the program
// places a pixel in a cascade (rows +0x0..+0x2F, then a scale and an offset a cascade) is read,
// what world place it starts from is not.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CascadeRecord {
    /// How many cascades the sun casts into (+0x3C), as a float; nought passes the whole
    /// directional light over.
    pub count: f32,
    /// The depth each of the four cascades compares at, before its scale (+0xD8, 16 bytes apart).
    pub depths: [f32; 4],
    /// What the slope bias is divided by (+0x150).
    pub slope_divisor: f32,
    /// A texel of the map across and down, the four taps' spacing (+0x158, +0x15C).
    pub texel: [f32; 2],
}

impl CascadeRecord {
    /// One cascade, every place of each at a depth of -1, under the map's nought: a compared
    /// tap passes where its depth is no greater than the map's.
    pub const AT_REST: Self = Self {
        count: 1.0,
        depths: [-1.0; 4],
        slope_divisor: 1.0,
        texel: [1.0, 1.0],
    };

    pub fn bytes(&self) -> Vec<u8> {
        let mut bytes = floats_at(CASCADE_BYTES, 0x3C, &[self.count]);
        for (cascade, depth) in self.depths.iter().enumerate() {
            let at = 0xD8 + 16 * cascade;
            bytes[at..at + 4].copy_from_slice(&depth.to_le_bytes());
        }
        let tail = [self.slope_divisor, 0.0, self.texel[0], self.texel[1]];
        for (i, float) in tail.iter().enumerate() {
            bytes[0x150 + 4 * i..0x154 + 4 * i].copy_from_slice(&float.to_le_bytes());
        }
        bytes
    }
}

/// What the game leaves in a binding only it fills, while the system that writes it is off.
#[derive(Debug, Clone, PartialEq)]
enum Rest {
    /// Bytes, the rest noughts.
    Bytes(Vec<u8>),
    /// The game's one white texel.
    White,
    /// What the renderer fills from the frame it lights.
    Frame(Frame),
}

/// Noughts of `len` bytes with `floats` from byte `at`.
pub(super) fn floats_at(len: usize, at: usize, floats: &[f32]) -> Vec<u8> {
    let mut bytes = vec![0; len];
    for (i, float) in floats.iter().enumerate() {
        bytes[at + 4 * i..at + 4 * i + 4].copy_from_slice(&float.to_le_bytes());
    }
    bytes
}

/// What the game leaves in the binding named `hash` of a `forward` program where noughts are not it.
// The emissive program reads of the view's lighting record and the frame record only the fog's
// lookup and the frame's size, count and flags, whose noughts pass the fog and the water's clip
// over; the lit program lights by them.
fn rest_of(forward: Forward, hash: u32) -> Option<Rest> {
    let lit = forward == Forward::Lit;
    match hash {
        FADE => Some(Rest::Bytes(fade_at_rest())),
        FRAME_SCALE => Some(Rest::Bytes(frame_scale_at_rest())),
        TRANSMITTANCE | LAYER_TRANSMITTANCE => Some(Rest::White),
        LIGHT_RECORDS => Some(Rest::Bytes(LightRecord::AT_REST.bytes())),
        ENTITY_RECORDS => Some(Rest::Bytes(EntityRecord::AT_REST.bytes())),
        AMBIENT_CUBE if lit => Some(Rest::Bytes(floats_at(AMBIENT_CUBE_BYTES, 0x54, &[1.0]))),
        TRANSMITTANCE_ROW if lit => Some(Rest::White),
        CASCADES if lit => Some(Rest::Bytes(CascadeRecord::AT_REST.bytes())),
        FRAME_RECORD if lit => {
            let (at, scale) = FRAME_NORMAL_ROUGHNESS;
            Some(Rest::Bytes(floats_at(FRAME_RECORD_BYTES, at, &[scale])))
        }
        _ if lit => frame_of(hash).map(Rest::Frame),
        _ => None,
    }
}

/// `feed`, one binding of a `forward` stage, as the game leaves it at rest: a binding only the
/// game fills whose noughts are its rest stays noughts. `Err` names one it is not given.
pub(super) fn at_rest(forward: Forward, feed: Feed) -> Result<Feed, Unfed> {
    let Feed::Zero(Some(hash)) = feed else {
        return Ok(feed);
    };
    match rest_of(forward, hash) {
        Some(Rest::Bytes(bytes)) => Ok(Feed::Stated(bytes)),
        Some(Rest::White) => Ok(Feed::White),
        Some(Rest::Frame(frame)) => Ok(Feed::Frame(frame)),
        None => Ok(feed),
    }
}

/// The places of the view's lighting record a lit stage may read, by byte, half open: those the
/// frame states, and those the stated record keeps a stage from reaching.
// Stated: the way to the light (+0xF8 is loaded with it and not used), the roughness modifiers,
// the haze, the disc, the fog's lookup, the clouds' share, the alpha fade, the probes' jitter,
// grid and first level, the level count, the glass's remap, the ambient map's place and the
// reflection's scale, and the probes' atlas, number, tile and cells. Not reached: +0x0 and
// +0xDC..+0xEB in the local lights' loop (no light).
// +0x204 is a radius a glass pane fades a mask of the screen within; the frame leaves it and the
// mask at nought, and the pane then takes neither. ⚠ At one the fade divides by nought.
const VIEW_LIGHTING_READ: [(u32, u32); 18] = [
    (0x0, 0x10),
    (0xDC, 0xFC),
    (0x108, 0x120),
    (0x204, 0x208),
    (0x230, 0x238),
    (0x240, 0x258),
    (0x3DC, 0x3E4),
    (0x3E8, 0x3EC),
    (0x400, 0x408),
    (0x408, 0x410),
    (0x4B0, 0x4C0),
    (0x50C, 0x510),
    (0x550, 0x558),
    (0x568, 0x56C),
    (0x588, 0x594),
    (0x72C, 0x730),
    (0x750, 0x760),
    (0x7CC, 0x7DC),
];

/// The byte a place `reads` gives of a constant buffer stands for: a row of four dwords and a
/// dword of it, or a dword; `None` for a place a computed index picks.
fn byte_of(place: &str) -> Option<u32> {
    let numbers: Vec<u32> = place
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    match numbers.as_slice() {
        [row, dword] => Some(row * 16 + dword * 4),
        [dword] => Some(dword * 4),
        _ => None,
    }
}

/// Why a lit stage `module` is refused for a place of the view's lighting record it reads at a
/// stated index that the frame neither states nor keeps it from reaching.
// ponytail: the constant-buffer form alone; the record's twin read by address starts after a
// header, and its stated places are not checked. Check them when a stage reads one.
// `more` holds additional ranges a stage of another kind may read: a lighting pass's.
pub(super) fn unestablished(
    module: &naga::Module,
    feeds: &[Fed],
    more: &[(u32, u32)],
) -> Option<Unfed> {
    let read = super::shading::reads(module);
    let viewed = (feeds.iter())
        .filter(|fed| fed.feed == Feed::Frame(Frame::ViewLighting) && fed.header.is_none());
    let allowed = |byte: u32| {
        (VIEW_LIGHTING_READ.iter().chain(more)).any(|(from, to)| (*from..*to).contains(&byte))
    };
    for fed in viewed {
        let places = read.get(&(fed.group, fed.binding)).into_iter().flatten();
        let unread: Vec<String> = (places.filter_map(|place| byte_of(place)))
            .filter(|byte| !allowed(*byte))
            .map(|byte| format!("+{byte:#X}"))
            .collect();
        if !unread.is_empty() {
            tracing::info!(
                places = unread.join(" "),
                "a lit stage reads places of the view's lighting record nothing states"
            );
            return Some(Unfed::Unread(VIEW_LIGHTING));
        }
    }
    None
}

/// The dword of the view's lighting record that numbers the heap entry of the probes' light.
// Sampled only in the second probe block, the reflection's, at the place the record's tile and
// atlas fields give: the frame fills it as it fills the record.
const PROBE_TEXTURE: u32 = 0x568;
/// The image instruction's dimension field of a plain two-dimensional texture.
const DIM_2D: u8 = 1;
/// A number shifted by this reaches its heap entry.
const ENTRY_SHIFT: u8 = 5;

/// What fills the texture `resource` a lit `kind` program picks from the heap, the table two
/// past the draw's dwords, by a number of the view's lighting record; `None` for any other pick.
pub(super) fn picked(
    resource: &Resource,
    kind: ShaderKind,
    records: &[Record],
    table: &Sgd5Table,
) -> Option<Feed> {
    let (ResourceKind::Texture { dim: DIM_2D, .. }, None) = (&resource.kind, resource.count) else {
        return None;
    };
    let at = resource.at.as_ref()?;
    let draw = records.iter().find(|r| r.class == Class::RootConstants)?;
    let heap = match numbered(Place::Words { root: at.root }, kind) {
        Place::Words { root } => root,
        _ => at.root,
    };
    if !at.path.is_empty() || heap != draw.root.wrapping_add(2) {
        return None;
    }
    let Some(Index {
        source:
            IndexSource::Data {
                buffer,
                offset: PROBE_TEXTURE,
                plus: None,
            },
        shift: ENTRY_SHIFT,
    }) = &at.index
    else {
        return None;
    };
    if !buffer.path.is_empty() || buffer.index.is_some() {
        return None;
    }
    let place = Place::Table {
        root: buffer.root,
        offset: buffer.offset,
    };
    match join(numbered(place, kind), records, table) {
        Join::Named { named, .. } if named.name_hash == VIEW_LIGHTING => {
            Some(Feed::Frame(Frame::ProbeRadiance))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_pool_s_first_record_is_what_the_game_makes_at_its_offsets() {
        let word = |bytes: &[u8], at: usize| {
            u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
        };
        let light = LightRecord::AT_REST.bytes();
        assert_eq!(light.len(), 24);
        assert_eq!(word(&light, 0), 1.0f32.to_bits(), "the intensity at +0");
        assert_eq!(word(&light, 4), 0xFFFF_FFFF, "white at +4");
        assert_eq!(word(&light, 8), 0.0f32.to_bits());
        assert_eq!(word(&light, 12), (-1.0f32).to_bits(), "the place at +8");
        assert_eq!(
            [word(&light, 16), word(&light, 20)],
            [0, 0],
            "the maps at +16"
        );
        let entity = EntityRecord::AT_REST.bytes();
        assert_eq!(entity.len(), 32);
        assert_eq!(word(&entity, 4), 0, "no flag at +4");
        assert_eq!(word(&entity, 8), 0xFFFF_FF00);
        assert_eq!(
            word(&entity, 12) >> 16,
            0xFFFF,
            "the emissive scale whole at +12"
        );
        assert!(entity[16..].iter().all(|b| *b == 0));
    }

    #[test]
    fn fade_at_rest_states_whole_entity_fade_and_four_stipple_weights() {
        let fade = fade_at_rest();
        assert_eq!(fade.len(), 128);
        let float = |at: usize| f32::from_le_bytes(fade[at..at + 4].try_into().unwrap());
        assert_eq!(float(0), 1.0, "entity fade at +0");
        for i in 0..4 {
            assert_eq!(float(16 + 4 * i), 1.0, "stipple weight {i}");
        }
        assert!(fade[4..16].iter().all(|&b| b == 0));
        assert!(fade[32..].iter().all(|&b| b == 0));
    }
}
