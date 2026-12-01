//! What GTA V's frame states of a draw, as data a renderer reads: the variables the game sets before each draw of an entity, the technique a draw takes in each step of the frame, and the render states of a step where a pass states none.

use or_io::gta5::shaders::render_state::{self as rs, RenderState};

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

/// The variables the game sets for a draw: a constant buffer that holds one is written again for each entity, and one that holds a product with the view for each view the entity is drawn in.
// ⚠ A variable the game sets for a draw that is missing here is drawn with the frame's value for every entity, and nothing fails.
pub const PER_DRAW: &[PerDraw] = &[
    of_entity("gWorld"),
    of_view("gWorldView"),
    of_view("gWorldViewProj"),
    of_entity("globalScalars"),
    of_entity("globalScalars2"),
    of_entity("globalFade"),
    of_entity("tintPaletteSelector"),
    of_entity("gBoneMtx"),
    of_entity("matWheelWorld"),
    of_view("matWheelWorldViewProj"),
];

/// A step of the frame that draws a world's entities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Step {
    /// The surfaces into the G-buffer.
    GBuffer,
    /// What casts the sun's shadow, into one cascade of its map.
    Cascade,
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

/// The technique the game draws a material of the draw bucket `bucket` with in `step`; `None` where that step draws no such material.
// ⚠ What blends, a decal and water are drawn by the forward groups and the masks of R74k: they have no technique here, and a frame lists them as not drawn.
pub fn technique(
    step: Step,
    bucket: u8,
    entity: EntityFacts,
    material: MaterialFacts,
) -> Option<&'static str> {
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

/// How many times the steepest change of its depth across a texel a caster of [`Step::Cascade`] is held back by, so that a slope does not shade itself.
pub const CASCADE_SLOPE_BIAS: f32 = 3.3;

/// The states of `step` where a pass states none.
pub fn default_states(step: Step) -> &'static [RenderState] {
    match step {
        Step::GBuffer => GBUFFER_STATES,
        Step::Cascade => CASCADE_STATES,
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
        // What blends, a decal and water have no technique in either step.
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
    fn a_step_states_each_state_once_and_the_gbuffer_writes_the_default_material() {
        for step in [Step::GBuffer, Step::Cascade] {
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
}
