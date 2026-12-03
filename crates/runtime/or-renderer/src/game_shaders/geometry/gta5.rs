//! What the renderer reads of the record a model of GTA V carries: each mesh's shader as its file states it, and whether the mesh's own bytes feed the programs the game draws it with.

use std::collections::BTreeSet;

use or_io::gta5::shaders::spirv_pack::{Effect, ShaderStage, SpirvPack};
use or_world::model::{Model, Semantic, TextureAsk, VertexLayout};
use or_world_gta5::{DrawnBy, Material, Materials};

use crate::game_shaders::store::{matched, signature_inputs, Lack};

/// The record `model` carries, where it is a model of GTA V.
pub fn materials(model: &Model) -> Option<&Materials> {
    model.title.as_ref()?.downcast_ref()
}

/// Every texture the shader of mesh `mesh` of level `lod` of `model` binds, each by the hash of its sampler's name; none for a model of another title and for a mesh no shader draws.
pub fn maps(model: &Model, lod: usize, mesh: usize) -> Vec<(u32, TextureAsk)> {
    let shader = materials(model).and_then(|record| record.of_mesh(lod, mesh));
    shader.map_or_else(Vec::new, |(material, _)| {
        let bound = material.textures.iter();
        bound.map(|bound| (bound.parameter, bound.ask)).collect()
    })
}

/// A mesh's shader as its file states it, but for its maps: what the game's programs are given beside them.
#[derive(Debug, Clone, PartialEq)]
pub struct Shader {
    /// The hash of the shader's name.
    pub effect: u32,
    /// The file's draw bucket byte.
    pub bucket: u8,
    pub skinned: bool,
    /// Each parameter by the hash of its name.
    pub parameters: Vec<(u32, Vec<f32>)>,
}

/// The shader of mesh `mesh` of level `lod` of `model`; none for a model of another title and for a mesh no shader draws.
pub fn shader(model: &Model, lod: usize, mesh: usize) -> Option<Shader> {
    let (material, drawn_by) = materials(model)?.of_mesh(lod, mesh)?;
    Some(Shader {
        effect: material.shader,
        bucket: material.draw_bucket,
        skinned: drawn_by.skinned,
        parameters: material.parameters.clone(),
    })
}

/// The effect of `pack` that `material` names by the hash of its shader's name.
pub fn effect_of<'p>(pack: &'p SpirvPack, material: &Material) -> Option<&'p Effect> {
    let named = |effect: &&Effect| {
        or_io::string_hash(effect.name.to_ascii_lowercase().as_bytes()) == material.shader
    };
    pack.effects.iter().find(named)
}

/// The techniques a frame of the world fills its G-buffer and casts its cascades with, for a mesh that is skinned or is not: the plain one and the one that clips, then the cascades' and the one of them that reads a map.
pub fn world_techniques(skinned: bool) -> [&'static str; 4] {
    match skinned {
        true => [
            "deferred_drawskinned",
            "deferredalphaclip_drawskinned",
            "wdcascade_drawskinned",
            "shadtexture_wdcascade_drawskinned",
        ],
        false => [
            "deferred_draw",
            "deferredalphaclip_draw",
            "wdcascade_draw",
            "shadtexture_wdcascade_draw",
        ],
    }
}

/// What the vertex programs of an effect's world techniques read of a mesh.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Streams {
    /// How many of [`world_techniques`] the effect has.
    pub techniques: usize,
    /// How many vertex programs their passes run, each counted once.
    pub programs: usize,
    /// Each input one of them reads that the mesh's bytes do not feed, once, with why.
    pub lacking: BTreeSet<(Option<Semantic>, Lack)>,
}

/// What the vertex programs `effect` fills the G-buffer and casts the cascades with read of a mesh laid out as `layout` and drawn as `drawn_by` states, by the signatures `pack` holds of them.
pub fn streams(
    pack: &SpirvPack,
    effect: &Effect,
    drawn_by: &DrawnBy,
    layout: &VertexLayout,
) -> Streams {
    let mut streams = Streams::default();
    let mut seen = BTreeSet::new();
    for name in world_techniques(drawn_by.skinned) {
        let Some(technique) = effect.techniques.iter().find(|t| t.name == name) else {
            continue;
        };
        streams.techniques += 1;
        for pass in &technique.passes {
            let Some(key) = pass.stages.get(&ShaderStage::Vertex) else {
                continue;
            };
            let Some(program) = pack.programs.get(key).filter(|_| seen.insert(key)) else {
                continue;
            };
            streams.programs += 1;
            let fed = matched(layout, &signature_inputs(&program.reflection.inputs));
            for lacking in fed.lacking {
                (streams.lacking).insert((lacking.semantic, lacking.why));
            }
        }
    }
    streams
}
