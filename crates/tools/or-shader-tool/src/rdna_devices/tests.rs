use super::*;

/// Every adapter of the machine, or a recorded skip: a CI machine may have none.
fn gpus() -> Vec<Gpu> {
    let gpus = open_all(None);
    if gpus.is_empty() {
        or_test_support::skip_device("the native programs' device check", "no adapter");
    }
    gpus
}

fn wgsl(source: &str) -> naga::Module {
    naga::front::wgsl::parse_str(source).expect("the test's shader parses")
}

const CLIPPED: &str = "enable clip_distances;
struct Out { @builtin(position) position: vec4<f32>, @builtin(clip_distances) clip: array<f32, 4>, @location(0) tint: vec4<f32> }
@vertex fn main(@builtin(vertex_index) at: u32) -> Out {
    let x = f32(at);
    return Out(vec4<f32>(x, 0.0, 0.0, 1.0), array<f32, 4>(x, 0.0, 0.0, 0.0), vec4<f32>(x));
}";

#[test]
fn a_stage_that_gives_clip_distances_is_built_without_them_where_the_device_has_none() {
    let ready = alone(wgsl(CLIPPED), false).unwrap();
    assert!(ready.clips && ready.bare.is_some());
    for mut gpu in gpus() {
        // As lowered where the device clips by them, as a discard where it does not: created on both.
        assert_eq!(
            tried(&gpu, &ready, None, Draw::No, false).0,
            Outcome::Created,
            "{:?}",
            gpu.info
        );
        gpu.features.remove(wgpu::Features::CLIP_DISTANCES);
        assert_eq!(
            tried(&gpu, &ready, None, Draw::No, false).0,
            Outcome::Created,
            "{:?}",
            gpu.info
        );
    }
}

fn adapter(kind: wgpu::DeviceType, name: &str) -> wgpu::AdapterInfo {
    let mut info = described_as(0, wgpu::Backend::Dx12, kind);
    info.name = name.into();
    info
}

#[test]
fn a_stage_that_binds_more_than_metal_does_is_refused_by_the_count() {
    let mut source = String::new();
    for at in 0..17 {
        source.push_str(&format!("@group(0) @binding({at}) var s{at}: sampler;\n"));
    }
    source.push_str("@group(0) @binding(40) var map: texture_2d<f32>;\n@fragment fn main() -> @location(0) vec4<f32> {\n    var sum = vec4<f32>(0.0);\n");
    for at in 0..17 {
        source.push_str(&format!(
            "    sum += textureSampleLevel(map, s{at}, vec2<f32>(0.0), 0.0);\n"
        ));
    }
    source.push_str("    return sum;\n}");
    let ready = alone(wgsl(&source), false).unwrap();
    let Outcome::Rejected(why) = metal_text(&ready.stages, None) else {
        panic!("seventeen samplers were taken");
    };
    assert_eq!(
        why,
        "Metal binds 16 samplers a stage, and the pixel stage binds 17"
    );
}

/// A stage that binds `buffers` constant buffers declared as a lowered program declares them,
/// rows of four dwords, and reads a row of each: `stage` and `result` are its attribute and its
/// result's, and with `input` it takes an input of a vertex.
fn lowered_buffers(buffers: usize, stage: &str, result: &str, input: bool) -> Ready {
    let mut source = String::new();
    for at in 0..buffers {
        source.push_str(&format!(
            "@group(0) @binding({at}) var<uniform> b{at}: array<vec4<u32>, 2>;\n"
        ));
    }
    let input = match input {
        true => "@location(0) at: vec4<f32>",
        false => "",
    };
    source.push_str(&format!(
        "{stage} fn main({input}) -> {result} vec4<f32> {{\n    var sum = 0u;\n"
    ));
    for at in 0..buffers {
        source.push_str(&format!("    sum += b{at}[1].x;\n"));
    }
    source.push_str("    return vec4<f32>(f32(sum));\n}");
    alone(wgsl(&source), false).unwrap()
}

#[test]
fn a_vertex_stage_is_held_to_the_sixteen_buffers_wgpu_s_metal_backend_gives_a_pipeline_s() {
    let vertex = |buffers, input| lowered_buffers(buffers, "@vertex", "@builtin(position)", input);
    let refused = |layout: u32, vertex_buffers: u32| {
        Outcome::Rejected(format!(
            "wgpu's Metal backend gives the vertex stage of a pipeline 16 buffers, its vertex buffers among them, and the vertex stage binds {layout} and is drawn with {vertex_buffers}"
        ))
    };
    // Fifteen buffers and the buffer of sizes are the sixteen; a pipeline with no vertex
    // buffer is held to them too.
    assert_eq!(
        metal_text(&vertex(15, false).stages, None),
        Outcome::Created
    );
    assert_eq!(metal_text(&vertex(16, false).stages, None), refused(17, 0));
    // A vertex buffer is one of the sixteen.
    assert_eq!(metal::vertex_buffers(&stage_of(&vertex(1, true))), 1);
    assert_eq!(metal::vertex_buffers(&stage_of(&vertex(1, false))), 0);
    assert_eq!(metal_text(&vertex(14, true).stages, None), Outcome::Created);
    assert_eq!(metal_text(&vertex(15, true).stages, None), refused(16, 1));
    // The layout's own count comes first, as the backend lays a pipeline out before it
    // creates it.
    assert_eq!(
        metal_text(&vertex(31, false).stages, None),
        Outcome::Rejected("Metal binds 31 buffers a stage, and the vertex stage binds 32".into())
    );
}

/// The first stage of `ready`.
fn stage_of(ready: &Ready) -> naga::Module {
    match &ready.stages {
        Stages::Render(vertex, _) => vertex.clone(),
        Stages::Compute(module) => module.clone(),
    }
}
