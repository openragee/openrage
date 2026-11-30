use or_io::gta5::shaders::spirv_pack::{BindingClass, Reflection};

use super::super::test_pack::{binding, element, gpu, variable, PackBuilder};
use super::*;

const VERTEX: &str = "
struct Out { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }
@group(0) @binding(1) var<uniform> wvp: mat4x4<f32>;
@vertex fn main(@location(0) position: vec3<f32>, @location(2) uv: vec2<f32>) -> Out {
    var out: Out;
    out.position = wvp * vec4<f32>(position, 1.0);
    out.uv = uv;
    return out;
}";

const PIXEL: &str = "
@group(1) @binding(2) var<uniform> scalars: vec4<f32>;
@group(1) @binding(32) var tex: texture_2d<f32>;
@group(1) @binding(16) var samp: sampler;
@fragment fn main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
    return textureSample(tex, samp, uv) * scalars;
}";

/// A pack of a textured pair as a bake would write it, with the vertex stage's matrix buffer named `matrices` and its position input a `POSITION` unless told otherwise.
fn pack_on_disk(matrices: &str, position: &str) -> tempfile::TempDir {
    PackBuilder::new()
        .buffer(
            "m",
            "rage_matrices",
            64,
            vec![variable("gWorldViewProj", 0, 64)],
        )
        .buffer(
            "s",
            "misc_globals",
            16,
            vec![variable("globalScalars", 0, 16)],
        )
        .program(
            "vs",
            ShaderStageKind::Vertex,
            VERTEX,
            Reflection {
                bindings: vec![binding(matrices, "cbuffer", BindingClass::Cbv, 0, 1)],
                constant_buffers: vec!["m".into()],
                inputs: vec![element(position, 0, 0, 7), element("TEXCOORD", 0, 2, 3)],
                outputs: Vec::new(),
            },
        )
        .program(
            "ps",
            ShaderStageKind::Pixel,
            PIXEL,
            Reflection {
                bindings: vec![
                    binding("misc_globals", "cbuffer", BindingClass::Cbv, 1, 2),
                    binding("DiffuseSampler", "texture", BindingClass::Srv, 1, 32),
                    binding("DiffuseSampler", "sampler", BindingClass::Sampler, 1, 16),
                ],
                constant_buffers: vec!["s".into()],
                inputs: Vec::new(),
                outputs: Vec::new(),
            },
        )
        .effect(
            "e",
            "draw",
            &[
                (ShaderStageKind::Vertex, "vs"),
                (ShaderStageKind::Pixel, "ps"),
            ],
        )
        .write()
}

const SIZE: u32 = 64;

fn render(dir: &tempfile::TempDir, test: &str) -> Option<Rendered> {
    let (device, queue) = gpu(test)?;
    let pack = GamePack::open(dir.path()).unwrap();
    Some(
        render_pair(
            &device,
            &queue,
            &pack,
            "vs",
            Some("ps"),
            &EngineConstants::default(),
            SIZE,
        )
        .expect("the pair renders"),
    )
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_buffer_the_reflection_names_otherwise_is_not_filled_and_nothing_is_drawn() {
    let dir = pack_on_disk("some_other_name", "POSITION");
    let Some(rendered) = render(&dir, "a_buffer_the_reflection_names_otherwise") else {
        return;
    };
    assert_eq!(rendered.touched(), 0, "a matrix of zeros draws nothing");
}
