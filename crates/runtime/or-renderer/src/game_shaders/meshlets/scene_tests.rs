//! Frames of a small model lit onto a target and read back: the ground under it and the light
//! from all around it.

use super::tests::{surface, SIZE};
use super::*;
use crate::game_shaders::frame::read_back;

/// A small triangle over the middle of the frame at a depth of six tenths, and under it at a
/// tenth a floor: across the whole frame, or a sliver in a corner where `floored` is not.
pub(super) fn two_levels(floored: bool) -> MeshletSurface {
    let floor: [[f32; 3]; 3] = match floored {
        true => [[-1.0, -1.0, 0.1], [3.0, -1.0, 0.1], [-1.0, 3.0, 0.1]],
        false => [[-1.0, 1.0, 0.1], [-0.9, 1.0, 0.1], [-1.0, 0.9, 0.1]],
    };
    let over: [[f32; 3]; 3] = [[-0.3, -0.3, 0.6], [0.3, -0.3, 0.6], [0.0, 0.3, 0.6]];
    let positions: Vec<u32> = (floor.iter().chain(&over))
        .flatten()
        .map(|v| v.to_bits())
        .collect();
    let mut surface = surface();
    (surface.feeds).insert(
        (0, 0),
        Feed::Bytes(bytemuck::cast_slice(&positions).to_vec()),
    );
    surface
}

/// The frames each of `skies` lights `model` onto, seen from straight above, as the bytes of
/// their pixels; none with no device.
fn frames_of(test: &str, model: MeshletSurface, skies: &[Sky]) -> Option<Vec<Vec<u8>>> {
    let seen: Vec<(Mat4, Sky)> = skies.iter().map(|sky| (Mat4::IDENTITY, *sky)).collect();
    frames_seen(test, model, &seen)
}

/// The frames each of `skies` lights `model` onto, seen by its matrix; none with no device.
fn frames_seen(test: &str, model: MeshletSurface, skies: &[(Mat4, Sky)]) -> Option<Vec<Vec<u8>>> {
    frames_stated(test, model, skies, |_, _, _| {})
}

/// The frames each of `skies` lights `model` onto, seen by its matrix, `state` handed the scene
/// before each with the frame's number; none with no device.
pub(super) fn frames_stated(
    test: &str,
    model: MeshletSurface,
    skies: &[(Mat4, Sky)],
    mut state: impl FnMut(&mut MeshletScene, &wgpu::Queue, usize),
) -> Option<Vec<Vec<u8>>> {
    frames_on(test, model, skies, |scene, (_, queue), at| {
        state(scene, queue, at)
    })
}

/// [`frames_stated`], `state` handed the device as well.
pub(super) fn frames_on(
    test: &str,
    model: MeshletSurface,
    skies: &[(Mat4, Sky)],
    mut state: impl FnMut(&mut MeshletScene, (&wgpu::Device, &wgpu::Queue), usize),
) -> Option<Vec<Vec<u8>>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = match crate::instance::headless_adapter(&instance) {
        Ok(adapter) => adapter,
        Err(e) => {
            or_test_support::skip_device(test, format_args!("no wgpu adapter: {e}"));
            return None;
        }
    };
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("meshlet-scene-test"),
        required_limits: adapter.limits(),
        ..Default::default()
    }))
    .ok()?;
    let frame = Target {
        colour: wgpu::TextureFormat::Rgba8Unorm,
        depth: DEPTH,
        depth_compare: wgpu::CompareFunction::GreaterEqual,
        blend: None,
        colour_attachments: Some(1),
    };
    let size = (SIZE, SIZE);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut pipelines = MeshletPipelines::default();
    let surfaces = [model];
    let mut scene = loop {
        let scene = MeshletScene::prepare(&device, &queue, &mut pipelines, &surfaces, size, &frame);
        match scene.expect("the scene prepares") {
            Some(scene) => {
                super::tests::light(&device, &queue, &scene);
                break scene;
            }
            None => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    };
    let colour = render_target(
        &device,
        "frame",
        size,
        frame.colour,
        wgpu::TextureUsages::COPY_SRC,
    );
    let depth = render_target(&device, "depth", size, DEPTH, wgpu::TextureUsages::empty());
    let mut frames = Vec::new();
    for (at, (view_proj, sky)) in skies.iter().enumerate() {
        state(&mut scene, (&device, &queue), at);
        let lighting = Lighting {
            view_proj: *view_proj,
            sky: *sky,
            camera: Vec3::new(0.0, 0.0, 4.0),
        };
        scene.update(&queue, &lighting);
        let mut encoder = device.create_command_encoder(&Default::default());
        scene.record_targets(&mut encoder, |_, _| {});
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &colour,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            scene.record(&mut pass);
        }
        queue.submit([encoder.finish()]);
        frames.push(read_back(&device, &queue, colour.texture(), frame.colour, SIZE).bytes);
    }
    let refused = pollster::block_on(validation.pop()).map(|e| e.to_string());
    assert_eq!(refused, None);
    Some(frames)
}

