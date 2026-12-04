//! A GTA VI model's shading pass for the renderer: the mesh and the pixel program of the pass
//! translated as one, each with what fills its bindings.

use std::collections::BTreeSet;

use crate::dxil::ShaderKind;
use crate::rdna::link::{self, Linked};
use crate::rdna_bind::budget::{Budget, Merged};
use crate::rdna_bind::forward::{forward_of, Blend, Factor};
use crate::rdna_bind::picks::{deferred_targets, picks};
use crate::rdna_bind::shading::{
    feed, feed_within, parameter_of, parameter_slots, Stage, STREAM_SLOTS,
};
use crate::rdna_bind::{self, Native};
use or_io::gta5::shaders::sgd5::Sgd5Table;

/// The two stages of a model's shading pass, the mesh program lowered to a vertex stage, linked:
/// the vertex stage writes the locations the pixel stage reads, numbered from nought, and no other.
#[derive(Debug, Clone)]
pub struct Gta6ShadingPass {
    pub mesh: Stage,
    pub pixel: Stage,
    /// What crosses between the two, and where.
    pub linked: Linked,
    /// How it is laid over the lit frame where it is a forward pass; `None` for a deferred one.
    pub forward: Option<Blend>,
    /// The buffers merged to fit the device's stage budget, which the renderer packs from their parts.
    pub merged: Vec<Merged>,
    /// The next pass of its technique, which draws the same geometry after it.
    pub then: Option<std::sync::Arc<Gta6ShadingPass>>,
}

/// `pass` as one of the technique `technique` whose pixel program is named `program`.
// A forward pass takes the state that technique's list is drawn with; `Err` where that is not read.
pub fn in_technique(
    mut pass: Gta6ShadingPass,
    technique: &str,
    program: &str,
) -> Result<Gta6ShadingPass, String> {
    use crate::rdna_bind::forward::{faces_of, Forward};
    if let Some(blend) = pass.forward {
        // Only a lit pass blends with its second colour.
        let kind = match blend.colour[1] {
            Factor::SecondColour => Forward::Lit,
            _ => Forward::Emissive,
        };
        let blend = kind
            .blend_in(technique)
            .map_err(|why| said("pixel", &why))?;
        pass.forward = Some(faces_of(blend, program));
    }
    Ok(pass)
}

fn native(container: &[u8]) -> Result<Native, String> {
    rdna_bind::native(container).map_err(|why| why.to_string())
}

/// `native` lowered once for [`feed`] with `table` and `effect`; a lowering whose bindings `feed`
/// refuses is not optimised, and `Err` is then `feed`'s refusal.
fn lowered_to_feed(
    native: &Native,
    half_slots: &BTreeSet<u8>,
    table: &Sgd5Table,
    effect: &Sgd5Table,
) -> Result<crate::rdna::Lowered, String> {
    let refused = |lowered: &crate::rdna::Lowered| {
        crate::rdna_bind::shading::refused_by_bindings(native, &lowered.resources, table, effect)
            .map(|why| why.to_string())
    };
    rdna_bind::kept::lower_unless(native, half_slots, &refused)
}

/// Whether the inflated containers `first` and `pixel` are a mesh program and a pixel program
/// that writes the targets whose contents are established: the pass that shades a model.
pub fn is_gta6_shading_pass(first: &[u8], pixel: &[u8]) -> bool {
    let (Ok(first), Ok(pixel)) = (native(first), native(pixel)) else {
        return false;
    };
    first.program.kind == ShaderKind::Mesh
        && pixel.program.kind == ShaderKind::Pixel
        && deferred_targets(&picks(&pixel.program.words).exports)
}

/// Whether the inflated containers `first` and `pixel` are a forward pass of a model.
// A mesh program, and a pixel program that colours or lights a surface itself, to be laid over
// the lit frame.
pub fn is_gta6_forward_pass(first: &[u8], pixel: &[u8]) -> bool {
    let (Ok(first), Ok(pixel)) = (native(first), native(pixel)) else {
        return false;
    };
    first.program.kind == ShaderKind::Mesh
        && pixel.program.kind == ShaderKind::Pixel
        && forward_of(&picks(&pixel.program.words).exports).is_some()
}

