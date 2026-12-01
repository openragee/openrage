//! What GTA V's frame states of a draw, as data a renderer reads: the variables the game sets before each draw of an entity, the technique a draw takes in each step of the frame, and the render states of a step where a pass states none.

use or_io::gta5::shaders::render_state::{self as rs, RenderState};
use or_world::streaming::Level;

/// A variable of a constant buffer the game sets for a draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerDraw {
    pub name: &'static str,
    /// Whether it holds a product with the view, so that a draw of the same entity for another view reads another value.
    pub of_view: bool,
}

const fn of_entity(name: &'static str) -> PerDraw {
    PerDraw {
        name,
        of_view: false,
    }
}

const fn of_view(name: &'static str) -> PerDraw {
    PerDraw {
        name,
        of_view: true,
    }
}

/// The variable that holds an entity's alpha, the scales of the artificial and of the natural ambient light it takes, and the scale of what it emits.
pub const SCALARS: &str = "globalScalars";
/// The variable whose third number says the entity stands in an interior; the others are the frame's.
pub const SCALARS2: &str = "globalScalars2";
/// The variable that holds how much of each pixel of a square of two by two an entity that fades keeps.
pub const FADE: &str = "globalFade";
/// The variable that holds the row of its palette a material is tinted by.
pub const TINT_SELECTOR: &str = "tintPaletteSelector";
/// The variable that holds an entity's scale across and up, and one over each, which a tree's programs take out of its matrix.
pub const ENTITY_SCALE: &str = "_globalEntityScale";
/// The sampler a material's tint palette is bound to.
pub const TINT_PALETTE: &str = "TintPaletteSampler";

/// The variables the game sets for a draw: a constant buffer that holds one is written again for each entity, and one that holds a product with the view for each view the entity is drawn in.
// ⚠ A variable the game sets for a draw that is missing here is drawn with the frame's value for every entity, and nothing fails.
pub const PER_DRAW: &[PerDraw] = &[
    of_entity("gWorld"),
    of_view("gWorldView"),
    of_view("gWorldViewProj"),
    of_entity(SCALARS),
    of_entity(SCALARS2),
    of_entity(FADE),
    of_entity(TINT_SELECTOR),
    of_entity(ENTITY_SCALE),
    of_entity("gBoneMtx"),
    of_entity("matWheelWorld"),
    of_view("matWheelWorldViewProj"),
    of_entity(crate::wind::WIND_VECTOR),
    of_entity(crate::wind::WIND_SPEED_SOFT_CLAMP),
    of_entity(crate::wind::UNDER_WATER_TRANSITION),
    of_entity(crate::wind::PHASE_SHIFT),
];

/// The bit of an archetype's flags that has the game scale the ambient light on its entities at all: without it an entity takes the whole of both.
const SCALES_AMBIENT: u32 = 1 << 29;

/// Whether an archetype of the flags `flags` has its entities' ambient light scaled.
pub const fn scales_ambient(flags: u32) -> bool {
    flags & SCALES_AMBIENT != 0
}

/// The byte of an entity's natural ambient scale that hands both scales over to the time cycle at the entity's place.
pub const ASKS_THE_CYCLE: u8 = 255;

/// What an entity's file states of how it is drawn, as the one word an instance carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityWord {
    /// `ambientOcclusionMultiplier`.
    pub natural: u8,
    /// `artificialAmbientOcclusion`.
    pub artificial: u8,
    /// `tintValue`, held to a byte.
    pub tint: u8,
    /// Whether its archetype has its ambient light scaled.
    pub scales_ambient: bool,
    /// Whether an interior places it.
    pub interior: bool,
}

impl EntityWord {
    /// An entity that states nothing: both bytes whole, the first row of its palette, out of doors.
    pub const UNSTATED: Self = Self {
        natural: u8::MAX,
        artificial: u8::MAX,
        tint: 0,
        scales_ambient: false,
        interior: false,
    };

    pub const fn packed(self) -> u32 {
        (self.natural as u32)
            | (self.artificial as u32) << 8
            | (self.tint as u32) << 16
            | (self.scales_ambient as u32) << 24
            | (self.interior as u32) << 25
    }

    pub const fn of(word: u32) -> Self {
        Self {
            natural: word as u8,
            artificial: (word >> 8) as u8,
            tint: (word >> 16) as u8,
            scales_ambient: word & (1 << 24) != 0,
            interior: word & (1 << 25) != 0,
        }
    }
}

/// What the game sets for a draw of one entity beside its matrices, as the numbers of the variables it sets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawValues {
    /// [`SCALARS`]: the alpha, the artificial and the natural ambient scale, and the emissive scale.
    pub scalars: [f32; 4],
    /// [`FADE`].
    pub fade: [f32; 4],
    /// The third number of [`SCALARS2`]: one in an interior.
    pub interior: f32,
    /// The row of its material's palette it is tinted by, before the palette's height is known.
    pub tint_row: u8,
    /// Whether it fades, and is drawn into the G-buffer by the technique that clips.
    pub fading: bool,
    /// Its alpha, from nought to one: what the first of [`SCALARS`] holds where it is drawn over the lit frame, which blends by it and keeps every pixel.
    pub alpha: f32,
    /// Whether its natural byte hands its ambient scales over to the time cycle, whose rule at a place is not read: both are then left at one.
    pub asks_the_cycle: bool,
}

