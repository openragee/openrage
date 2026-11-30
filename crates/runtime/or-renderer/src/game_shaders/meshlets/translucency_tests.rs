//! The translucency kind of GTA VI's tiled lighting, as the resolve ports it: the arithmetic of
//! its program on made-up inputs, and a leaf lit through from behind where an opaque surface is not.

use super::tests::SIZE;
use super::*;
use crate::game_shaders::frame::read_back;

/// The resolve's functions of the material kind and the light through a leaf, cut from it.
pub(super) fn leaf_functions() -> &'static str {
    let from = RESOLVE
        .find("// The kind GTA VI's tiled lighting picks")
        .expect("the resolve reads the kind");
    let to = RESOLVE
        .find("// The surface the targets hold at")
        .expect("the resolve reads a surface");
    &RESOLVE[from..to]
}

/// What the pixel `x` of a row of cases computes: the kind of the bytes `y` and `y + 16`, then
/// three leaves, then the table's two shares at four cosines.
const CASES: &str = r#"
const PI: f32 = 3.14159265;
// The matte falloff's two shares of a leaf the light stands behind, seen at a cosine of 0.8.
const SHAPE: f32 = 0.49992;

@vertex fn corner(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let at = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    return vec4<f32>(at, 0.0, 1.0);
}

fn leaf(amount: f32, v_l: f32) -> vec4<f32> {
    let through = through_of(amount);
    return vec4<f32>(through.profile, through.matte, passed(through, v_l, SHAPE), through.scale);
}

@fragment fn worked(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let x = u32(at.x);
    let y = f32(u32(at.y));
    switch x {
        case 0u: { return vec4<f32>(f32(kind_of(y / 255.0)), f32(kind_of((y + 16.0) / 255.0)), 0.0, 0.0); }
        case 1u: { return leaf(0.75, -0.9); }
        case 2u: { return leaf(0.75, 0.6); }
        case 3u: { return leaf(0.0, -0.9); }
        case 4u: { return vec4<f32>(falloff(0.7), falloff(-0.7)); }
        case 5u: { return vec4<f32>(falloff(0.05), falloff(0.0)); }
        default: { return vec4<f32>(0.0); }
    }
}
"#;

/// The row `y` of what [`CASES`] computes, four numbers a pixel; none with no device.
fn cases(test: &str) -> Option<Vec<[f32; 4]>> {
    computed(test, &format!("{CASES}{}", leaf_functions()))
}

/// What the fragment entry `worked` of `source` writes over a target of [`SIZE`] a side, four
/// numbers a pixel, its entry `corner` drawing a triangle over it; none with no device.
pub(super) fn computed(test: &str, source: &str) -> Option<Vec<[f32; 4]>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = match crate::instance::headless_adapter(&instance) {
        Ok(adapter) => adapter,
        Err(e) => {
            or_test_support::skip_device(test, format_args!("no wgpu adapter: {e}"));
            return None;
        }
    };
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("translucency-cases"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let format = wgpu::TextureFormat::Rgba32Float;
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("translucency-cases"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("corner"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("worked"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let target = render_target(
        &device,
        "translucency-cases",
        (SIZE, SIZE),
        format,
        wgpu::TextureUsages::COPY_SRC,
    );
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.draw(0..3, 0..1);
    }
    queue.submit([encoder.finish()]);
    let bytes = read_back(&device, &queue, target.texture(), format, SIZE).bytes;
    let numbers: &[f32] = bytemuck::cast_slice(&bytes);
    Some(
        numbers
            .chunks(4)
            .map(|n| [n[0], n[1], n[2], n[3]])
            .collect(),
    )
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn the_kind_is_the_low_five_bits_of_the_colour_s_fourth_channel_as_a_byte() {
    let Some(seen) = cases("the_kind_is_the_low_five_bits") else {
        return;
    };
    for y in 0..SIZE as usize {
        let [low, high, ..] = seen[y * SIZE as usize];
        assert_eq!((low, high), (y as f32, y as f32 + 16.0), "byte {y}");
    }
}