/// The pass of the inflated containers `first` and `pixel` translated, with what fills each
/// binding; the tables are the programs' own, in that order, `effect` is the first table of
/// the effect that runs them, and `hardware` whether the drawing adapter is hardware rather than
/// software. `Err` says why the renderer cannot be handed it.
pub fn translate_gta6_shading(
    first: &[u8],
    pixel: &[u8],
    tables: [&Sgd5Table; 2],
    effect: &Sgd5Table,
    hardware: bool,
) -> Result<Gta6ShadingPass, String> {
    let pixel = translate_gta6_pixel_stage(pixel, tables[1], effect, hardware)?;
    translate_gta6_mesh_stage(first, tables[0], effect, &pixel, hardware)
}

/// The pixel stage of a model's shading pass, which several passes of an effect share: the
/// stage, and the slots it reads as 16-bit halves. A caller keeps it for the next pass that
/// runs the same program.
#[derive(Debug, Clone)]
pub struct Gta6PixelStage {
    stage: Stage,
    half_slots: BTreeSet<u8>,
    forward: Option<Blend>,
    merged: Vec<Merged>,
}

/// The stage buffer budget enforced on this platform: Metal caps vertex pipelines at 16 buffers
/// (and pixel pipelines at 31), whereas Direct3D 12 and Vulkan need no buffer merging.
fn stage_budget(vertex: bool) -> Option<Budget> {
    cfg!(target_os = "macos").then(|| Budget::metal(vertex, 0))
}

fn said(stage: &str, why: &dyn std::fmt::Display) -> String {
    format!("{stage} program: {why}")
}

/// The inflated container `pixel` translated as the pixel stage of a shading pass; `table` is
/// its own, `effect` the first table of the effect that runs it, and `hardware` whether the
/// drawing adapter is hardware rather than software.
pub fn translate_gta6_pixel_stage(
    pixel: &[u8],
    table: &Sgd5Table,
    effect: &Sgd5Table,
    hardware: bool,
) -> Result<Gta6PixelStage, String> {
    let pixel = native(pixel)?;
    // A forward stage whose blend no effect states is refused before it is lowered, as the
    // binder would refuse it after.
    let kind = forward_of(&picks(&pixel.program.words).exports);
    let forward = kind
        .map(|forward| forward.blend().map_err(|why| said("pixel", &why)))
        .transpose()?;
    let fragment = lowered_to_feed(&pixel, &BTreeSet::new(), table, effect)
        .map_err(|why| said("pixel", &why))?;
    let half_slots = fragment.half_slots.clone();
    let (stage, merged) = match stage_budget(false) {
        Some(budget) => {
            let (stage, fitted) = feed_within(&pixel, fragment, table, effect, &budget, hardware)
                .map_err(|why| said("pixel", &why))?;
            (stage, fitted.merged)
        }
        None => (
            feed(&pixel, fragment, table, effect, hardware).map_err(|why| said("pixel", &why))?,
            Vec::new(),
        ),
    };
    Ok(Gta6PixelStage {
        half_slots,
        stage,
        forward,
        merged,
    })
}

