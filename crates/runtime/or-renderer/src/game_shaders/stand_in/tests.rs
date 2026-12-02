use super::*;
use crate::game_shaders::pipeline::{build_pass_pipeline, PipelineDesc};

fn wgsl(source: &str) -> naga::Module {
    naga::front::wgsl::parse_str(source).expect("the WGSL parses")
}

/// The machine's device and queue, or a recorded skip.
fn gpu(test: &str) -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = match crate::instance::headless_adapter(&instance) {
        Ok(adapter) => adapter,
        Err(e) => {
            or_test_support::skip_device(test, format_args!("no wgpu adapter: {e}"));
            return None;
        }
    };
    match pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("game-shaders-test"),
        required_limits: adapter.limits(),
        ..Default::default()
    })) {
        Ok(pair) => Some(pair),
        Err(e) => {
            or_test_support::skip_device(test, format_args!("device init failed: {e}"));
            None
        }
    }
}

/// What `body` made the device refuse, if anything.
fn refused<T>(device: &wgpu::Device, body: impl FnOnce() -> T) -> (T, Option<String>) {
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let made = body();
    let validation = pollster::block_on(validation.pop());
    let internal = pollster::block_on(internal.pop());
    (made, validation.or(internal).map(|e| e.to_string()))
}

const FULL_SCREEN_TRIANGLE: &str = "
@vertex fn main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(i) / 2) * 4.0 - 1.0;
    let y = f32(i32(i) & 1) * 4.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}";

/// The first colour target of a draw as the bytes of its pixels.
fn read_back(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Vec<u8> {
    let row = 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * TARGET_SIZE),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(TARGET_SIZE),
            },
        },
        wgpu::Extent3d {
            width: TARGET_SIZE,
            height: TARGET_SIZE,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |result| {
        result.expect("the buffer maps")
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("the device finishes");
    let view = slice.get_mapped_range();
    let data = view.to_vec();
    drop(view);
    data
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_depth_stand_in_is_far_so_a_comparison_against_it_finds_nothing_in_the_way() {
    let Some((device, queue)) = gpu("a_depth_stand_in_is_far_so_a_comparison") else {
        return;
    };
    let vertex = wgsl(FULL_SCREEN_TRIANGLE);
    let fragment = wgsl(
        "@group(1) @binding(36) var shadow: texture_depth_2d;
         @group(1) @binding(17) var compare: sampler_comparison;
         @fragment fn main() -> @location(0) vec4<f32> {
             let lit = textureSampleCompare(shadow, compare, vec2<f32>(0.5), 0.5);
             return vec4<f32>(lit, lit, lit, 1.0);
         }",
    );
    let (pass, error) = refused(&device, || {
        build_pass_pipeline(&device, &vertex, Some(&fragment), &PipelineDesc::default())
    });
    assert_eq!(error, None);
    let pass = pass.expect("the pass builds");
    let groups = bind_groups(&device, &queue, &pass);
    let (targets, error) = refused(&device, || draw_triangle(&device, &queue, &pass, &groups));
    assert_eq!(error, None);
    let pixels = read_back(&device, &queue, targets[0].as_ref().unwrap());
    assert_eq!(&pixels[..4], &[255, 255, 255, 255]);
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_stand_in_buffer_is_at_least_sixteen_bytes_and_a_multiple_of_sixteen() {
    let Some((device, _queue)) = gpu("a_stand_in_buffer_is_at_least_sixteen_bytes") else {
        return;
    };
    let sizes: Vec<u64> = [0u64, 3, 16, 17, 112]
        .iter()
        .map(|size| buffer(&device, *size, wgpu::BufferUsages::UNIFORM).size())
        .collect();
    assert_eq!(sizes, vec![16, 16, 16, 32, 112]);
}

/// Two triangles that cover the target, each vertex a position and a texture coordinate.
fn full_screen_quad() -> Vec<u8> {
    let corners: [[f32; 4]; 6] = [
        [-1.0, -1.0, 0.0, 1.0],
        [1.0, -1.0, 1.0, 1.0],
        [1.0, 1.0, 1.0, 0.0],
        [-1.0, -1.0, 0.0, 1.0],
        [1.0, 1.0, 1.0, 0.0],
        [-1.0, 1.0, 0.0, 0.0],
    ];
    bytemuck::cast_slice(&corners).to_vec()
}

const TEXTURED_PAIR: (&str, &str) = (
    "struct Out { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }
     @vertex fn main(@location(0) position: vec2<f32>, @location(1) uv: vec2<f32>) -> Out {
         var out: Out;
         out.position = vec4<f32>(position, 0.0, 1.0);
         out.uv = uv;
         return out;
     }",
    "@group(1) @binding(0) var<uniform> tint: vec4<f32>;
     @group(1) @binding(1) var tex: texture_2d<f32>;
     @group(1) @binding(2) var samp: sampler;
     @fragment fn main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
         return textureSample(tex, samp, uv) * tint;
     }",
);

fn orange_texels() -> Provided {
    Provided::Texture2d {
        width: 2,
        height: 2,
        rgba: [255, 128, 0, 255].repeat(4),
        srgb: false,
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn contents_that_do_not_suit_a_resource_are_ignored_and_a_long_buffer_is_cut_to_the_buffer() {
    let Some((device, queue)) = gpu("contents_that_do_not_suit_a_resource") else {
        return;
    };
    let vertex = wgsl(TEXTURED_PAIR.0);
    let fragment = wgsl(TEXTURED_PAIR.1);
    let pass =
        build_pass_pipeline(&device, &vertex, Some(&fragment), &PipelineDesc::default()).unwrap();
    // Texels for the buffer, bytes for the texture, and far too many bytes besides
    let (groups, error) = refused(&device, || {
        bind_groups_with(
            &device,
            &queue,
            &pass,
            &mut |requirement| match requirement.resource {
                Resource::Uniform { .. } => Some(orange_texels()),
                Resource::Texture { .. } => Some(Provided::Bytes(vec![7; 4096])),
                _ => None,
            },
        )
    });
    assert_eq!(error, None);
    let (_, error) = refused(&device, || {
        draw_vertices(
            &device,
            &queue,
            &pass,
            &groups,
            &full_screen_quad(),
            6,
            TARGET_SIZE,
        )
    });
    assert_eq!(error, None);
    let (groups, error) = refused(&device, || {
        bind_groups_with(&device, &queue, &pass, &mut |requirement| {
            matches!(requirement.resource, Resource::Uniform { .. })
                .then(|| Provided::Bytes(vec![1; 4096 + 3]))
        })
    });
    assert_eq!(error, None);
    assert_eq!(groups.len(), 1);
    // Seven bytes are four, a whole word, and a write of seven would be refused
    let (_, error) = refused(&device, || {
        bind_groups_with(&device, &queue, &pass, &mut |requirement| {
            matches!(requirement.resource, Resource::Uniform { .. })
                .then(|| Provided::Bytes(vec![1; 7]))
        })
    });
    assert_eq!(error, None);
}
