//! A lighting pass of the frame for the renderer: the game's own full-screen vertex program and
//! the program that lights one kind of material from the deferred targets, translated as one.

use std::collections::BTreeSet;

use crate::rdna::link::{self, Linked};
use crate::rdna_bind;
use crate::rdna_bind::lighting::{self, Lights};
use crate::rdna_bind::shading::{feed, feed_table, Stage};
use or_io::gta5::shaders::sgd5::{Sgd5Effect, Sgd5File, Sgd5Program, Sgd5Table};
use or_io::gta5::shaders::sgd5_pack::{technique_pass, vertex_pixel_passes};

/// The kinds of material that have a lighting program of their own here: the standard one,
/// clear coat, anisotropy, emissive, translucency, sheen, clear coat anisotropy, sheen anisotropy
/// subsurface and skin. Any other kind is lit by the standard program.
pub const LIT_KINDS: [u32; 9] = [0, 1, 2, 4, 5, 7, 13, 19, 29];

/// The effect whose technique lights the standard material's pixels, a pass a kind.
const LIGHTING_EFFECT: &str = "tiled_lighting_standard";
const LIGHTING_TECHNIQUE: &str = "TiledLighting";
/// The effect that draws with the game's full-screen vertex program, and how that program's
/// name starts.
const FULL_SCREEN_EFFECT: &str = "subsurfacescatter";
const FULL_SCREEN_PROGRAM: &str = "VS_TiledLighting_FullScreen";

/// The two stages of a lighting pass, linked.
#[derive(Debug, Clone)]
pub struct Gta6FramePass {
    pub vertex: Stage,
    pub pixel: Stage,
    pub linked: Linked,
}

/// A program of a lighting pass with the first table of the effect that runs it.
pub type FrameProgram<'f> = (&'f Sgd5Program, &'f Sgd5Table);

fn effect_named<'f>(file: &'f Sgd5File, name: &str) -> Result<&'f Sgd5Effect, String> {
    (file.effects.iter())
        .find(|effect| effect.name == name)
        .ok_or_else(|| format!("the container holds no effect {name}"))
}

/// The full-screen vertex program and the pixel program that lights material kind `kind`, as
/// `file` holds them: the pass `kind` of the lighting technique.
pub fn gta6_frame_programs(file: &Sgd5File, kind: usize) -> Result<[FrameProgram<'_>; 2], String> {
    let lighting = effect_named(file, LIGHTING_EFFECT)?;
    let (_, pixel) = technique_pass(file, lighting, LIGHTING_TECHNIQUE, kind)
        .ok_or_else(|| format!("{LIGHTING_EFFECT} has no pass {kind} of {LIGHTING_TECHNIQUE}"))?;
    let screen = effect_named(file, FULL_SCREEN_EFFECT)?;
    let (_, vertex, _) = (vertex_pixel_passes(file, screen).into_iter())
        .find(|(_, vertex, _)| vertex.name.starts_with(FULL_SCREEN_PROGRAM))
        .ok_or_else(|| format!("{FULL_SCREEN_EFFECT} has no pass of {FULL_SCREEN_PROGRAM}"))?;
    Ok([(vertex, &screen.parameters), (pixel, &lighting.parameters)])
}

/// A table a lighting program reads that the game bakes with a program of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gta6Table {
    /// A disc of light's share above a surface's horizon, by the cosine to it and its size.
    Falloff,
    /// What a surface reflects of an even light, by the cosine to the eye and its roughness.
    EnvironmentFit,
}

/// The effect that bakes the tables, and the name of the pass that bakes each; the falloff's
/// has none of its own and is its technique's one pass.
const TABLE_EFFECT: &str = "deferred_lighting";
const FALLOFF_TECHNIQUE: &str = "areaLightIlluminance";
const FIT_PASS: &str = "pass_integrate_env_brdf";