/// The pass whose mesh program is the inflated container `first` and whose pixel stage is
/// `pixel`; `table` is the mesh program's own, and `hardware` whether the drawing adapter is
/// hardware rather than software.
pub fn translate_gta6_mesh_stage(
    first: &[u8],
    table: &Sgd5Table,
    effect: &Sgd5Table,
    pixel: &Gta6PixelStage,
    hardware: bool,
) -> Result<Gta6ShadingPass, String> {
    let first = native(first)?;
    // The mesh stage exports as halves what the pixel stage reads as halves.
    let slots = parameter_slots(&first.outputs);
    let halves: BTreeSet<u8> = (pixel.half_slots.iter())
        .filter_map(|slot| parameter_of(&slots, *slot))
        .collect();
    let geometry =
        lowered_to_feed(&first, &halves, table, effect).map_err(|why| said("mesh", &why))?;
    let (mut mesh, mut merged) = match stage_budget(true) {
        Some(budget) => {
            let (mesh, fitted) = feed_within(&first, geometry, table, effect, &budget, hardware)
                .map_err(|why| said("mesh", &why))?;
            (mesh, fitted.merged)
        }
        None => (
            feed(&first, geometry, table, effect, hardware).map_err(|why| said("mesh", &why))?,
            Vec::new(),
        ),
    };
    merged.extend(pixel.merged.iter().cloned());
    let forward = pixel.forward;
    let mut pixel = pixel.stage.clone();
    // The pixel stage is several passes': each pass links a copy of its own. The mesh stage's
    // parameters are at the pixel stage's slots already, and a clip distance crosses as a
    // location the pixel stage discards by, so that no device has to clip by distances.
    let (vertex, fragment) = (
        std::sync::Arc::make_mut(&mut mesh.module),
        std::sync::Arc::make_mut(&mut pixel.module),
    );
    let linked = link::link(vertex, fragment, &link::Options::default())
        .map_err(|why| said("pass", &why))?;
    Ok(Gta6ShadingPass {
        mesh,
        pixel,
        linked,
        forward,
        merged,
        then: None,
    })
}

/// Whether a technique of this name draws a model as a view sees it: one that draws in the
/// space of a texture bakes a material's decorations, whatever targets it writes.
// A technique for vertices skinned beforehand is told by what its mesh stage reads, where the
// stage is fed, and not by its name.
fn draws_in_a_view(technique: &str) -> bool {
    !technique.contains("uvspace")
}

/// The two programs of the first pass of each technique of `effect` that draws a model as a
/// view sees it, in the techniques' order.
pub fn view_passes<'f>(
    file: &'f or_io::gta5::shaders::sgd5::Sgd5File,
    effect: &or_io::gta5::shaders::sgd5::Sgd5Effect,
) -> Vec<(
    &'f or_io::gta5::shaders::sgd5::Sgd5Program,
    &'f or_io::gta5::shaders::sgd5::Sgd5Program,
)> {
    use or_io::gta5::shaders::sgd5_pack::technique_programs;
    (effect.techniques.iter())
        .filter(|technique| draws_in_a_view(&technique.name))
        .filter_map(|technique| technique_programs(file, effect, &technique.name))
        .collect()
}

/// Each technique of `effect` a view draws, by name, with the two programs of each of its passes.
// In the techniques' order, and each technique's passes in theirs.
pub fn view_techniques<'f>(
    file: &'f or_io::gta5::shaders::sgd5::Sgd5File,
    effect: &or_io::gta5::shaders::sgd5::Sgd5Effect,
) -> Vec<(
    String,
    Vec<(
        &'f or_io::gta5::shaders::sgd5::Sgd5Program,
        &'f or_io::gta5::shaders::sgd5::Sgd5Program,
    )>,
)> {
    let passes = or_io::gta5::shaders::sgd5_pack::vertex_pixel_passes(file, effect);
    let mut first = 0usize;
    let mut out = Vec::new();
    for technique in &effect.techniques {
        let its = first..first + usize::from(technique.passes);
        first = its.end;
        if !draws_in_a_view(&technique.name) {
            continue;
        }
        let pairs: Vec<_> = (passes.iter())
            .filter(|(pass, _, _)| its.contains(pass))
            .map(|(_, vertex, pixel)| (*vertex, *pixel))
            .collect();
        // A pass that binds another program, or lies off disk, leaves its technique whole or none.
        if !pairs.is_empty() && pairs.len() == its.len() {
            out.push((technique.name.clone(), pairs));
        }
    }
    out
}

/// The pass of `passes` that draws a geometry whose vertex data is `vertex_data`: the one whose
/// mesh program reads the fewest streams the data's table of streams leaves empty, and among
/// those the most streams.
// A stream every pass of an effect reads and a geometry lacks is read as the game's own program
// reads it: through the nought its entry of the table is.
// ⚠ The most streams, so that a geometry with weights is drawn by a program that skins: a weapon's
// barrel is drawn in place by its skinned program and not at all by the other. A ped's head is the
// reverse, drawn by the programs that do not skin and by none that does; its effects are refused
// for another reason, and what a ped's skinned program reads for its bones is not read.
pub fn drawing_pass<'p, P: std::borrow::Borrow<Gta6ShadingPass>>(
    passes: &'p [P],
    vertex_data: &[u8],
) -> Option<&'p P> {
    let streams: Vec<_> = (passes.iter())
        .map(|pass| &pass.borrow().mesh.streams)
        .collect();
    passes.get(drawing_pass_at(&streams, held_streams(vertex_data))?)
}