/// The scales of the artificial and of the natural ambient light an entity takes, and whether its bytes hand them over to the time cycle.
// ⚠ The cycle's own scale at a place is the game's code and no file's: an entity that asks for it is drawn at one, as one drawable alone is, and counted.
pub fn ambient_scales(entity: EntityWord) -> ([f32; 2], bool) {
    match (entity.scales_ambient, entity.natural) {
        (false, _) => ([1.0, 1.0], false),
        (true, ASKS_THE_CYCLE) => ([1.0, 1.0], true),
        (true, natural) => (
            [
                f32::from(entity.artificial) / 255.0,
                f32::from(natural) / 255.0,
            ],
            false,
        ),
    }
}

/// How much of each pixel of a square of two by two an entity of the alpha `alpha` keeps, by the pixel's place: `x % 2 + 2 * (y % 2)`. A program discards a pixel whose number is under one.
// The alpha is read in steps of eight: under two steps nothing is kept, then one pixel of the four, then the two of one diagonal, then all but one, and from 26 steps the whole.
pub fn stipple(alpha: u8) -> [f32; 4] {
    let kept: [bool; 4] = match alpha >> 3 {
        0..=1 => [false; 4],
        2..=10 => [true, false, false, false],
        11..=19 => [true, false, false, true],
        20..=25 => [true, true, false, true],
        _ => [true; 4],
    };
    kept.map(|kept| f32::from(u8::from(kept)))
}

/// The share of its pixels an entity of the alpha `alpha` keeps.
pub fn coverage(alpha: u8) -> f32 {
    stipple(alpha).iter().sum::<f32>() / 4.0
}

/// An instance's fade, to 1 either side of nought, as the byte the game counts an alpha in.
pub fn alpha_of(fade: f32) -> u8 {
    (fade.abs().clamp(0.0, 1.0) * 255.0).round() as u8
}

/// What the game sets for a draw of the entity `entity` that is as opaque as `fade` says, to 1 either side of nought.
// ⚠ In the G-buffer the alpha stays whole and the stipple carries the fade; the emissive scale is one, which is what the game sets for a draw of a map's entity.
pub fn draw_values(entity: EntityWord, fade: f32) -> DrawValues {
    let alpha = alpha_of(fade);
    let ([artificial, natural], asks_the_cycle) = ambient_scales(entity);
    DrawValues {
        scalars: [1.0, artificial, natural, 1.0],
        fade: stipple(alpha),
        interior: f32::from(u8::from(entity.interior)),
        tint_row: entity.tint,
        fading: alpha < u8::MAX,
        alpha: f32::from(alpha) / 255.0,
        asks_the_cycle,
    }
}

/// The band past its distance each level fades out over, in metres, by `Level as usize`: what an install's visual settings state under the names `get` reads, and the core's own band where they state none.
pub fn fade_bands(get: &dyn Fn(&str, f32) -> f32) -> [f32; Level::COUNT] {
    let named = [
        (Level::OrphanHd, "lod.fadedist.orphanhd"),
        (Level::Hd, "lod.fadedist.hd"),
        (Level::Lod, "lod.fadedist.lod"),
        (Level::Slod1, "lod.fadedist.slod1"),
        (Level::Slod2, "lod.fadedist.slod2"),
        (Level::Slod3, "lod.fadedist.slod3"),
        (Level::Slod4, "lod.fadedist.slod4"),
    ];
    let mut bands = [or_world::streaming::FADE; Level::COUNT];
    for (level, name) in named {
        let stated = get(name, bands[level as usize]);
        // A band a level cannot fade over is no band: the core's own is kept.
        if stated.is_finite() && stated > 0.0 {
            bands[level as usize] = stated;
        }
    }
    bands
}

/// What [`TINT_SELECTOR`] holds for an entity tinted by the row `row` of a palette of `height` rows: the row as a share of the height, held to the last row, and nought.
pub fn tint_selector(row: u8, height: u32) -> [f32; 2] {
    let height = height.max(1);
    let row = u32::from(row).min(height - 1);
    [row as f32 / height as f32, 0.0]
}

/// What [`ENTITY_SCALE`] holds for an entity whose matrix is `to_world`: its scale across and up, and one over each.
pub fn entity_scale(to_world: &glam::Mat4) -> [f32; 4] {
    let across = to_world.x_axis.truncate().length();
    let up = to_world.z_axis.truncate().length();
    let over = |scale: f32| if scale > 0.0 { 1.0 / scale } else { 1.0 };
    [across, up, over(across), over(up)]
}

/// A step of the frame that draws a world's entities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Step {
    /// The surfaces into the G-buffer.
    GBuffer,
    /// What casts the sun's shadow, into one cascade of its map.
    Cascade,
    /// The decals over the surfaces of the G-buffer, after every one of them.
    Decal,
    /// What blends, over the lit frame, the farthest first.
    Forward,
    /// The water of a map, a river, a pool or a fountain: over the lit frame with the sea, before the fog and the sky.
    Water,
}