/// The pixel of `frame` that shows the place (`x`, `y`) of the clip space.
fn seen_at(frame: &[u8], (x, y): (f32, f32)) -> [u8; 4] {
    let (px, py) = (
        ((x + 1.0) / 2.0 * SIZE as f32) as usize,
        ((1.0 - y) / 2.0 * SIZE as f32) as usize,
    );
    let at = (py * SIZE as usize + px) * 4;
    [frame[at], frame[at + 1], frame[at + 2], frame[at + 3]]
}

/// A white light that leans towards +x, and nothing from the sky.
pub(super) fn leaning() -> Sky {
    Sky {
        towards: Vec3::new(0.6, 0.0, 0.8),
        sun: Vec3::splat(std::f32::consts::PI),
        sky: Vec3::ZERO,
        ground: Vec3::ZERO,
        exposure: 1.0,
        tone: None,
        scene: Scene::default(),
    }
}

/// The box the two levels fill.
pub(super) const BOX: (Vec3, Vec3) = (Vec3::new(-1.0, -1.0, 0.1), Vec3::new(1.0, 1.0, 0.6));
/// Two places of the floor beside the triangle, where the camera sees it.
const BESIDE: (f32, f32) = (-0.5, -0.2);
const OPEN: (f32, f32) = (0.6, -0.2);

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_ground_laid_under_the_model_is_lit_where_no_surface_is() {
    let mut boxed = leaning();
    boxed.scene.bounds = Some(BOX);
    let mut laid = boxed;
    laid.scene.laid = Some(Vec3::splat(0.5));
    let Some(frames) = frames_of(
        "a_ground_laid_under_the_model",
        two_levels(false),
        &[boxed, laid],
    ) else {
        return;
    };
    let (bare, ground) = (&frames[0], &frames[1]);
    // No floor of the model's own: nothing is drawn beside the triangle until a ground is laid.
    assert_eq!(seen_at(bare, OPEN), [0; 4]);
    assert_eq!(seen_at(bare, BESIDE), [0; 4]);
    let lit = seen_at(ground, OPEN);
    assert!(
        lit[0] > 60 && lit[0] == lit[1] && lit[1] == lit[2] && lit[3] == 255,
        "a grey ground in the light: {lit:?}"
    );
    // The model is drawn over its ground as it was without.
    assert_eq!(seen_at(ground, (0.0, -0.1)), seen_at(bare, (0.0, -0.1)));
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_probe_s_nine_numbers_light_the_floor_as_the_sky_they_were_gathered_of() {
    // No sun. A sky and a ground of one dim colour every way, as two colours and as a probe's
    // nine numbers: the floor, which faces up, is lit alike by both.
    let dim = 0.08;
    let unlit = Sky {
        sun: Vec3::ZERO,
        ..leaning()
    };
    let two = Sky {
        sky: Vec3::splat(dim),
        ground: Vec3::splat(dim),
        ..unlit
    };
    // One colour every way is the first number alone: that colour by the angle of the sphere,
    // weighed as the first number weighs.
    let mut nine = [Vec3::ZERO; 9];
    nine[0] = Vec3::splat(dim * 0.282_095 * 4.0 * std::f32::consts::PI);
    let mut probed = unlit;
    probed.scene.around = Some(nine);
    let Some(frames) = frames_of(
        "a_probe_s_nine_numbers_light_the_floor",
        two_levels(true),
        &[two, probed, unlit],
    ) else {
        return;
    };
    let (by_two, by_nine) = (seen_at(&frames[0], OPEN), seen_at(&frames[1], OPEN));
    assert!(by_two[0] > 30, "{by_two:?}");
    assert!(
        by_two[0].abs_diff(by_nine[0]) <= 2,
        "{by_two:?} {by_nine:?}"
    );
    assert_eq!(
        seen_at(&frames[2], OPEN)[..3],
        [0; 3],
        "no numbers, no light"
    );
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn each_of_a_probe_s_nine_numbers_lights_a_floor_that_leans_along_every_axis() {
    // A floor of every colour whose pixel stage states a normal that leans along each axis, so
    // that every one of the nine numbers weighs on it: 3040 and 2606 of 4095 across the
    // octahedron, unpacked as the resolve unpacks them.
    let e = Vec3::new(3040.0, 2606.0, 0.0) / 2047.5 - Vec3::new(1.0, 1.0, 0.0);
    let n = Vec3::new(e.x, e.y, 1.0 - e.x.abs() - e.y.abs()).normalize();
    assert!(n.min_element() > 0.35 && n.x - n.y > 0.3, "{n:?}");
    let upright = "2047u | (2047u << 12u)";
    assert!(super::tests::PIXEL.contains(upright));
    let pixel = super::tests::PIXEL.replace(upright, "3040u | (2606u << 12u)");
    let mut floor = two_levels(true);
    floor.fragment = Arc::new(naga::front::wgsl::parse_str(&pixel).expect("the WGSL parses"));
    let white = Image {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
        srgb: false,
    };
    (floor.feeds).insert((1, 1), Feed::Textures(vec![Some(Arc::new(white))]));
    // Nine numbers that each differ from every other, in an order of its own in each colour.
    let reds = [0.80, 0.10, 0.40, 0.25, 0.55, 0.05, 0.45, 0.30, 0.15];
    let greens = [0.70, 0.35, 0.05, 0.50, 0.15, 0.40, 0.10, 0.55, 0.25];
    let blues = [0.90, 0.20, 0.30, 0.05, 0.45, 0.25, 0.60, 0.10, 0.50];
    let every: [Vec3; 9] =
        std::array::from_fn(|at| Vec3::new(reds[at], greens[at], blues[at]) * 0.35);
    // What falls on the floor of them is worked out here, and the frame they light is the one
    // that light gives as a first number alone, which the same every way is.
    let fallen = falls_on(&every, n);
    assert!(fallen.min_element() > 0.2, "{fallen:?}");
    let mut alone = [Vec3::ZERO; 9];
    alone[0] = fallen / 0.886_227;
    // The same nine with two of them changed over, as a slip of a row would have them.
    let mut slipped = every;
    slipped.swap(5, 7);
    let probed = |nine: [Vec3; 9]| {
        let mut sky = Sky {
            sun: Vec3::ZERO,
            ..leaning()
        };
        sky.scene.around = Some(nine);
        sky
    };
    let Some(frames) = frames_of(
        "each_of_a_probe_s_nine_numbers_lights_a_floor",
        floor,
        &[probed(every), probed(alone), probed(slipped)],
    ) else {
        return;
    };
    let (by_nine, by_one) = (seen_at(&frames[0], OPEN), seen_at(&frames[1], OPEN));
    assert!(by_nine[..3].iter().all(|c| *c > 30), "{by_nine:?}");
    for c in 0..3 {
        assert!(
            by_nine[c].abs_diff(by_one[c]) <= 1,
            "{by_nine:?} {by_one:?}"
        );
    }
    assert_ne!(seen_at(&frames[2], OPEN), by_nine, "two rows changed over");
}
