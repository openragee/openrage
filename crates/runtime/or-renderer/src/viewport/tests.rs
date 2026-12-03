use super::*;

#[test]
fn a_target_past_the_texture_limit_is_scaled_down_keeping_its_aspect() {
    assert_eq!(fit_texture_limit(1920, 1009, 8192), (1920, 1009));
    assert_eq!(fit_texture_limit(1920, 9886, 8192), (1591, 8192));
    assert_eq!(fit_texture_limit(20000, 100, 8192), (8192, 40));
    assert_eq!(fit_texture_limit(100000, 1, 8192), (8192, 1));
}

#[test]
fn perspective_is_reverse_z() {
    let cam = OrbitCamera::default();
    let proj = cam.view_proj(1.0);
    let near_pos = cam.eye() + (cam.target - cam.eye()).normalize() * cam.near;
    let near_clip = proj * glam::Vec4::new(near_pos.x, near_pos.y, near_pos.z, 1.0);
    let near_ndc_z = near_clip.z / near_clip.w;
    assert!(
        (near_ndc_z - 1.0).abs() < 1e-3,
        "reverse-Z should map the near plane to NDC z = 1.0, got {near_ndc_z}"
    );

    let far_pos = cam.eye() + (cam.target - cam.eye()).normalize() * cam.far;
    let far_clip = proj * glam::Vec4::new(far_pos.x, far_pos.y, far_pos.z, 1.0);
    let far_ndc_z = far_clip.z / far_clip.w;
    assert!(
        far_ndc_z.abs() < 1e-3,
        "reverse-Z should map the far plane to NDC z = 0.0, got {far_ndc_z}"
    );
}

pub(super) fn bytes_test_device(what: &str) -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::all(),
        flags: wgpu::InstanceFlags::default(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
        backend_options: wgpu::BackendOptions::default(),
        display: None,
    });
    let adapter = match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        force_fallback_adapter: crate::instance::software_asked(),
        ..Default::default()
    })) {
        Ok(a) => a,
        Err(e) => {
            or_test_support::skip_device(what, format_args!("no wgpu adapter: {e}"));
            return None;
        }
    };
    match pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("bytes-test"),
        // The stages of a frame are timed where the device can, as the app's is
        required_features: adapter.features() & crate::gpu_timer::FEATURES,
        required_limits: wgpu::Limits {
            max_bind_groups: 5,
            ..wgpu::Limits::default()
        },
        experimental_features: wgpu::ExperimentalFeatures::default(),
        memory_hints: wgpu::MemoryHints::default(),
        trace: wgpu::Trace::Off,
    })) {
        Ok(p) => Some(p),
        Err(e) => {
            or_test_support::skip_device(what, format_args!("device init failed: {e}"));
            None
        }
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn lines_drawn_in_front_show_through_a_mesh_nearer_the_camera() {
    const WHAT: &str = "lines_drawn_in_front_show_through_a_mesh_nearer_the_camera";
    const RED: [u8; 4] = [255, 0, 0, 255];
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = ViewportRenderer::new(&device, &queue, format, 64, 64);
    let camera = OrbitCamera {
        yaw: 0.0,
        pitch: 0.0,
        distance: 5.0,
        ..OrbitCamera::default()
    };
    // A square facing the camera, nearer it than the line through the middle of the view.
    let corners = [
        [1.0, -1.0, -1.0],
        [1.0, 1.0, -1.0],
        [1.0, 1.0, 1.0],
        [1.0, -1.0, 1.0],
    ];
    let vertices = corners.map(|at| MeshVertex::new(at, [1.0, 0.0, 0.0], [0.0, 0.0]));
    let buffer = |contents: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    renderer.set_meshes(vec![MeshDraw {
        bump: false,
        vertex_buffer: buffer(bytemuck::cast_slice(&vertices), wgpu::BufferUsages::VERTEX),
        index_buffer: buffer(
            bytemuck::cast_slice(&[0u32, 1, 2, 0, 2, 3]),
            wgpu::BufferUsages::INDEX,
        ),
        index_count: 6,
        texture_bind_group: None,
    }]);
    let line = [
        LineVertex::new([0.0, 0.0, -0.5], [1.0, 0.0, 0.0, 1.0]),
        LineVertex::new([0.0, 0.0, 0.5], [1.0, 0.0, 0.0, 1.0]),
    ];
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 256,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    // Whether the middle row, across the line, shows it.
    let mut shows_the_line = |in_front: usize| {
        renderer.set_lines(&device, &queue, &line, in_front);
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.render(&mut encoder, &queue, &camera, ShadingMode::Solid);
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &renderer.targets.colour,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 28, y: 32, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(1),
                },
            },
            wgpu::Extent3d {
                width: 8,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(std::iter::once(encoder.finish()));
        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        let shown = slice.get_mapped_range()[..32]
            .as_chunks::<4>()
            .0
            .contains(&RED);
        readback.unmap();
        shown
    };
    assert!(!shows_the_line(0), "the square hides the line behind it");
    assert!(shows_the_line(2), "a line drawn in front is hidden");
}