/// What a draw's entity says of the technique it takes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct EntityFacts {
    /// Whether the entity is fading in or out, which the game draws by the technique that clips.
    pub fading: bool,
}

/// What a draw's material and the mesh it draws say of the technique it takes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct MaterialFacts {
    /// Whether the mesh is skinned.
    pub skinned: bool,
    /// Whether the effect has the cascade technique that reads a map for its coverage.
    pub casts_by_a_map: bool,
}

/// The draw buckets a shader's file states: where in the frame the game draws it.
pub mod bucket {
    pub const OPAQUE: u8 = 0;
    pub const ALPHA: u8 = 1;
    pub const DECAL: u8 = 2;
    pub const CUTOUT: u8 = 3;
    pub const NO_SPLASH: u8 = 4;
    pub const NO_WATER: u8 = 5;
    pub const WATER: u8 = 6;
    pub const DISPLACEMENT_ALPHA: u8 = 7;
}

/// The step of the camera's view the game draws a material of the draw bucket `bucket` in; `None` for a bucket no step draws yet.
pub fn camera_step(bucket: u8) -> Option<Step> {
    match bucket {
        bucket::OPAQUE | bucket::NO_SPLASH | bucket::NO_WATER | bucket::CUTOUT => {
            Some(Step::GBuffer)
        }
        bucket::DECAL => Some(Step::Decal),
        bucket::ALPHA => Some(Step::Forward),
        bucket::WATER => Some(Step::Water),
        _ => None,
    }
}

/// The technique the game lays a decal over the G-buffer with: its effect's own technique of the G-buffer, and the one that clips for an entity that fades.
fn decal_technique(
    bucket: u8,
    entity: EntityFacts,
    material: MaterialFacts,
) -> Option<&'static str> {
    if bucket != bucket::DECAL {
        return None;
    }
    Some(match (entity.fading, material.skinned) {
        (false, false) => "deferred_draw",
        (false, true) => "deferred_drawskinned",
        (true, false) => "deferredalphaclip_draw",
        (true, true) => "deferredalphaclip_drawskinned",
    })
}

/// The techniques the game draws what blends over the lit frame with, the first an effect has being taken: the one that lights itself, then the plain one, then the one that is not lit.
// ⚠ Unverified: the game has three of the first, for a draw that no light, four lights and eight lights reach, and one of higher quality for each. No note or file states the rule that picks among them, and no light of a model is fed yet, so the one for no light is taken.
pub fn forward_techniques(skinned: bool) -> [&'static str; 3] {
    match skinned {
        false => ["lightweight0_draw", "draw", "unlit_draw"],
        true => [
            "lightweight0_drawskinned",
            "drawskinned",
            "unlit_drawskinned",
        ],
    }
}

/// What [`SCALARS`] and [`FADE`] hold for an entity drawn in [`Step::Forward`], whose scalars in the G-buffer are `scalars` and whose alpha is `alpha`: its alpha in the first, and every pixel kept, since it fades by blending.
pub fn forward_values(scalars: [f32; 4], alpha: f32) -> ([f32; 4], [f32; 4]) {
    let [_, artificial, natural, emissive] = scalars;
    ([alpha, artificial, natural, emissive], [1.0; 4])
}

/// Why a material of the effect `effect` is not drawn by its own programs though a step draws its bucket: they read a picture no pass of the frame makes yet.
// A mirror reads, by the name the rest read the map of the sky by, what its own view of the world shows. A river's foam reads how thick the water lies, which the water's own fog pass leaves.
pub fn unfed_effect(effect: &str) -> Option<&'static str> {
    let effect = effect.to_ascii_lowercase();
    if effect.starts_with("mirror_") {
        return Some("its reflection is of a view of the world no pass draws yet");
    }
    (effect == "water_riverfoam")
        .then_some("it reads what the fog pass of the water leaves, which no pass draws yet")
}

/// The parameter by which a tree's material states the alpha a pixel is cut under.
pub const ALPHA_TEST: &str = "AlphaTest";

/// Why a material of the effect `effect` that cuts a pixel under the alpha `alpha_test` is left out of a Shaded frame in every step: a far tree card that states no alpha to cut under.
// The game cuts such a card by the coverage of a multisampled frame, or by its sub-sampled alpha: a technique that drops every other pixel of a half-covered texel, and a pass after it whose states and targets no file states. A frame with neither draws the whole card, a rectangle over the hill.
pub fn left_out(effect: &str, alpha_test: f32) -> Option<&'static str> {
    let card = effect.to_ascii_lowercase().starts_with("trees_lod");
    (card && alpha_test <= 0.0).then_some(
        "a far tree card that states no alpha to cut under, which the game cuts by coverage or by its sub-sampled alpha",
    )
}

/// The techniques the game draws the water of a map with where no fog pass of the water runs before it, the first an effect has being taken: a river's and a fountain's, then a pool's and shallow water's. An effect has one of the two.
pub const WATER_TECHNIQUES: [&str; 2] = ["alt5_draw", "alt6_draw"];

/// The variables of the buffers the water programs share that a frame of a world gives no value, each with what a program of a map's water reads in its place.
pub const WATER_NOT_FED: &[(&str, &str)] = &[
    (
        "gWorldBaseVS",
        "nought: the place of the game's moving grid",
    ),
    ("ClipPlanes", "nought: no plane cuts a draw"),
];

