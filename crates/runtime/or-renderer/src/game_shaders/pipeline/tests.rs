use super::*;

fn wgsl(source: &str) -> naga::Module {
    naga::front::wgsl::parse_str(source).expect("the WGSL parses")
}

#[test]
fn two_stages_that_make_one_binding_two_resources_conflict_in_the_merge() {
    let vertex = wgsl(
        "@group(0) @binding(0) var<uniform> m: vec4<f32>;
         @vertex fn main() -> @builtin(position) vec4<f32> { return m; }",
    );
    let fragment = wgsl(
        "@group(0) @binding(0) var t: texture_2d<f32>;
         @fragment fn main() -> @location(0) vec4<f32> { return textureLoad(t, vec2<i32>(0), 0); }",
    );
    let error = merge_groups(&[
        (&vertex, wgpu::ShaderStages::VERTEX),
        (&fragment, wgpu::ShaderStages::FRAGMENT),
    ])
    .expect_err("a conflict");
    assert_eq!(
        error,
        PipelineError::Conflict {
            group: 0,
            binding: 0
        }
    );
}

#[test]
fn a_pass_of_a_pack_whose_vertex_stage_nests_loops_is_not_built_on_an_amd_card_under_direct3d_12() {
    use crate::instance::{made_up, AMD};
    let nested = wgsl(
        "@vertex fn main(@builtin(vertex_index) at: u32) -> @builtin(position) vec4<f32> {
            var sum = 0u;
            for (var i = 0u; i < at; i++) { for (var j = 0u; j < i; j++) { sum += j; } }
            return vec4<f32>(f32(sum));
        }",
    );
    let fragment = wgsl("@fragment fn main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }");
    let stages = [
        (&nested, wgpu::ShaderStages::VERTEX),
        (&fragment, wgpu::ShaderStages::FRAGMENT),
    ];
    let amd = made_up(AMD, 0x1681, wgpu::Backend::Dx12);
    let refused = groups_on(&amd, &stages).expect_err("the driver is not handed the pass");
    assert!(
        matches!(&refused, PipelineError::Driver(why) if why.contains("loop inside a loop")),
        "{refused}"
    );
    // The same card under Vulkan builds it, and a pixel stage's loops are not the matter.
    assert!(groups_on(&made_up(AMD, 0x1681, wgpu::Backend::Vulkan), &stages).is_ok());
    let turned = [
        (&fragment, wgpu::ShaderStages::VERTEX),
        (&nested, wgpu::ShaderStages::FRAGMENT),
    ];
    assert!(groups_on(&amd, &turned).is_ok());
}

#[test]
fn a_pass_built_with_an_instance_stream_draws_each_instance_where_its_own_values_put_it() {
    use crate::game_shaders::frame::read_back;
    use crate::game_shaders::stand_in::draw_instances;
    use crate::game_shaders::test_pack::gpu;
    use std::collections::BTreeMap;

    let Some((device, queue)) = gpu("a_pass_built_with_an_instance_stream_draws_each_instance")
    else {
        return;
    };
    let vertex = wgsl(
        "struct Out { @builtin(position) position: vec4<f32>, @location(0) tint: vec4<f32> }
         @vertex fn main(@location(0) corner: vec2<f32>, @location(1) centre: vec2<f32>, @location(2) tint: vec4<f32>) -> Out {
             var out: Out;
             out.position = vec4<f32>(centre + corner * 0.25, 0.0, 1.0);
             out.tint = tint;
             return out;
         }",
    );
    let fragment = wgsl(
        "@fragment fn main(@location(0) tint: vec4<f32>) -> @location(0) vec4<f32> { return tint; }",
    );
    let pass = build_pass_pipeline(
        &device,
        &vertex,
        Some(&fragment),
        &PipelineDesc {
            draw: DrawState {
                instance_locations: vec![1, 2],
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!((pass.vertex_stride, pass.instance_stride), (8, 24));

    let bytes =
        |values: &[f32]| -> Vec<u8> { values.iter().flat_map(|v| v.to_le_bytes()).collect() };
    let corners = bytes(&[
        -1.0, -1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, 1.0,
    ]);
    // A red one on the left and a green one on the right
    let instances = bytes(&[
        -0.5, 0.0, 1.0, 0.0, 0.0, 1.0, //
        0.5, 0.0, 0.0, 1.0, 0.0, 1.0,
    ]);
    let size = 16u32;
    let target = draw_instances(
        &device,
        &queue,
        &pass,
        &BTreeMap::new(),
        &corners,
        &instances,
        6,
        size,
    )
    .into_iter()
    .next()
    .flatten()
    .expect("a colour target");
    let rendered = read_back(
        &device,
        &queue,
        &target,
        wgpu::TextureFormat::Rgba8Unorm,
        size,
    );
    let at = |x: u32, y: u32| {
        let i = ((y * size + x) * 4) as usize;
        [
            rendered.bytes[i],
            rendered.bytes[i + 1],
            rendered.bytes[i + 2],
            rendered.bytes[i + 3],
        ]
    };
    assert_eq!(at(4, 8), [255, 0, 0, 255], "the left instance is red");
    assert_eq!(at(12, 8), [0, 255, 0, 255], "the right instance is green");
    assert_eq!(at(8, 8), [0, 0, 0, 0], "nothing is drawn between them");
}