/// Every pixel of the viewport, row by row, after `renderer` draws in `mode`: its width is a multiple of 64, so a row is a whole number of copy rows.
fn image_after(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &ViewportRenderer,
    camera: &OrbitCamera,
    mode: ShadingMode,
) -> Vec<[u8; 4]> {
    let (width, height) = renderer.size();
    let row = width * 4;
    assert_eq!(row % wgpu::COPY_BYTES_PER_ROW_ALIGNMENT, 0);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * height),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(&mut encoder, queue, camera, mode);
    encoder.copy_texture_to_buffer(
        renderer.targets.colour.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(std::iter::once(encoder.finish()));
    let slice = readback.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    });
    let pixels = slice
        .get_mapped_range()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| [p[0], p[1], p[2], p[3]])
        .collect();
    readback.unmap();
    pixels
}

/// The colour of the middle pixel after `renderer` draws in `mode`.
fn middle_pixel(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &ViewportRenderer,
    camera: &OrbitCamera,
    mode: ShadingMode,
) -> [u8; 4] {
    let image = image_after(device, queue, renderer, camera, mode);
    let (width, height) = renderer.size();
    image[(height / 2 * width + width / 2) as usize]
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn water_reads_the_frame_behind_it_and_how_far_that_lies_and_is_prepared_again_with_the_targets() {
    use crate::game_shaders::deferred::HDR_FORMAT;
    use crate::game_shaders::frame::read_back;
    use crate::game_shaders::mesh::{Coverage, Image, Material, Surface};
    use crate::game_shaders::synthetic::quad;
    const WHAT: &str = "water_reads_the_frame_behind_it";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let water = Material {
        effect: "water_shallow".into(),
        coverage: Coverage::Blended,
        ..Material::default()
    };
    let white = Image {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
        srgb: false,
    };
    let ground = Material {
        effect: "default".into(),
        textures: [("DiffuseSampler".to_string(), white)].into(),
        ..Material::default()
    };
    let camera = OrbitCamera {
        pitch: 1.5,
        distance: 5.0,
        ..OrbitCamera::default()
    };
    let mut renderer =
        ViewportRenderer::new(&device, &queue, wgpu::TextureFormat::Rgba8UnormSrgb, 64, 64);
    // The pixel a point of the floor beside the water is drawn at
    let projection = perspective_reverse_z_rh(camera.fov_y, 1.0, camera.near, camera.far);
    let clip = projection * camera.view() * glam::Vec4::new(0.0, 1.6, -1.0, 1.0);
    let (x, y) = (clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5);
    let beside = (y * 64.0) as usize * 64 + (x * 64.0) as usize;
    // What the water reads after it draws `surfaces`: the light beside it and the distance at its middle
    let read = |renderer: &mut ViewportRenderer, surfaces: &[(Surface, Material)]| {
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        renderer
            .prepare_deferred(&device, &queue, &pack, surfaces)
            .expect("the scene is prepared");
        renderer.prepare_game_frame(&device, &queue);
        middle_pixel(&device, &queue, renderer, &camera, ShadingMode::Shaded);
        let error = pollster::block_on(validation.pop());
        assert!(error.is_none(), "{error:?}");
        let frame = renderer.deferred.frame.as_ref().expect("the frame is made");
        let half = |bytes: &[u8], at: usize| {
            or_io::half::half_to_f32(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
        };
        let light = read_back(
            &device,
            &queue,
            frame.refraction.as_ref().expect("a copy is made").texture(),
            HDR_FORMAT,
            64,
        );
        let depth = read_back(
            &device,
            &queue,
            frame
                .passes
                .half_depth()
                .expect("the depth is made")
                .texture(),
            wgpu::TextureFormat::R16Float,
            32,
        );
        // The light beside the water, where nothing hides it, and the distance at the middle, where the water lies over the ground
        (
            half(&light.bytes, beside * 8),
            half(&depth.bytes, (16 * 32 + 16) * 2),
        )
    };
    let (alone_light, alone_depth) = read(&mut renderer, &[(quad(0.0), water.clone())]);
    // A floor three times as wide as the water, which shows beside it
    let mut floor = quad(-1.0);
    for at in &mut floor.positions {
        at[0] *= 3.0;
        at[1] *= 3.0;
    }
    let behind = [(quad(0.0), water.clone()), (floor, ground)];
    let (light, depth) = read(&mut renderer, &behind);
    // The ground is lit and is what lies behind the water there, and the nearest thing along the view is the ground
    assert!(light > alone_light + 0.05, "{light} against {alone_light}");
    let expected = -(camera.view() * glam::Vec4::new(0.0, 0.0, -1.0, 1.0)).z;
    assert!(
        (depth - expected).abs() < 0.03 * expected,
        "{depth} against {expected} metres"
    );
    assert!(
        alone_depth > depth,
        "nothing there is further than the ground"
    );
    // What it reflects is the map of the sky the frame is lit by, not a colour of its own
    let dressed = renderer.dress_water(&device, &queue, &behind);
    let reflected = dressed[0].1.views["ReflectionSampler"].texture();
    let sky = renderer.deferred.frame.as_ref().expect("the frame is made");
    assert_eq!(reflected, sky.reflection.view().texture());
    // How thick it lies is what the fog pass wrote beside the colour, and how much a ray reflects is the game's curve
    let thick = dressed[0].1.views["LightingSampler"].texture();
    assert_eq!(thick, sky.fog_sink.as_ref().expect("a sink").texture());
    let curve = dressed[0].1.views["BlendSampler"].texture();
    assert_eq!(
        (curve.width(), curve.height()),
        (crate::game_shaders::water::BLEND_WIDTH as u32, 1)
    );
    // The ripples and the foam of the install are bound where it gives them, the second ripple map to both samplers the game reads it by, and a scene that holds water is asked to be prepared again to read them
    for name in [
        "StaticBumpSampler",
        "WaterBumpSampler",
        "WaterBumpSampler2",
        "StaticFoamSampler",
    ] {
        assert!(!dressed[0].1.views.contains_key(name), "{name}");
    }
    let map = |side: u32| crate::game_shaders::mesh::Image {
        width: side,
        height: side,
        rgba: vec![128; (side * side * 4) as usize],
        srgb: false,
    };
    renderer.set_water_textures(crate::game_shaders::water::WaterTextures {
        bump: Some(map(4)),
        bump2: Some(map(2)),
        foam: Some(map(8)),
        ..Default::default()
    });
    assert!(renderer.deferred_needs_prepare());
    let rippled = renderer.dress_water(&device, &queue, &behind);
    let side = |name: &str| rippled[0].1.views[name].texture().width();
    assert_eq!(
        [
            side("StaticBumpSampler"),
            side("WaterBumpSampler"),
            side("WaterBumpSampler2"),
            side("StaticFoamSampler")
        ],
        [4, 2, 2, 8]
    );
    renderer
        .prepare_deferred(&device, &queue, &pack, &behind)
        .expect("the scene is prepared with them");
    // The copy is of the size of the frame, so a frame of another size has the scene made again
    assert!(!renderer.deferred_needs_prepare());
    renderer.resize(&device, 128, 64);
    assert!(renderer.deferred_needs_prepare());
    renderer
        .prepare_deferred(&device, &queue, &pack, &behind)
        .expect("the scene is prepared again");
    assert!(!renderer.deferred_needs_prepare());
    let frame = renderer.deferred.frame.as_ref().expect("the frame is made");
    let size = frame
        .refraction
        .as_ref()
        .expect("a copy is made")
        .texture()
        .size();
    assert_eq!((size.width, size.height), (128, 64));
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_skinned_surface_is_drawn_in_the_pose_it_is_given_through_the_bones_it_is_weighted_to() {
    use crate::game_shaders::mesh::{Image, Material};
    use crate::game_shaders::synthetic::quad;
    const WHAT: &str = "a_skinned_surface_is_drawn_in_the_pose_it_is_given";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    // A floor weighted wholly to a bone far down the skeleton
    let mut floor = quad(0.0);
    floor.skinned = true;
    floor.joints = vec![[9, 0, 0, 0]; 4];
    // Another skinned surface, far out of the view, weighted to a bone before it: the floor's bone is the second of the table, as a bone of a ped is
    let mut spare = quad(1.0e4);
    spare.skinned = true;
    spare.joints = vec![[3, 0, 0, 0]; 4];
    spare.weights = vec![[1.0, 0.0, 0.0, 0.0]; 4];
    floor.weights = vec![[1.0, 0.0, 0.0, 0.0]; 4];
    let white = Image {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
        srgb: false,
    };
    let material = Material {
        effect: "default".into(),
        textures: [("DiffuseSampler".to_string(), white)].into(),
        ..Material::default()
    };
    let camera = OrbitCamera {
        pitch: 1.5,
        distance: 5.0,
        ..OrbitCamera::default()
    };
    let mut renderer =
        ViewportRenderer::new(&device, &queue, wgpu::TextureFormat::Rgba8UnormSrgb, 64, 64);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    renderer
        .prepare_deferred(
            &device,
            &queue,
            &pack,
            &[(floor, material.clone()), (spare, material)],
        )
        .expect("the scene is prepared");
    renderer.prepare_game_frame(&device, &queue);
    let middle = |renderer: &ViewportRenderer| {
        middle_pixel(&device, &queue, renderer, &camera, ShadingMode::Shaded)
    };
    // At rest the floor lies under the middle of the view, and the same under a pose that leaves its bone where it is
    let rest = middle(&renderer);
    // A pose is not a change of the targets: whoever shows the frame registers its texture anew when they are made again, and a pose moves every frame of a clip
    renderer.take_dirty();
    renderer.set_skin(vec![glam::Mat4::IDENTITY; 10]);
    assert_eq!(middle(&renderer), rest);
    assert!(
        !renderer.take_dirty(),
        "a pose flagged the targets as made again"
    );
    // A pose that carries its bone a hundred metres off carries the floor with it, and leaves the view empty
    let mut pose = vec![glam::Mat4::IDENTITY; 10];
    pose[9] = glam::Mat4::from_translation(glam::Vec3::new(100.0, 0.0, 0.0));
    renderer.set_skin(pose);
    let moved = middle(&renderer);
    let error = pollster::block_on(validation.pop());
    assert!(error.is_none(), "{error:?}");
    assert_ne!(moved, rest, "the floor stayed where it was");
    // A pose that turns the bone a quarter and moves it half a metre draws what the same turn and move of the floor's own corners draw
    let turn = glam::Mat4::from_translation(glam::Vec3::new(0.5, 0.25, 0.0))
        * glam::Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2);
    let mut pose = vec![glam::Mat4::IDENTITY; 10];
    pose[9] = turn;
    renderer.set_skin(pose);
    let posed = image_after(&device, &queue, &renderer, &camera, ShadingMode::Shaded);
    let mut carried = quad(0.0);
    for at in &mut carried.positions {
        *at = turn.transform_point3((*at).into()).into();
    }
    carried.normals = vec![turn.transform_vector3(glam::Vec3::Z).into(); 4];
    let mut still =
        ViewportRenderer::new(&device, &queue, wgpu::TextureFormat::Rgba8UnormSrgb, 64, 64);
    let plain = Material {
        effect: "default".into(),
        textures: [(
            "DiffuseSampler".to_string(),
            Image {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
                srgb: false,
            },
        )]
        .into(),
        ..Material::default()
    };
    still
        .prepare_deferred(&device, &queue, &pack, &[(carried, plain)])
        .expect("the carried floor is prepared");
    still.prepare_game_frame(&device, &queue);
    let expected = image_after(&device, &queue, &still, &camera, ShadingMode::Shaded);
    assert_eq!(
        posed, expected,
        "the pose does not carry the floor as a turn and a move does"
    );
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn the_sun_shadows_a_surface_below_a_raised_one_in_shaded_until_shadows_are_set_off() {
    use crate::game_shaders::mesh::{Image, Material};
    use crate::game_shaders::synthetic::quad;
    let test = "the_sun_shadows_a_surface_below_a_raised_one";
    let Some((device, queue)) = bytes_test_device(test) else {
        return;
    };
    let Ok(root) = std::env::var("OPENRAGE_GAME_PACK") else {
        or_test_support::skip_install(test, format_args!("OPENRAGE_GAME_PACK names no pack"));
        return;
    };
    let pack = Arc::new(crate::game_shaders::pack::GamePack::open(root).expect("the pack opens"));
    let mut renderer =
        ViewportRenderer::new(&device, &queue, wgpu::TextureFormat::Rgba8UnormSrgb, 64, 64);
    let white = Image {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
        srgb: false,
    };
    let material = Material {
        effect: "default".into(),
        textures: [("DiffuseSampler".to_string(), white)].into(),
        ..Material::default()
    };
    // A floor, and a top over half of it that the sun, travelling across and down, throws a shadow of onto the floor beside it.
    let (mut floor, mut top) = (quad(0.0), quad(1.0));
    top.positions = vec![
        [-0.5, -1.0, 1.0],
        [0.5, -1.0, 1.0],
        [0.5, 1.0, 1.0],
        [-0.5, 1.0, 1.0],
    ];
    for surface in [&mut floor, &mut top] {
        surface.indices.extend([0, 2, 1, 0, 3, 2]);
    }
    renderer
        .prepare_deferred(
            &device,
            &queue,
            &pack,
            &[(floor, material.clone()), (top, material)],
        )
        .expect("the deferred passes prepare");
    renderer.set_game_sun(Some(Vec3::new(1.0, 0.0, 2.0).normalize()));
    let camera = OrbitCamera {
        yaw: 0.0,
        pitch: std::f32::consts::FRAC_PI_2 - 0.2,
        ..OrbitCamera::default()
    };
    let picture = |renderer: &ViewportRenderer| {
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.render(&mut encoder, &queue, &camera, ShadingMode::Shaded);
        queue.submit([encoder.finish()]);
        let (size, _) = renderer.size();
        crate::game_shaders::frame::read_back(
            &device,
            &queue,
            renderer.colour_texture(),
            renderer.colour_format,
            size,
        )
        .bytes
    };
    let shadowed = picture(&renderer);
    renderer.set_shadows(false);
    let bare = picture(&renderer);
    let differing = shadowed
        .chunks(4)
        .zip(bare.chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        differing > 16,
        "the shadow on the floor is drawn, and setting shadows off takes it away: {differing} pixels differ"
    );
    renderer.set_shadows(true);
    assert_eq!(
        picture(&renderer),
        shadowed,
        "shadows on again is the frame as it was"
    );
}

/// `manifest` with the state numbered `state` of the first pass of `technique` of `effect` set to `value`.
pub(super) fn stating(
    manifest: &or_io::gta5::shaders::spirv_pack::SpirvPack,
    (effect, technique): (&str, &str),
    (state, value): (u32, u32),
) -> or_io::gta5::shaders::spirv_pack::SpirvPack {
    use or_io::gta5::shaders::spirv_pack::RenderState;
    let mut manifest = manifest.clone();
    let pass = (manifest.effects.iter_mut())
        .find(|e| e.name == effect)
        .and_then(|e| e.techniques.iter_mut().find(|t| t.name == technique))
        .and_then(|t| t.passes.first_mut())
        .unwrap_or_else(|| panic!("the pack has no pass of {technique} of {effect}"));
    match pass.states.iter_mut().find(|s| s.state == state) {
        Some(stated) => stated.value = value,
        None => pass.states.push(RenderState { state, value }),
    }
    manifest
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_state_taken_from_the_pass_leaves_the_shaded_frame_as_it_was_and_flipped_in_the_manifest_changes_it(
) {
    use crate::game_shaders::mesh::scene::TAKEN;
    use crate::game_shaders::mesh::{Coverage, Image, Material, Surface};
    use crate::game_shaders::pack::GamePack;
    use crate::game_shaders::states::Taken;
    use crate::game_shaders::synthetic::quad;
    use or_io::gta5::shaders::render_state as rs;
    const WHAT: &str = "a_state_taken_from_the_pass_leaves_the_shaded_frame_as_it_was";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    // An effect whose pass of the G-buffer states what the scene takes: it says it culls no face
    const TWO_SIDED: (&str, &str) = ("trees_lod2", "deferred_draw");
    let stated = (pack.manifest().effects.iter())
        .find(|e| e.name == TWO_SIDED.0)
        .and_then(|e| e.techniques.iter().find(|t| t.name == TWO_SIDED.1))
        .and_then(|t| t.passes.first())
        .and_then(|pass| pass.states.iter().find(|s| s.state == rs::CULLMODE))
        .map(|state| state.value);
    assert_eq!(stated, Some(1), "the pass says it culls no face");
    const { assert!(TAKEN.cull) };

    let white = Image {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
        srgb: false,
    };
    let of = |effect: &str, coverage: Coverage| Material {
        effect: effect.into(),
        coverage,
        textures: [("DiffuseSampler".to_string(), white.clone())].into(),
        ..Material::default()
    };
    // A quad of half the size, moved aside
    let small = |z: f32, x: f32, y: f32| {
        let mut quad = quad(z);
        for at in &mut quad.positions {
            at[0] = at[0] * 0.5 + x;
            at[1] = at[1] * 0.5 + y;
        }
        quad
    };
    let mut floor = quad(-1.0);
    for at in &mut floor.positions {
        at[0] *= 3.0;
        at[1] *= 3.0;
    }
    let surfaces: Vec<(Surface, Material)> = vec![
        (floor, of("default", Coverage::Opaque)),
        (small(0.0, -0.8, 0.0), of(TWO_SIDED.0, Coverage::Opaque)),
        // Two that blend over the lit frame, by a pass that states its blend and its depth, of which the scene takes neither
        (
            small(0.5, 0.8, 0.0),
            of("emissive_additive_alpha", Coverage::Blended),
        ),
        (
            small(0.2, 0.8, 0.4),
            of("emissive_additive_alpha", Coverage::Blended),
        ),
    ];
    let camera = OrbitCamera {
        pitch: 1.5,
        distance: 5.0,
        ..OrbitCamera::default()
    };
    // The frame of the surfaces by `pack`, its scenes taking `taken` where one is given and what a frame is drawn with where none is
    let frame = |pack: &GamePack, taken: Option<Taken>| {
        let mut renderer =
            ViewportRenderer::new(&device, &queue, wgpu::TextureFormat::Rgba8UnormSrgb, 64, 64);
        if let Some(taken) = taken {
            renderer.take_states(taken);
        }
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let (drawn, left_out) = renderer
            .prepare_deferred(&device, &queue, pack, &surfaces)
            .expect("the scene is prepared");
        assert_eq!((drawn, &left_out[..]), (surfaces.len(), &[][..]));
        renderer.prepare_game_frame(&device, &queue);
        let image = image_after(&device, &queue, &renderer, &camera, ShadingMode::Shaded);
        let error = pollster::block_on(validation.pop());
        assert!(error.is_none(), "{error:?}");
        image
    };
    let differing = |a: &[[u8; 4]], b: &[[u8; 4]]| a.iter().zip(b).filter(|(a, b)| a != b).count();

    // By hand: nothing taken from what the passes state
    let by_hand = frame(&pack, Some(Taken::NONE));
    assert_eq!(
        differing(&by_hand, &frame(&pack, Some(Taken::NONE))),
        0,
        "a frame is the same twice"
    );
    let first = by_hand[0];
    assert!(
        by_hand.iter().any(|pixel| *pixel != first),
        "the frame shows something"
    );
    // As a frame is drawn: the states taken are the ones the passes state, and they are what was set by hand
    let as_drawn = frame(&pack, None);
    assert_eq!(
        differing(&as_drawn, &by_hand),
        0,
        "taking what the passes state changed the frame"
    );

    // A face culled in the manifest goes from the frame: of the two faces the quad shows one
    let culling = |face: u32, taken: Option<Taken>| {
        let flipped = pack.with_manifest(stating(pack.manifest(), TWO_SIDED, (rs::CULLMODE, face)));
        differing(&frame(&flipped, taken), &by_hand)
    };
    let (front, back) = (culling(2, None), culling(3, None));
    assert!(
        (front == 0) != (back == 0),
        "culling a face changed {front} and {back} pixels"
    );
    assert_eq!(
        culling(2, Some(Taken::NONE)) + culling(3, Some(Taken::NONE)),
        0,
        "by hand it is not read"
    );
}

/// The scene the plain modes of a drawable are compared over: a tilted square with a vertex colour that varies across it, a map whose texels are whole, half and thin, and a second square in front with a pull towards the camera.
fn plain_scene(device: &wgpu::Device, queue: &wgpu::Queue, renderer: &mut ViewportRenderer) {
    let buffer = |contents: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 2,
                height: 2,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &[
            255, 64, 32, 255, 32, 255, 64, 128, 64, 32, 255, 40, 200, 180, 90, 255,
        ],
    );
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let map = Arc::new(device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &renderer.material_bind_group_layout(),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &texture.create_view(&Default::default()),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    }));
    // A square in the plane x = `at`, its normals leaning apart so that the light varies across it.
    let square = |at: f32, half: f32, bias: f32| {
        let corners = [[-1.0f32, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
        corners.map(|[y, z]| {
            MeshVertex::new_coloured(
                [at, y * half, z * half],
                [1.0, y * 0.4, z * 0.3],
                [y * 0.5 + 0.5, z * 0.5 + 0.5],
                [0.6 + y * 0.3, 0.7, 0.5 - z * 0.3, 0.9 + y * 0.1],
            )
            .with_depth_bias(bias)
        })
    };
    let draw = |vertices: [MeshVertex; 4], bump: bool| MeshDraw {
        bump,
        vertex_buffer: buffer(bytemuck::cast_slice(&vertices), wgpu::BufferUsages::VERTEX),
        index_buffer: buffer(
            bytemuck::cast_slice(&[0u32, 1, 2, 0, 2, 3]),
            wgpu::BufferUsages::INDEX,
        ),
        index_count: 6,
        texture_bind_group: Some(Arc::clone(&map)),
    };
    renderer.set_meshes(vec![
        draw(square(0.0, 1.5, 0.0), false),
        draw(square(0.5, 0.6, 1.0), false),
        // The same map read as a normal map, on a square of its own beside them.
        draw(
            square(0.25, 0.4, 0.0).map(|mut v| {
                v.position[1] += 2.2;
                v
            }),
            true,
        ),
    ]);
}

/// The program the plain modes of a drawable were drawn by while a world had another: kept to hold the one program of both to the pictures it drew.
const A_DRAWABLES_OWN_PROGRAM_AS_IT_WAS: &str = r#"
struct Camera {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    camera_pos_ws: vec4<f32>,
    camera_misc: vec4<f32>,
    key_light: vec4<f32>,
};
@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var diffuse_tex: texture_2d<f32>;
@group(1) @binding(1) var diffuse_smp: sampler;

struct VsIn {
    @location(0) position:   vec3<f32>,
    @location(1) normal:     vec3<f32>,
    @location(2) uv:         vec2<f32>,
    @location(3) colour:     vec4<f32>,
    @location(4) depth_bias: f32,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) colour: vec4<f32>,
    @location(3) world_pos: vec3<f32>,
};

// regression that a constant-NDC bias kept reproducing.
// The renderer pairs this scheme with a *reverse-Z* depth buffer
// (see `perspective_reverse_z_rh` in the host code), which gives
const BIAS_MAX_PULL: f32 = 0.05;
const BIAS_DIST_SCALE: f32 = 0.002;

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    let to_camera = camera.camera_pos_ws.xyz - in.position;
    let dist_to_cam = length(to_camera);
    let view_dir = to_camera / max(dist_to_cam, 1e-6);
    let pull_metres = in.depth_bias * min(BIAS_MAX_PULL, dist_to_cam * BIAS_DIST_SCALE);
    let biased_pos = in.position + view_dir * pull_metres;
    out.clip_pos = camera.view_proj * vec4<f32>(biased_pos, 1.0);
    out.world_normal = in.normal;
    out.uv = in.uv;
    out.colour = in.colour;
    out.world_pos = in.position;
    return out;
}

fn shaded_normal(world_normal: vec3<f32>, front_facing: bool) -> vec3<f32> {
    if (front_facing) {
        return world_normal;
    }
    return -world_normal;
}

fn shade(world_normal: vec3<f32>, world_pos: vec3<f32>, front_facing: bool) -> f32 {
    let n = normalize(shaded_normal(world_normal, front_facing));
    let key_dir = camera.key_light.xyz;
    let view_dir = normalize(camera.camera_pos_ws.xyz - world_pos);
    let key = max(dot(n, key_dir), 0.0) * camera.key_light.w;
    let head = max(dot(n, view_dir), 0.0) * 0.30;
    return key + head + 0.15;
}

@fragment
fn fs_solid(
    in: VsOut,
    @builtin(front_facing) front_facing: bool,
) -> @location(0) vec4<f32> {
    let s = shade(in.world_normal, in.world_pos, front_facing);
    return vec4<f32>(in.colour.rgb * s, in.colour.a);
}

// Unlit on purpose. The colour slot carries a channel's value rather than a
// colour, and `shade` would scale it by a lighting term the user cannot
// subtract back out by eye.
@fragment
fn fs_channel(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(in.colour.rgb, 1.0);
}

// Opaque texels write depth in `fs_material`; the rest wait for `fs_material_blend`, which
// writes none, so a translucent shell never hides the surface inside it.
const OPAQUE_ALPHA: f32 = 0.999;

fn material_colour(in: VsOut, front_facing: bool) -> vec4<f32> {
    let tex = textureSample(diffuse_tex, diffuse_smp, in.uv);
    let s = shade(in.world_normal, in.world_pos, front_facing);
    return vec4<f32>(tex.rgb * in.colour.rgb * s, tex.a * in.colour.a);
}

@fragment
fn fs_material(
    in: VsOut,
    @builtin(front_facing) front_facing: bool,
) -> @location(0) vec4<f32> {
    let c = material_colour(in, front_facing);
    if (c.a < OPAQUE_ALPHA) {
        discard;
    }
    return c;
}

@fragment
fn fs_material_blend(
    in: VsOut,
    @builtin(front_facing) front_facing: bool,
) -> @location(0) vec4<f32> {
    let c = material_colour(in, front_facing);
    if (c.a >= OPAQUE_ALPHA) {
        discard;
    }
    return c;
}

// The texture is a tangent-space normal map: it tilts the normal the surface is shaded by and
// colours nothing. Its z is rebuilt from x and y, so a two-channel map reads as a three-channel one.
// No vertex carries a tangent here, so the frame is how the position and the texture coordinate
// change across the pixel; where the coordinate does not change, the normal stays the vertex's.
@fragment
fn fs_bump(
    in: VsOut,
    @builtin(front_facing) front_facing: bool,
) -> @location(0) vec4<f32> {
    let t = textureSample(diffuse_tex, diffuse_smp, in.uv).xy * 2.0 - 1.0;
    let n = normalize(shaded_normal(in.world_normal, front_facing));
    let dp1 = dpdx(in.world_pos);
    let dp2 = dpdy(in.world_pos);
    let duv1 = dpdx(in.uv);
    let duv2 = dpdy(in.uv);
    let dp2perp = cross(dp2, n);
    let dp1perp = cross(n, dp1);
    let tangent = dp2perp * duv1.x + dp1perp * duv2.x;
    let bitangent = dp2perp * duv1.y + dp1perp * duv2.y;
    let longest = max(dot(tangent, tangent), dot(bitangent, bitangent));
    let scale = inverseSqrt(max(longest, 1e-30));
    let z = max(sqrt(max(1.0 - dot(t, t), 0.0)), 0.01);
    let bumped = tangent * (t.x * scale) + bitangent * (t.y * scale) + n * z;
    let s = shade(bumped, in.world_pos, true);
    return vec4<f32>(in.colour.rgb * s, in.colour.a);
}
"#;

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn every_plain_mode_of_a_drawable_is_drawn_as_the_program_it_once_had_of_its_own_drew_it() {
    const WHAT: &str = "every_plain_mode_of_a_drawable_is_drawn_as_its_own_program_drew_it";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let camera = OrbitCamera {
        yaw: 0.35,
        pitch: 0.2,
        distance: 6.0,
        ..OrbitCamera::default()
    };
    let frames = |mut renderer: ViewportRenderer| {
        plain_scene(&device, &queue, &mut renderer);
        let line = [
            LineVertex::new([0.0, -2.0, 0.0], [1.0, 1.0, 0.0, 1.0]),
            LineVertex::new([0.0, 2.0, 0.0], [1.0, 1.0, 0.0, 1.0]),
        ];
        renderer.set_lines(&device, &queue, &line, 0);
        [
            ShadingMode::Wireframe,
            ShadingMode::Solid,
            ShadingMode::Material,
            ShadingMode::Channel,
        ]
        .map(|mode| image_after(&device, &queue, &renderer, &camera, mode))
    };
    let as_it_was = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(A_DRAWABLES_OWN_PROGRAM_AS_IT_WAS.into()),
    });
    let before = frames(ViewportRenderer::drawing_meshes_by(
        &device,
        &queue,
        format,
        (128, 128),
        as_it_was,
    ));
    let after = frames(ViewportRenderer::new(&device, &queue, format, 128, 128));
    let names = ["Wireframe", "Solid", "Material", "Channel"];
    for ((before, after), name) in before.iter().zip(&after).zip(names) {
        let differing = before.iter().zip(after).filter(|(a, b)| a != b).count();
        assert_eq!(differing, 0, "{name}: pixels that differ");
    }
    // The frames are of something, and each mode's is its own: a comparison of blank frames would hold whatever the program drew.
    let distinct = |frame: &Vec<[u8; 4]>| {
        frame
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    };
    assert!(after[1..].iter().all(|frame| distinct(frame) > 16));
    assert!(after[1] != after[2] && after[2] != after[3] && after[1] != after[3]);
    // And the comparison reads the program: one that lights by another ambient term is another picture.
    let other = A_DRAWABLES_OWN_PROGRAM_AS_IT_WAS.replace("head + 0.15", "head + 0.25");
    assert_ne!(other, A_DRAWABLES_OWN_PROGRAM_AS_IT_WAS);
    let other = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(other.into()),
    });
    let lit_otherwise = frames(ViewportRenderer::drawing_meshes_by(
        &device,
        &queue,
        format,
        (128, 128),
        other,
    ));
    assert!(lit_otherwise[1] != after[1] && lit_otherwise[2] != after[2]);
    assert!(lit_otherwise[3] == after[3], "a channel view is unlit");
}