/// The technique the game draws a material of the draw bucket `bucket` with in `step`; `None` where that step draws no such material.
// ⚠ What blends by a copy of the frame has no technique here, and a frame lists it as not drawn.
pub fn technique(
    step: Step,
    bucket: u8,
    entity: EntityFacts,
    material: MaterialFacts,
) -> Option<&'static str> {
    if step == Step::Decal {
        return decal_technique(bucket, entity, material);
    }
    if step == Step::Forward {
        let [first, ..] = forward_techniques(material.skinned);
        return (bucket == bucket::ALPHA).then_some(first);
    }
    if step == Step::Water {
        return (bucket == bucket::WATER).then_some(WATER_TECHNIQUES[0]);
    }
    let cut = match bucket {
        bucket::OPAQUE | bucket::NO_SPLASH | bucket::NO_WATER => false,
        bucket::CUTOUT => true,
        _ => return None,
    };
    Some(match (step, cut || entity.fading, material.skinned) {
        (Step::GBuffer, false, false) => "deferred_draw",
        (Step::GBuffer, false, true) => "deferred_drawskinned",
        (Step::GBuffer, true, false) => "deferredalphaclip_draw",
        (Step::GBuffer, true, true) => "deferredalphaclip_drawskinned",
        // A fade is no hole in a shadow: the cascade reads a map only for a material whose coverage is cut.
        (Step::Cascade, _, skinned) => match (cut && material.casts_by_a_map, skinned) {
            (false, false) => "wdcascade_draw",
            (false, true) => "wdcascade_drawskinned",
            (true, false) => "shadtexture_wdcascade_draw",
            (true, true) => "shadtexture_wdcascade_drawskinned",
        },
        (Step::Decal | Step::Forward | Step::Water, ..) => return None,
    })
}

/// The technique of [`Step::Cascade`] that reads a map for its coverage, for a mesh that is skinned or is not: an effect that lacks it casts a cut-out material whole.
pub fn cascade_by_a_map(skinned: bool) -> &'static str {
    match skinned {
        false => "shadtexture_wdcascade_draw",
        true => "shadtexture_wdcascade_drawskinned",
    }
}

const fn state(state: u32, value: u32) -> RenderState {
    RenderState { state, value }
}

/// The engine's numbers of a comparison and of a stencil operation.
const GREATER_EQUAL: u32 = 7;
const LESS: u32 = 2;
const ALWAYS: u32 = 8;
const KEEP: u32 = 1;
const REPLACE: u32 = 3;
const CULL_NONE: u32 = 1;

/// The stencil's material of an entity of no kind of its own, which a pass of the G-buffer writes unless it states another.
pub const MATERIAL_DEFAULT: u32 = 0;

/// The render states of a draw in [`Step::GBuffer`] where its pass states none of their block: the engine's own for that step, which no file states.
// ⚠ Not read from the game: the depth and the face are what the frame of one drawable sets by hand (the nearer surface wins or ties on a depth that grows towards the camera, and no face is culled), and the stencil is the feed notes' (every surface writes its material, the default being nought).
pub const GBUFFER_STATES: &[RenderState] = &[
    state(rs::ZENABLE, 1),
    state(rs::ZWRITEENABLE, 1),
    state(rs::ZFUNC, GREATER_EQUAL),
    state(rs::CULLMODE, CULL_NONE),
    state(rs::STENCILENABLE, 1),
    state(rs::STENCILFUNC, ALWAYS),
    state(rs::STENCILFAIL, KEEP),
    state(rs::STENCILZFAIL, KEEP),
    state(rs::STENCILPASS, REPLACE),
    state(rs::STENCILREF, MATERIAL_DEFAULT),
    state(rs::ALPHABLENDENABLE, 0),
];

/// The render states of a draw in [`Step::Cascade`] where its pass states none of their block.
// ⚠ Not read from the game: what the frame of one drawable sets by hand for the map OpenRage's own fit of the cascades lays out, whose depth grows away from the sun.
pub const CASCADE_STATES: &[RenderState] = &[
    state(rs::ZENABLE, 1),
    state(rs::ZWRITEENABLE, 1),
    state(rs::ZFUNC, LESS),
    state(rs::CULLMODE, CULL_NONE),
    state(rs::STENCILENABLE, 0),
];

/// The engine's numbers of a blend's factors, and of the channels of a colour target a pass writes.
const SRC_ALPHA: u32 = 5;
const INV_SRC_ALPHA: u32 = 6;
const RED: u32 = 1;
const GREEN: u32 = 2;
const BLUE: u32 = 4;