/// The streams the table at the head of a geometry's `vertex_data` holds, a bit a slot.
pub fn held_streams(vertex_data: &[u8]) -> u32 {
    let held = |slot: &u32| {
        let at = 4 * *slot as usize;
        (vertex_data.get(at..at + 4)).is_some_and(|word| word != [0; 4])
    };
    (0..STREAM_SLOTS)
        .filter(held)
        .fold(0, |bits, slot| bits | 1 << slot)
}

/// Vertex stream table slots holding the first four skinning blend weights and blend indices.
const SKIN_WEIGHTS: u32 = 6;
const SKIN_INDICES: u32 = 7;

/// [`drawing_pass`] by the streams each pass's mesh program reads and those a geometry holds ([`held_streams`]): the pass's place.
pub fn drawing_pass_at(streams: &[&BTreeSet<u32>], held: u32) -> Option<usize> {
    let is_held = |slot: u32| slot < u32::BITS && (held >> slot) & 1 == 1;
    let geom_skinned = is_held(SKIN_WEIGHTS) && is_held(SKIN_INDICES);
    // The first of those that read as many: `max_by_key` keeps the last.
    let best = (streams.iter().enumerate().rev()).max_by_key(|(_, pass_streams)| {
        let pass_skinned =
            pass_streams.contains(&SKIN_WEIGHTS) && pass_streams.contains(&SKIN_INDICES);
        let present = pass_streams.iter().filter(|&&slot| is_held(slot)).count();
        let missing = pass_streams.len() - present;
        // A geometry holding blend weights and indices must prefer a skinned pass even when that
        // pass also checks optional streams (such as 8-bone weights/indices or morph data) that a
        // 4-bone garment leaves empty.
        (
            geom_skinned && pass_skinned,
            std::cmp::Reverse(missing),
            pass_streams.len(),
        )
    });
    best.map(|(at, _)| at)
}

/// The streams the mesh program of the inflated container `first` reads, as the stage of a pass of it states them; `table` is its own and `effect` the first table of the effect that runs it.
pub fn mesh_streams(
    first: &[u8],
    table: &Sgd5Table,
    effect: &Sgd5Table,
    hardware: bool,
) -> Result<BTreeSet<u32>, String> {
    let first = native(first)?;
    // Which slots cross as halves is the pixel stage's to say, and it moves no read of a stream.
    let geometry = lowered_to_feed(&first, &BTreeSet::new(), table, effect)
        .map_err(|why| said("mesh", &why))?;
    let stage =
        feed(&first, geometry, table, effect, hardware).map_err(|why| said("mesh", &why))?;
    Ok(stage.streams)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawing_pass_at_prefers_skinned_pass_for_four_bone_skinned_geometry() {
        let unskinned: BTreeSet<u32> = [0, 1, 2, 3, 12, 13].into_iter().collect();
        let skinned: BTreeSet<u32> = [0, 1, 2, 3, 6, 7, 8, 9, 12, 13, 17].into_iter().collect();
        let passes = [&unskinned, &skinned];
        let mask = |slots: &[u32]| slots.iter().fold(0u32, |m, &s| m | (1 << s));
        // A 4-bone skinned garment holds slots 6 & 7 but leaves 8, 9, 17 empty.
        let four_bone = mask(&[0, 1, 2, 3, 6, 7, 12, 13]);
        assert_eq!(drawing_pass_at(&passes, four_bone), Some(1));
        // A rigid geometry without skinning streams still picks the unskinned pass.
        let rigid = mask(&[0, 1, 2, 3, 12, 13]);
        assert_eq!(drawing_pass_at(&passes, rigid), Some(0));
    }
}