/// The pixel program that bakes `table`, as `file` holds it.
pub fn gta6_table_program(file: &Sgd5File, table: Gta6Table) -> Result<FrameProgram<'_>, String> {
    let effect = effect_named(file, TABLE_EFFECT)?;
    let pixel = match table {
        Gta6Table::Falloff => {
            technique_pass(file, effect, FALLOFF_TECHNIQUE, 0).map(|(_, pixel)| pixel)
        }
        Gta6Table::EnvironmentFit => (vertex_pixel_passes(file, effect).into_iter())
            .find(|(pass, _, _)| effect.passes[*pass].name == FIT_PASS)
            .map(|(_, _, pixel)| pixel),
    };
    let pixel = pixel.ok_or_else(|| format!("{TABLE_EFFECT} has no pass that bakes {table:?}"))?;
    Ok((pixel, &effect.parameters))
}

/// The pixel stage of a pass that bakes a table: the inflated container `pixel` translated and
/// linked to `producer`, a vertex stage that covers the target and gives, as its parameters in
/// order, what the program reads of each slot it takes; `table` is the program's own,
/// `effect` the first table of the effect that runs it, and `hardware` whether the drawing
/// adapter is hardware rather than software.
pub fn translate_gta6_table_pass(
    producer: &mut naga::Module,
    pixel: &[u8],
    table: &Sgd5Table,
    effect: &Sgd5Table,
    hardware: bool,
) -> Result<Stage, String> {
    let native = rdna_bind::native(pixel).map_err(|why| why.to_string())?;
    let lowered =
        rdna_bind::kept::lower(&native, &BTreeSet::new()).map_err(|why| said("pixel", &why))?;
    let mut stage =
        feed_table(&native, lowered, table, effect, hardware).map_err(|why| said("pixel", &why))?;
    let slots = (native.program.inputs.iter())
        .map(|input| u32::from(input.slot))
        .collect();
    let options = link::Options {
        slots,
        ..link::Options::default()
    };
    link::link(
        producer,
        std::sync::Arc::make_mut(&mut stage.module),
        &options,
    )
    .map_err(|why| said("pass", &why))?;
    Ok(stage)
}

/// The effect whose passes take the frame after its lighting, and the passes of it that work
/// out the stops a metered frame is exposed by and that tone the frame.
const POST_EFFECT: &str = "postfx";
pub const EXPOSURE_PASS: &str = "pp_exposure";
pub const TONE_PASS: &str = "pp_simple_tonemap";

/// The two programs of the pass named `pass` of the effect that takes the frame after its
/// lighting, as `file` holds them.
pub fn gta6_post_programs<'f>(
    file: &'f Sgd5File,
    pass: &str,
) -> Result<[FrameProgram<'f>; 2], String> {
    let effect = effect_named(file, POST_EFFECT)?;
    let (_, vertex, pixel) = (vertex_pixel_passes(file, effect).into_iter())
        .find(|(at, _, _)| effect.passes[*at].name == pass)
        .ok_or_else(|| format!("{POST_EFFECT} has no pass {pass}"))?;
    Ok([(vertex, &effect.parameters), (pixel, &effect.parameters)])
}

/// A pass that draws a step of the frame after its lighting, of the inflated containers
/// `vertex` and `pixel`, translated and linked, with what fills each binding; `tables` are the
/// programs' own, `effects` the first table of the effect that runs each, and `hardware` whether
/// the drawing adapter is hardware rather than software. `Err` says why the renderer cannot be
/// handed it.
pub fn translate_gta6_draw_step(
    vertex: &[u8],
    pixel: &[u8],
    tables: [&Sgd5Table; 2],
    effects: [&Sgd5Table; 2],
    hardware: bool,
) -> Result<Gta6FramePass, String> {
    let native = |container: &[u8]| rdna_bind::native(container).map_err(|why| why.to_string());
    let (first, second) = (native(vertex)?, native(pixel)?);
    let stage = |native: &rdna_bind::Native, at: usize, word: &str| -> Result<Stage, String> {
        let lowered = lighting::lower(native, tables[at]).map_err(|why| said(word, &why))?;
        feed_table(native, lowered, tables[at], effects[at], hardware)
            .map_err(|why| said(word, &why))
    };
    let (mut vertex, mut pixel) = (stage(&first, 0, "vertex")?, stage(&second, 1, "pixel")?);
    // The pixel program reads each parameter at the register the two stages' signature gives it.
    let options = link::Options {
        slots: crate::rdna_bind::shading::parameter_slots(&first.outputs),
        ..link::Options::default()
    };
    let linked = link::link(
        std::sync::Arc::make_mut(&mut vertex.module),
        std::sync::Arc::make_mut(&mut pixel.module),
        &options,
    )
    .map_err(|why| said("pass", &why))?;
    Ok(Gta6FramePass {
        vertex,
        pixel,
        linked,
    })
}