/// The render states of a draw in [`Step::Decal`] where its pass states none of their block.
// Which is which. The pack states the blend and the four write masks of every effect made to be a decal (34 of the Legacy install's effects state them for their technique of the G-buffer), so for those the last five rows here are never read. They are read for a material of another effect that a file puts in the decal bucket, and are the feed notes' masks for that bucket: the albedo's colour, nothing of the normal, the two specular numbers, and the colour of the fourth target. The first five are read for every decal but the two whose pass states its depth.
// ⚠ Not read from the game: a decal is tested against the depth the surfaces left and writes none, and leaves the stencil as the surface under it wrote it.
pub const DECAL_STATES: &[RenderState] = &[
    state(rs::ZENABLE, 1),
    state(rs::ZWRITEENABLE, 0),
    state(rs::ZFUNC, GREATER_EQUAL),
    state(rs::CULLMODE, CULL_NONE),
    state(rs::STENCILENABLE, 0),
    state(rs::ALPHABLENDENABLE, 1),
    state(rs::SRCBLEND, SRC_ALPHA),
    state(rs::DESTBLEND, INV_SRC_ALPHA),
    state(rs::COLORWRITEENABLE, RED | GREEN | BLUE),
    state(rs::COLORWRITEENABLE1, 0),
    state(rs::COLORWRITEENABLE2, RED | GREEN),
    state(rs::COLORWRITEENABLE3, RED | GREEN | BLUE),
];

/// The engine's numbers of the factors that leave a blended alpha as what was drawn over what was there.
const ONE: u32 = 2;

/// The render states of a draw in [`Step::Forward`] where its pass states none of their block: 234 of the 245 effects with the technique that lights itself state none.
// ⚠ Not read from the game: what the frame of one drawable sets by hand for what blends. It is tested against the depth the surfaces left and writes none, blends by its alpha, and culls no face.
pub const FORWARD_STATES: &[RenderState] = &[
    state(rs::ZENABLE, 1),
    state(rs::ZWRITEENABLE, 0),
    state(rs::ZFUNC, GREATER_EQUAL),
    state(rs::CULLMODE, CULL_NONE),
    state(rs::STENCILENABLE, 0),
    state(rs::ALPHABLENDENABLE, 1),
    state(rs::SRCBLEND, SRC_ALPHA),
    state(rs::DESTBLEND, INV_SRC_ALPHA),
    state(rs::SEPARATEALPHABLENDENABLE, 1),
    state(rs::SRCBLENDALPHA, ONE),
    state(rs::DESTBLENDALPHA, INV_SRC_ALPHA),
];

/// The engine's number of the comparison that passes where two numbers differ.
const NOT_EQUAL: u32 = 6;

/// The render states of a draw in [`Step::Water`] where its pass states none of their block; every pass of the kind states its blend alone, off.
// ⚠ Not read from the game: what the sea's sheets are drawn with. A surface is drawn where it is nearer than what it covers and writes its depth, so that the fog is laid over the water and not over its bed; and it writes the water's mark in the stencil and is not drawn where the mark stands, so that two levels of one river are not drawn one over the other.
pub const WATER_STATES: &[RenderState] = &[
    state(rs::ZENABLE, 1),
    state(rs::ZWRITEENABLE, 1),
    state(rs::ZFUNC, GREATER_EQUAL),
    state(rs::CULLMODE, CULL_NONE),
    state(rs::STENCILENABLE, 1),
    state(rs::STENCILFUNC, NOT_EQUAL),
    state(rs::STENCILFAIL, KEEP),
    state(rs::STENCILZFAIL, KEEP),
    state(rs::STENCILPASS, REPLACE),
    state(rs::STENCILREF, crate::sea::STENCIL_REFERENCE),
    state(rs::STENCILMASK, crate::sea::STENCIL_READ),
    state(rs::STENCILWRITEMASK, crate::sea::STENCIL_WRITE),
    state(rs::ALPHABLENDENABLE, 0),
];

/// How many times the steepest change of its depth across a texel a caster of [`Step::Cascade`] is held back by, so that a slope does not shade itself.
pub const CASCADE_SLOPE_BIAS: f32 = 3.3;