/// The program of `file` whose name, after its effect's and a colon where it states one, starts
/// with `name`: a step of the frame that no technique's pass of two stages names, as a compute
/// program is.
pub fn gta6_step_program<'f>(file: &'f Sgd5File, name: &str) -> Result<&'f Sgd5Program, String> {
    (file.programs.iter())
        .find(|program| {
            let own = program.name.rsplit(':').next().unwrap_or_default();
            own.starts_with(name)
        })
        .ok_or_else(|| format!("the container holds no program {name}"))
}

/// The compute program of the inflated container `compute` translated as a step of the frame,
/// with what fills each binding; `table` is the program's own, and `hardware` whether the
/// drawing adapter is hardware rather than software. `Err` says why the renderer cannot be
/// handed it.
pub fn translate_gta6_compute_step(
    compute: &[u8],
    table: &Sgd5Table,
    hardware: bool,
) -> Result<Stage, String> {
    let native = rdna_bind::native(compute).map_err(|why| why.to_string())?;
    if native.program.kind != crate::dxil::ShaderKind::Compute {
        return Err("it is no compute program".to_string());
    }
    let lowered = lighting::lower(&native, table).map_err(|why| said("compute", &why))?;
    // No effect's table tells a material's constants from the frame's here: the program's own.
    feed_table(&native, lowered, table, table, hardware).map_err(|why| said("compute", &why))
}

fn said(stage: &str, why: &dyn std::fmt::Display) -> String {
    format!("{stage} program: {why}")
}

/// The lighting pass of the inflated containers `vertex` and `pixel` translated, with what
/// fills each binding; `tables` are the programs' own and `effects` the first table of the
/// effect that runs each. The pass lights the pixels `lights` says and discards the rest;
/// `hardware` says whether the drawing adapter is hardware rather than software.
/// `Err` says why the renderer cannot be handed it.
pub fn translate_gta6_frame_pass(
    vertex: &[u8],
    pixel: &[u8],
    tables: [&Sgd5Table; 2],
    effects: [&Sgd5Table; 2],
    lights: &Lights,
    hardware: bool,
) -> Result<Gta6FramePass, String> {
    let native = |container: &[u8]| rdna_bind::native(container).map_err(|why| why.to_string());
    let (first, second) = (native(vertex)?, native(pixel)?);
    let lowered = lighting::lower(&second, tables[1]).map_err(|why| said("pixel", &why))?;
    let mut pixel = feed(&second, lowered, tables[1], effects[1], hardware)
        .map_err(|why| said("pixel", &why))?;
    let lowered =
        rdna_bind::kept::lower(&first, &BTreeSet::new()).map_err(|why| said("vertex", &why))?;
    let mut vertex = feed(&first, lowered, tables[0], effects[0], hardware)
        .map_err(|why| said("vertex", &why))?;
    let linked = link::link(
        std::sync::Arc::make_mut(&mut vertex.module),
        std::sync::Arc::make_mut(&mut pixel.module),
        &link::Options::default(),
    )
    .map_err(|why| said("pass", &why))?;
    lighting::guard(
        std::sync::Arc::make_mut(&mut pixel.module),
        &pixel.feeds,
        lights,
    )
    .map_err(|why| said("pixel", &why))?;
    Ok(Gta6FramePass {
        vertex,
        pixel,
        linked,
    })
}