/// The states of `step` where a pass states none.
pub fn default_states(step: Step) -> &'static [RenderState] {
    match step {
        Step::GBuffer => GBUFFER_STATES,
        Step::Cascade => CASCADE_STATES,
        Step::Decal => DECAL_STATES,
        Step::Forward => FORWARD_STATES,
        Step::Water => WATER_STATES,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draw_takes_the_technique_of_its_bucket_in_each_step() {
        let plain = MaterialFacts::default();
        let skinned = MaterialFacts {
            skinned: true,
            ..plain
        };
        let by_a_map = MaterialFacts {
            casts_by_a_map: true,
            ..plain
        };
        let still = EntityFacts::default();
        let of = |step, bucket, material| technique(step, bucket, still, material);
        for opaque in [bucket::OPAQUE, bucket::NO_SPLASH, bucket::NO_WATER] {
            assert_eq!(of(Step::GBuffer, opaque, plain), Some("deferred_draw"));
            assert_eq!(of(Step::Cascade, opaque, plain), Some("wdcascade_draw"));
            // What is drawn whole casts whole, whatever its effect has.
            assert_eq!(of(Step::Cascade, opaque, by_a_map), Some("wdcascade_draw"));
        }
        assert_eq!(
            of(Step::GBuffer, bucket::OPAQUE, skinned),
            Some("deferred_drawskinned")
        );
        assert_eq!(
            of(Step::GBuffer, bucket::CUTOUT, plain),
            Some("deferredalphaclip_draw")
        );
        assert_eq!(
            of(Step::GBuffer, bucket::CUTOUT, skinned),
            Some("deferredalphaclip_drawskinned")
        );
        // A cut-out material casts by its map where its effect has that technique, and whole where it has not.
        assert_eq!(
            of(Step::Cascade, bucket::CUTOUT, by_a_map),
            Some(cascade_by_a_map(false))
        );
        assert_eq!(
            of(Step::Cascade, bucket::CUTOUT, plain),
            Some("wdcascade_draw")
        );
        let both = MaterialFacts {
            skinned: true,
            casts_by_a_map: true,
        };
        assert_eq!(
            of(Step::Cascade, bucket::CUTOUT, both),
            Some(cascade_by_a_map(true))
        );
        // A fading entity is drawn by the technique that clips, and casts as it did.
        let fading = EntityFacts { fading: true };
        assert_eq!(
            technique(Step::GBuffer, bucket::OPAQUE, fading, plain),
            Some("deferredalphaclip_draw")
        );
        assert_eq!(
            technique(Step::Cascade, bucket::OPAQUE, fading, plain),
            Some("wdcascade_draw")
        );
        // What blends, a decal and water have no technique in either of the two steps.
        let rest = [
            bucket::ALPHA,
            bucket::DECAL,
            bucket::WATER,
            bucket::DISPLACEMENT_ALPHA,
            8,
            255,
        ];
        for other in rest {
            for step in [Step::GBuffer, Step::Cascade] {
                assert_eq!(of(step, other, by_a_map), None, "{other}");
            }
        }
    }

    #[test]
    fn a_decal_is_laid_over_the_gbuffer_by_its_own_technique_with_no_depth_written() {
        let plain = MaterialFacts::default();
        let skinned = MaterialFacts {
            skinned: true,
            ..plain
        };
        let (still, fading) = (EntityFacts::default(), EntityFacts { fading: true });
        let of = |entity, material| technique(Step::Decal, bucket::DECAL, entity, material);
        assert_eq!(of(still, plain), Some("deferred_draw"));
        assert_eq!(of(still, skinned), Some("deferred_drawskinned"));
        assert_eq!(of(fading, plain), Some("deferredalphaclip_draw"));
        assert_eq!(of(fading, skinned), Some("deferredalphaclip_drawskinned"));
        // The step draws decals alone, and a decal is of that step alone.
        for other in (0..=u8::MAX).filter(|bucket| *bucket != bucket::DECAL) {
            assert_eq!(technique(Step::Decal, other, still, plain), None);
            assert_ne!(camera_step(other), Some(Step::Decal));
        }
        assert_eq!(camera_step(bucket::DECAL), Some(Step::Decal));
        for surface in [
            bucket::OPAQUE,
            bucket::CUTOUT,
            bucket::NO_SPLASH,
            bucket::NO_WATER,
        ] {
            assert_eq!(camera_step(surface), Some(Step::GBuffer));
        }
        assert_eq!(camera_step(bucket::WATER), Some(Step::Water));
        assert_eq!(camera_step(bucket::DISPLACEMENT_ALPHA), None);
        // Where its pass states none: tested against the depth and writing none, blended by its alpha, the normal's target left alone.
        let value = |state: u32| {
            DECAL_STATES
                .iter()
                .find(|s| s.state == state)
                .map(|s| s.value)
        };
        assert_eq!(value(rs::ZENABLE), Some(1));
        assert_eq!(value(rs::ZWRITEENABLE), Some(0));
        assert_eq!(value(rs::ALPHABLENDENABLE), Some(1));
        assert_eq!(value(rs::COLORWRITEENABLE1), Some(0));
        assert_eq!(value(rs::COLORWRITEENABLE2), Some(RED | GREEN));
    }

    #[test]
    fn what_blends_is_drawn_over_the_lit_frame_by_a_forward_technique_with_its_alpha_in_its_scalars(
    ) {
        let plain = MaterialFacts::default();
        let skinned = MaterialFacts {
            skinned: true,
            ..plain
        };
        let still = EntityFacts::default();
        assert_eq!(camera_step(bucket::ALPHA), Some(Step::Forward));
        let of = |material| technique(Step::Forward, bucket::ALPHA, still, material);
        assert_eq!(of(plain), Some("lightweight0_draw"));
        assert_eq!(of(skinned), Some("lightweight0_drawskinned"));
        // A fade changes no technique there: it is blended.
        let fading = EntityFacts { fading: true };
        assert_eq!(
            technique(Step::Forward, bucket::ALPHA, fading, plain),
            of(plain)
        );
        for other in (0..=u8::MAX).filter(|bucket| *bucket != bucket::ALPHA) {
            assert_eq!(technique(Step::Forward, other, still, plain), None);
        }
        assert_eq!(forward_techniques(false)[0], "lightweight0_draw");
        // Half gone, an entity is blended by its alpha and keeps every pixel, its ambient scales as they were.
        let word = EntityWord {
            natural: 128,
            artificial: 51,
            scales_ambient: true,
            ..EntityWord::UNSTATED
        };
        let values = draw_values(word, -0.5);
        let (scalars, fade) = forward_values(values.scalars, values.alpha);
        assert_eq!(scalars, [128.0 / 255.0, 51.0 / 255.0, 128.0 / 255.0, 1.0]);
        assert_eq!(fade, [1.0; 4]);
        let whole = draw_values(word, 1.0);
        assert_eq!(forward_values(whole.scalars, whole.alpha).0[0], 1.0);
        let value = |state: u32| {
            FORWARD_STATES
                .iter()
                .find(|s| s.state == state)
                .map(|s| s.value)
        };
        assert_eq!(value(rs::ZWRITEENABLE), Some(0));
        assert_eq!(value(rs::ALPHABLENDENABLE), Some(1));
    }

    #[test]
    fn the_water_of_a_map_is_drawn_in_its_own_step_by_the_technique_for_no_fog_pass_before_it() {
        let (still, plain) = (EntityFacts::default(), MaterialFacts::default());
        assert_eq!(camera_step(bucket::WATER), Some(Step::Water));
        let of = |bucket| technique(Step::Water, bucket, still, plain);
        assert_eq!(of(bucket::WATER), Some(WATER_TECHNIQUES[0]));
        // The step draws water alone, and water casts no shadow and fills no G-buffer.
        for other in (0..=u8::MAX).filter(|bucket| *bucket != bucket::WATER) {
            assert_eq!(of(other), None, "{other}");
        }
        for step in [Step::GBuffer, Step::Cascade, Step::Decal, Step::Forward] {
            assert_eq!(technique(step, bucket::WATER, still, plain), None);
        }
        // A river's foam reads what no pass leaves, and the rest of the water effects are fed.
        assert!(unfed_effect("water_riverfoam").is_some());
        for fed in ["water_river", "water_poolenv", "water_fountain"] {
            assert_eq!(unfed_effect(fed), None, "{fed}");
        }
        // It is drawn as a sheet of the sea is: nearer than what it covers, writing its depth and the water's mark.
        let value = |state: u32| WATER_STATES.iter().find(|s| s.state == state);
        assert_eq!(value(rs::ZWRITEENABLE).map(|s| s.value), Some(1));
        assert_eq!(
            value(rs::STENCILREF).map(|s| s.value),
            Some(crate::sea::STENCIL_REFERENCE)
        );
    }

    #[test]
    fn a_far_tree_card_that_states_no_alpha_to_cut_under_is_left_out_and_no_other_material() {
        for card in ["trees_lod", "trees_lod2", "TREES_LOD_TNT", "trees_lod2d"] {
            assert!(left_out(card, 0.0).is_some(), "{card}");
            // One that states an alpha is cut by its own program.
            assert_eq!(left_out(card, 0.25), None, "{card}");
        }
        // A tree that is no far card cuts the texels of no alpha its maps hold, and is drawn.
        for drawn in ["trees", "trees_normal_spec", "default", "grass"] {
            assert_eq!(left_out(drawn, 0.0), None, "{drawn}");
        }
    }

    #[test]
    fn a_mirror_is_not_fed_and_glass_is() {
        for mirror in ["mirror_default", "mirror_crack", "MIRROR_DECAL"] {
            assert!(unfed_effect(mirror).is_some(), "{mirror}");
        }
        for fed in [
            "glass",
            "glass_pv",
            "glass_env",
            "cable",
            "default",
            "decal",
        ] {
            assert_eq!(unfed_effect(fed), None, "{fed}");
        }
    }

    #[test]
    fn a_step_states_each_state_once_and_the_gbuffer_writes_the_default_material() {
        let steps = [
            Step::GBuffer,
            Step::Cascade,
            Step::Decal,
            Step::Forward,
            Step::Water,
        ];
        for step in steps {
            let mut states: Vec<u32> = default_states(step).iter().map(|s| s.state).collect();
            states.sort_unstable();
            let stated = states.len();
            states.dedup();
            assert_eq!(states.len(), stated, "{step:?}");
        }
        let value = |state: u32| GBUFFER_STATES.iter().find(|s| s.state == state);
        assert_eq!(
            value(rs::STENCILREF).map(|s| s.value),
            Some(MATERIAL_DEFAULT)
        );
        assert_eq!(value(rs::STENCILPASS).map(|s| s.value), Some(REPLACE));
    }

    #[test]
    fn a_variable_is_listed_once_and_the_products_with_the_view_are_marked() {
        let mut names: Vec<&str> = PER_DRAW.iter().map(|v| v.name).collect();
        names.sort_unstable();
        let listed = names.len();
        names.dedup();
        assert_eq!(names.len(), listed);
        let of_view: Vec<&str> = (PER_DRAW.iter().filter(|v| v.of_view))
            .map(|v| v.name)
            .collect();
        assert_eq!(
            of_view,
            ["gWorldView", "gWorldViewProj", "matWheelWorldViewProj"]
        );
    }
    // ⚠ The tests below hold the code to the feed notes, not to the game: each expected number is worked out here from the notes' rule.
    #[test]
    fn an_entitys_ambient_bytes_scale_its_light_where_its_archetype_says_so() {
        let stated = EntityWord {
            natural: 128,
            artificial: 51,
            scales_ambient: true,
            ..EntityWord::UNSTATED
        };
        assert_eq!(EntityWord::of(stated.packed()), stated);
        // Each byte over 255, the artificial scale before the natural as the variable holds them.
        let values = draw_values(stated, 1.0);
        assert_eq!(values.scalars, [1.0, 51.0 / 255.0, 128.0 / 255.0, 1.0]);
        assert!(!values.asks_the_cycle);
        // An archetype without the bit takes the whole of both, whatever its entity states.
        let unscaled = EntityWord {
            scales_ambient: false,
            ..stated
        };
        assert_eq!(draw_values(unscaled, 1.0).scalars, [1.0; 4]);
        assert!(scales_ambient(1 << 29) && !scales_ambient(!(1 << 29)));
        // A natural byte of 255 hands both over to the cycle: left at one, and said.
        let dynamic = EntityWord {
            natural: ASKS_THE_CYCLE,
            ..stated
        };
        let values = draw_values(dynamic, 1.0);
        assert_eq!(values.scalars, [1.0; 4]);
        assert!(values.asks_the_cycle);
        // An interior's entity says so in the third number of the second scalars.
        let inside = EntityWord {
            interior: true,
            ..EntityWord::UNSTATED
        };
        assert_eq!(draw_values(inside, 1.0).interior, 1.0);
        assert_eq!(draw_values(EntityWord::UNSTATED, 1.0).interior, 0.0);
    }

    #[test]
    fn a_fading_entity_keeps_the_pixels_of_its_stipple_and_takes_the_technique_that_clips() {
        // The share of pixels kept, by the alpha in steps of eight: none under 16, a quarter to 87, a half to 159, three quarters to 207, the whole above.
        let share = |alpha: u8| match alpha / 8 {
            0..=1 => 0.0,
            2..=10 => 0.25,
            11..=19 => 0.5,
            20..=25 => 0.75,
            _ => 1.0,
        };
        for alpha in 0..=u8::MAX {
            assert_eq!(coverage(alpha), share(alpha), "{alpha}");
            // A pattern kept at one alpha is kept at every greater one: nothing flickers as an entity fades in.
            let (now, next) = (stipple(alpha), stipple(alpha.saturating_add(1)));
            assert!(now.iter().zip(&next).all(|(now, next)| now <= next));
        }
        // Half is a diagonal of the square: the first and the last of the four.
        assert_eq!(stipple(128), [1.0, 0.0, 0.0, 1.0]);
        // An instance's fade either side of nought is its alpha, and anything short of whole fades.
        assert_eq!(
            (alpha_of(1.0), alpha_of(-0.5), alpha_of(0.0)),
            (255, 128, 0)
        );
        let half = draw_values(EntityWord::UNSTATED, -0.5);
        assert!(half.fading && half.fade == stipple(128));
        assert_eq!(
            half.scalars[0], 1.0,
            "the alpha stays whole in the G-buffer"
        );
        assert!(!draw_values(EntityWord::UNSTATED, 1.0).fading);
        let facts = EntityFacts {
            fading: half.fading,
        };
        assert_eq!(
            technique(
                Step::GBuffer,
                bucket::OPAQUE,
                facts,
                MaterialFacts::default()
            ),
            Some("deferredalphaclip_draw")
        );
    }

    #[test]
    fn an_entitys_tint_value_picks_the_row_of_its_palette_and_its_scale_is_read_off_its_matrix() {
        // The row over the palette's height, and the last row for a value past it.
        assert_eq!(tint_selector(3, 8), [3.0 / 8.0, 0.0]);
        assert_eq!(tint_selector(0, 8), [0.0, 0.0]);
        assert_eq!(tint_selector(200, 8), [7.0 / 8.0, 0.0]);
        assert_eq!(tint_selector(5, 0), [0.0, 0.0]);
        let tinted = EntityWord {
            tint: 3,
            ..EntityWord::UNSTATED
        };
        assert_eq!(draw_values(tinted, 1.0).tint_row, 3);
        // A matrix scaled by two across and by three up, turned and moved.
        let turned = glam::Quat::from_rotation_z(0.7);
        let scale = glam::Vec3::new(2.0, 2.0, 3.0);
        let to_world = glam::Mat4::from_scale_rotation_translation(scale, turned, glam::Vec3::ONE);
        let got = entity_scale(&to_world);
        for (got, wanted) in got.iter().zip([2.0, 3.0, 1.0 / 2.0, 1.0 / 3.0]) {
            assert!((got - wanted).abs() < 1e-5, "{got} is not {wanted}");
        }
    }

    #[test]
    fn a_level_fades_over_the_band_the_visual_settings_state_for_it() {
        use or_io::gta5::data::visual_settings::VisualSettings;
        // An install that states two of the seven, one of them a band nothing fades over.
        let settings = VisualSettings::parse(
            "lod.fadedist.slod2\t25.0\nlod.fadedist.hd 12.5\nlod.fadedist.lod 0\n",
        );
        let bands = fade_bands(&|name, default| settings.get_f32(name, default));
        let core = or_world::streaming::FADE;
        assert_eq!(bands[Level::Slod2 as usize], 25.0);
        assert_eq!(bands[Level::Hd as usize], 12.5);
        for unstated in [
            Level::Lod,
            Level::OrphanHd,
            Level::Slod1,
            Level::Slod3,
            Level::Slod4,
        ] {
            assert_eq!(bands[unstated as usize], core, "{unstated:?}");
        }
    }
}
