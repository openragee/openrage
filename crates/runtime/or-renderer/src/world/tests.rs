use std::collections::{BTreeMap, BTreeSet};

use glam::{Mat4, Vec3};

use super::*;
use crate::game_shaders::frame::read_back;
use crate::game_shaders::stand_in::uploaded_view;
use crate::game_shaders::test_pack::gpu;
use crate::viewport::{OrbitCamera, ShadingMode};

const SIZE: u32 = 64;
const WHITE: [f32; 4] = [1.0; 4];

/// The corners of a square about `centre` that reaches `half` to each side, facing up, its texture laid once across it with u along x and v along y.
fn corners(centre: [f32; 2], half: f32) -> [MeshVertex; 4] {
    [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|c: [f32; 2]| {
        MeshVertex::new(
            [centre[0] + c[0] * half, centre[1] + c[1] * half, 0.0],
            [0.0, 0.0, 1.0],
            [c[0] * 0.5 + 0.5, c[1] * 0.5 + 0.5],
        )
    })
}

const SQUARE: [u32; 6] = [0, 1, 2, 0, 2, 3];

/// A square about the origin that reaches `half` to each side, drawn with `material`.
fn square(device: &wgpu::Device, half: f32, material: WorldMaterial) -> Arc<WorldMesh> {
    let vertices = corners([0.0, 0.0], half);
    Arc::new(WorldMesh::new(device, &vertices, &SQUARE, material))
}

/// The material of no map in `bucket`.
fn plain(device: &wgpu::Device, renderer: &ViewportRenderer, bucket: WorldBucket) -> WorldMaterial {
    renderer.world_material(device, None, bucket)
}

/// A texture of the one texel `rgba`, read as it is stored.
fn texel(device: &wgpu::Device, queue: &wgpu::Queue, rgba: [u8; 4]) -> wgpu::TextureView {
    uploaded_view(device, queue, 1, 1, &rgba, false)
}

/// A camera `distance` over the origin, looking down.
fn overhead_from(distance: f32) -> OrbitCamera {
    OrbitCamera {
        yaw: 0.0,
        pitch: 1.5,
        distance,
        ..OrbitCamera::default()
    }
}

/// A camera five metres over the origin, looking down.
fn overhead() -> OrbitCamera {
    overhead_from(5.0)
}

/// The pixel of a square frame of `SIZE` that `camera` draws `point` of the world at.
fn pixel_of(camera: &OrbitCamera, point: Vec3) -> usize {
    let clip = camera.view_proj(1.0) * point.extend(1.0);
    let (x, y) = (clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5);
    (y * SIZE as f32) as usize * SIZE as usize + (x * SIZE as f32) as usize
}

/// Every pixel of the frame `renderer` draws in `mode`, row by row.
fn frame(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &ViewportRenderer,
    camera: &OrbitCamera,
    mode: ShadingMode,
) -> Vec<[u8; 4]> {
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(&mut encoder, queue, camera, mode);
    queue.submit([encoder.finish()]);
    let read = read_back(
        device,
        queue,
        renderer.colour_texture(),
        renderer.colour_format,
        SIZE,
    );
    read.bytes.as_chunks::<4>().0.to_vec()
}

/// A device that binds every material as one table, issues several draws by one call and draws a triangle as lines where the adapter does, where the adapter makes such a device.
fn tabled() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: crate::instance::software_asked(),
    }))
    .ok()?;
    let mut required_limits = wgpu::Limits::default();
    required_limits.max_bind_groups = required_limits.max_bind_groups.max(5);
    let table = device_needs(adapter.features(), &adapter.limits(), &mut required_limits);
    if !table.contains(table::FEATURES) {
        return None;
    }
    let several = adapter.features() & wgpu::Features::INDIRECT_FIRST_INSTANCE;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("world-test-table"),
        required_features: table | several,
        required_limits,
        ..Default::default()
    }))
    .ok()
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn what_is_picked_is_marked_over_the_frame_in_the_overlays_tint_and_what_hides_it_hides_its_mark() {
    let test = "what_is_picked_is_marked_over_the_frame_in_the_overlays_tint";
    let Some((device, queue)) = gpu(test) else {
        return;
    };
    let mut renderer =
        ViewportRenderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, SIZE, SIZE);
    let camera = overhead();
    let at = pixel_of(&camera, INSIDE);
    let low = square(&device, 1.0, plain(&device, &renderer, WorldBucket::Opaque));
    let wall = square(&device, 2.0, plain(&device, &renderer, WorldBucket::Opaque));
    let grey = [0.5, 0.5, 0.5, 1.0];
    let raised = Mat4::from_translation(Vec3::new(0.0, 0.0, 1.0));
    let instances = [
        WorldInstance::of(Mat4::IDENTITY, WHITE),
        WorldInstance::of(raised, grey),
    ];
    let draw = |mesh: &Arc<WorldMesh>, instance: u32| WorldDraw {
        mesh: Arc::clone(mesh),
        instances: instance..instance + 1,
    };
    let mode = ShadingMode::Material;

    renderer.set_world(&device, &queue, &instances, vec![draw(&low, 0)]);
    let unpicked = frame(&device, &queue, &renderer, &camera, mode);
    renderer.set_world_picked(&device, &queue, &instances[..1], vec![draw(&low, 0)]);
    let picked = frame(&device, &queue, &renderer, &camera, mode);
    // The mark is the overlay's tint over the surface, by its alpha, and nowhere but on the surface.
    let [r, g, b, a] = PICK_TINT;
    let over = |under: u8, tint: f32| (f32::from(under) * (1.0 - a) + 255.0 * tint * a).round();
    for (k, tint) in [r, g, b].into_iter().enumerate() {
        let marked = f32::from(picked[at][k]);
        let stated = over(unpicked[at][k], tint);
        assert!(
            (marked - stated).abs() <= 2.0,
            "{:?} over {:?}",
            picked[at],
            unpicked[at]
        );
    }
    assert_ne!(picked[at], unpicked[at]);
    assert_eq!(
        picked[0], unpicked[0],
        "a corner of the frame holds no square"
    );
    assert_eq!(renderer.world_picked(), 1);

    // A wall drawn nearer the camera hides the square and its mark with it.
    let both = || vec![draw(&low, 0), draw(&wall, 1)];
    renderer.set_world(&device, &queue, &instances, both());
    let hidden = frame(&device, &queue, &renderer, &camera, mode);
    renderer.set_world_picked(&device, &queue, &[], Vec::new());
    let walled = frame(&device, &queue, &renderer, &camera, mode);
    assert!(
        hidden == walled,
        "the wall's pixels are the wall's, picked or not"
    );
    assert_ne!(walled[at], unpicked[at]);

    // A pick let go leaves the frame as it was.
    renderer.set_world(&device, &queue, &instances, vec![draw(&low, 0)]);
    assert!(frame(&device, &queue, &renderer, &camera, mode) == unpicked);
}

/// A point inside the first triangle of a square of half 1, half a metre from each of its edges or more.
const INSIDE: Vec3 = Vec3::new(0.6, -0.6, 0.0);

/// The frames `device` draws of one white instance of a red-mapped square, in `mode`, and of no world in that mode.
fn mode_frames(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mode: ShadingMode,
) -> (Vec<[u8; 4]>, Vec<[u8; 4]>, bool) {
    let mut renderer =
        ViewportRenderer::new(device, queue, wgpu::TextureFormat::Rgba8Unorm, SIZE, SIZE);
    let camera = overhead();
    let empty = frame(device, queue, &renderer, &camera, mode);
    let red = texel(device, queue, [255, 0, 0, 255]);
    let material = renderer.world_material(device, Some(&red), WorldBucket::Opaque);
    let draws = vec![WorldDraw {
        mesh: square(device, 1.0, material),
        instances: 0..1,
    }];
    let instances = [WorldInstance::of(Mat4::IDENTITY, WHITE)];
    renderer.set_world(device, queue, &instances, draws);
    let drawn = frame(device, queue, &renderer, &camera, mode);
    (drawn, empty, renderer.world_wireframes())
}

/// A world's instance as each mode draws it, on `device`.
fn each_mode_draws_its_own(device: &wgpu::Device, queue: &wgpu::Queue) {
    let at = pixel_of(&overhead(), INSIDE);

    let (material, empty, _) = mode_frames(device, queue, ShadingMode::Material);
    let [r, g, b, _] = material[at];
    assert!(
        r > 40 && g < 5 && b < 5,
        "Material shows the map lit: {:?}",
        material[at]
    );
    assert_ne!(empty[at], material[at]);

    let (solid, _, _) = mode_frames(device, queue, ShadingMode::Solid);
    let [r, g, b, _] = solid[at];
    assert!(
        r > 40 && r == g && g == b,
        "Solid shows no map: {:?}",
        solid[at]
    );

    let (wire, empty, lines) = mode_frames(device, queue, ShadingMode::Wireframe);
    assert_eq!(
        wire[at], empty[at],
        "a wireframe leaves a triangle's inside as it was"
    );
    let edges = wire.iter().zip(&empty).filter(|(a, b)| a != b).count();
    match lines {
        true => assert!(edges > 0, "a wireframe draws the triangle's edges"),
        false => assert_eq!(
            edges, 0,
            "no wireframe on a device that draws no triangle as lines"
        ),
    }

    let (shaded, empty, _) = mode_frames(device, queue, ShadingMode::Shaded);
    assert!(shaded == empty, "Shaded draws no world");
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_world_is_drawn_as_each_plain_mode_draws_a_surface_and_shaded_draws_none_of_it() {
    let test = "a_world_is_drawn_as_each_plain_mode_draws_a_surface";
    let Some((device, queue)) = gpu(test) else {
        return;
    };
    each_mode_draws_its_own(&device, &queue);
    // The same through the table of materials and the lines of a wireframe, where the adapter has them.
    if let Some((device, queue)) = tabled() {
        each_mode_draws_its_own(&device, &queue);
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_cutout_is_cut_by_its_map_and_what_blends_is_blended_by_it() {
    let test = "a_cutout_is_cut_by_its_map_and_what_blends_is_blended_by_it";
    let Some((device, queue)) = gpu(test) else {
        return;
    };
    let mut renderer =
        ViewportRenderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, SIZE, SIZE);
    let camera = overhead();
    let at = pixel_of(&camera, INSIDE);
    let mut drawn = |texel_of: [u8; 4], bucket: WorldBucket| {
        let map = texel(&device, &queue, texel_of);
        let material = renderer.world_material(&device, Some(&map), bucket);
        let draws = vec![WorldDraw {
            mesh: square(&device, 1.0, material),
            instances: 0..1,
        }];
        let instances = [WorldInstance::of(Mat4::IDENTITY, WHITE)];
        renderer.set_world(&device, &queue, &instances, draws);
        let lit = frame(&device, &queue, &renderer, &camera, ShadingMode::Material)[at];
        renderer.set_world(&device, &queue, &[], Vec::new());
        let empty = frame(&device, &queue, &renderer, &camera, ShadingMode::Material)[at];
        (lit, empty)
    };
    let (thin, empty) = drawn([255, 0, 0, 100], WorldBucket::Cutout);
    assert_eq!(thin, empty, "coverage under a half is cut");
    let (whole, empty) = drawn([255, 0, 0, 200], WorldBucket::Cutout);
    assert_ne!(whole, empty);
    let (opaque, _) = drawn([255, 0, 0, 255], WorldBucket::Opaque);
    let (half, empty) = drawn([255, 0, 0, 128], WorldBucket::Blend);
    let between = |k: usize| {
        let (low, high) = (empty[k].min(opaque[k]), empty[k].max(opaque[k]));
        (low..=high).contains(&half[k]) && half[k] != empty[k]
    };
    assert!(between(0), "{half:?} lies between {empty:?} and {opaque:?}");
    assert_ne!(half, opaque);
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_frame_of_more_instances_than_the_device_s_largest_buffer_holds_draws_every_one_and_is_accepted(
) {
    let test = "a_frame_of_more_instances_than_the_device_s_largest_buffer_holds";
    if gpu(test).is_none() {
        return;
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        force_fallback_adapter: crate::instance::software_asked(),
        ..Default::default()
    }))
    .expect("the adapter the first device came from");
    let most = 1u64 << 20;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("world-test-small-buffers"),
        required_limits: wgpu::Limits {
            max_buffer_size: most,
            ..wgpu::Limits::default()
        },
        ..Default::default()
    }))
    .expect("a device of smaller buffers");
    let mut renderer =
        ViewportRenderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, SIZE, SIZE);
    let fit = most as usize / std::mem::size_of::<WorldInstance>();
    // Two buffers and a part of a third.
    let instances = vec![WorldInstance::of(Mat4::IDENTITY, WHITE); 2 * fit + fit / 2];
    let square = square(&device, 1.0, plain(&device, &renderer, WorldBucket::Opaque));
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    renderer.set_world(
        &device,
        &queue,
        &instances,
        vec![WorldDraw {
            mesh: square,
            instances: 0..instances.len() as u32,
        }],
    );
    frame(
        &device,
        &queue,
        &renderer,
        &overhead(),
        ShadingMode::Material,
    );
    assert!(
        pollster::block_on(validation.pop()).is_none(),
        "the device accepted every buffer and draw"
    );
    assert_eq!(renderer.world_instances() as usize, instances.len());
    let calls = renderer.world_calls();
    assert_eq!(
        calls.draws, 3,
        "the one run is cut at the end of each buffer"
    );
    assert_eq!(
        calls.triangles,
        2 * instances.len() as u64,
        "every instance draws"
    );
}

/// The square of [`corners`] as a file lays a vertex: a position, a colour nothing of the plain program reads, a normal and a coordinate of two halves, in 32 bytes; `normal` gives the bytes of each normal with their encoding, and none of it where it is `None`.
fn filed(
    normal: Option<(or_world::model::ElementFormat, Vec<u8>)>,
) -> (or_world::model::VertexLayout, Vec<u8>) {
    use or_world::model::{Element, ElementFormat as F, Semantic, VertexLayout};
    let element = |semantic, format, offset| Element {
        semantic,
        format,
        offset,
    };
    let mut elements = vec![
        element(Semantic::Position, F::F32x3, 0),
        element(Semantic::Colour(0), F::U8x4Norm, 12),
    ];
    let mut stride = 16;
    if let Some((format, _)) = &normal {
        elements.push(element(Semantic::Normal, *format, stride));
        stride += format.size().next_multiple_of(4);
    }
    elements.push(element(Semantic::TexCoord(0), F::F16x2, stride));
    stride += 4;
    let mut bytes = Vec::new();
    for corner in corners([0.0, 0.0], 1.0) {
        let start = bytes.len();
        for number in corner.position {
            bytes.extend(number.to_le_bytes());
        }
        // A colour that would show if anything took it for the map's coordinate or the normal.
        bytes.extend([255, 0, 255, 255]);
        if let Some((format, stored)) = &normal {
            bytes.extend(stored);
            bytes.resize(start + 16 + format.size().next_multiple_of(4) as usize, 0);
        }
        for number in corner.uv {
            bytes.extend(or_io::half::f32_to_half(number).to_le_bytes());
        }
    }
    (VertexLayout { stride, elements }, bytes)
}

/// The frame of one white instance of a square whose vertices the store holds as `layout` lays `bytes`, drawn with a map of a red and a green texel side by side, in `mode`.
fn filed_frame(
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    (layout, bytes): &(or_world::model::VertexLayout, Vec<u8>),
    mode: ShadingMode,
) -> Vec<[u8; 4]> {
    use crate::game_shaders::store::{Sizes, Store};
    let mut renderer =
        ViewportRenderer::new(device, queue, wgpu::TextureFormat::Rgba8Unorm, SIZE, SIZE);
    let map = uploaded_view(
        device,
        queue,
        2,
        1,
        &[255, 0, 0, 255, 0, 255, 0, 255],
        false,
    );
    let material = renderer.world_material(device, Some(&map), WorldBucket::Opaque);
    let sizes = Sizes {
        page: (1 << 20, 1 << 18),
        most_buffer: 1 << 28,
    };
    let mut store = Store::default();
    // Another mesh of the layout first, so that the square starts past the first vertex of its page.
    for _ in 0..2 {
        (store.put_bytes(device, queue, &sizes, layout, bytes, &SQUARE)).expect("it is put");
    }
    let stored = (store.put_bytes(device, queue, &sizes, layout, bytes, &SQUARE)).expect("put");
    assert!(stored.base_vertex > 0 && stored.first_index > 0);
    let (vertices, indices) = store.buffers(&stored).expect("its page");
    let mesh = WorldMesh::shared(
        vertices.clone(),
        indices.clone(),
        Arc::clone(store.layout(&stored).expect("its layout")),
        stored.base_vertex as i32,
        stored.first_index,
        stored.indices,
        material,
    );
    let draws = vec![WorldDraw {
        mesh: Arc::new(mesh),
        instances: 0..1,
    }];
    // Tilted, so that a normal read wrongly is lit otherwise.
    let tilted = Mat4::from_rotation_x(0.5);
    renderer.set_world(device, queue, &[WorldInstance::of(tilted, WHITE)], draws);
    frame(device, queue, &renderer, &overhead(), mode)
}

/// The frame of the same square repacked as the vertices a drawable's viewport draws.
fn repacked_frame(device: &wgpu::Device, queue: &wgpu::Queue, mode: ShadingMode) -> Vec<[u8; 4]> {
    let packed: Vec<u8> = bytemuck::cast_slice(&corners([0.0, 0.0], 1.0)).to_vec();
    filed_frame((device, queue), &(MeshVertex::layout(), packed), mode)
}

/// How many pixels of two frames differ by more than `by` in a channel.
fn differing(a: &[[u8; 4]], b: &[[u8; 4]], by: u8) -> usize {
    let far = |(a, b): (&[u8; 4], &[u8; 4])| a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > by);
    a.iter().zip(b).filter(|pair| far(*pair)).count()
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_mesh_drawn_from_its_files_bytes_is_the_mesh_the_world_once_repacked() {
    use or_world::model::ElementFormat as F;
    let test = "a_mesh_drawn_from_its_files_bytes_is_the_mesh_the_world_once_repacked";
    let Some((device, queue)) = gpu(test) else {
        return;
    };
    let on = (&device, &queue);
    let up: Vec<u8> = [0.0f32, 0.0, 1.0]
        .iter()
        .flat_map(|n| n.to_le_bytes())
        .collect();
    for mode in [ShadingMode::Material, ShadingMode::Solid] {
        let repacked = repacked_frame(&device, &queue, mode);
        // The map shows both its texels and the square is lit: the frame is of something.
        assert!(
            repacked.iter().collect::<BTreeSet<_>>().len() >= 3,
            "{mode:?}"
        );
        // The file's own bytes, with a colour between the position and the normal and a coordinate of halves, are the same picture.
        let filed_as = filed(Some((F::F32x3, up.clone())));
        let from_file = filed_frame(on, &filed_as, mode);
        assert_eq!(differing(&from_file, &repacked, 0), 0, "{mode:?}");
        // A normal stored as fractions of one stands for the same normal, to the step of a byte.
        let unit = filed(Some((F::U8x4Norm, vec![128, 128, 255, 0])));
        let from_unit = filed_frame(on, &unit, mode);
        assert_eq!(differing(&from_unit, &repacked, 3), 0, "{mode:?}");
        // A mesh that states no normal is lit by the way its triangles face, which for a flat square is the normal it would state.
        let bare = filed_frame(on, &filed(None), mode);
        assert_eq!(differing(&bare, &repacked, 2), 0, "{mode:?}");
        // The check reads the layout: the coordinate taken from where the colour lies is another picture.
        let (mut wrong, bytes) = filed_as;
        let uv = wrong.elements.len() - 1;
        wrong.elements[uv].offset = 12;
        let missed = filed_frame(on, &(wrong, bytes), mode);
        match mode {
            ShadingMode::Material => assert!(differing(&missed, &repacked, 3) > 0),
            _ => assert_eq!(differing(&missed, &repacked, 0), 0, "Solid reads no map"),
        }
    }
}

#[test]
fn a_frame_does_not_wait_for_a_pipeline_and_an_entity_is_drawn_once_its_own_is_built() {
    use crate::game_shaders::pack::GamePack;
    use crate::game_shaders::synthetic::pack_on_disk;
    const WHAT: &str = "a_frame_does_not_wait_for_a_pipeline";
    let Some((device, queue)) = gpu(WHAT) else {
        return;
    };
    let dir = pack_on_disk();
    let pack = Arc::new(GamePack::open(dir.path()).expect("the pack opens"));
    let mut renderer =
        ViewportRenderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, SIZE, SIZE);
    renderer.set_world_pack(&device, Some(pack));
    // A square whose shader is the synthetic pack's effect of a G-buffer technique, placed twice.
    let fed = FedMaterial {
        effect: or_io::hash::string_hash_str("placed"),
        bucket: or_world_gta5::profile::bucket::OPAQUE,
        skinned: false,
        parameters: Vec::new(),
        textures: Vec::new(),
    };
    let material = plain(&device, &renderer, WorldBucket::Opaque);
    let square = WorldMesh::new(
        &device,
        &corners([0.0, 0.0], 1.0),
        &[0, 1, 2, 0, 2, 3],
        material,
    );
    let mesh = Arc::new(square.fed_by(Some(Arc::new(fed)), 0));
    let twice = [WorldInstance::of(glam::Mat4::IDENTITY, [1.0; 4]); 2];
    let draw = WorldDraw {
        mesh,
        instances: 0..2,
    };
    renderer.set_world(&device, &queue, &twice, vec![draw]);
    let camera = overhead();
    let frame = |renderer: &mut ViewportRenderer| {
        renderer.prepare_world_fed(&device, &queue, &camera, ShadingMode::Shaded);
        renderer
            .world_fed_report()
            .expect("a pack was given")
            .clone()
    };
    // The first frame asks a worker for the pipeline and draws nothing by it: the mesh waits.
    let first = frame(&mut renderer);
    assert_eq!((first.pipelines.asked, first.pipelines.built), (1, 0));
    assert_eq!((first.waiting, first.draws[0]), (1, 0));
    // The frames after it draw both entities once the pipeline has come, and ask for none again.
    let started = std::time::Instant::now();
    let drawn = loop {
        let report = frame(&mut renderer);
        let building = report.pipelines.building();
        if building == 0 || started.elapsed() > std::time::Duration::from_secs(60) {
            break report;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!((drawn.waiting, drawn.draws[0], drawn.own), (0, 2, 1));
    let pipelines = drawn.pipelines;
    assert_eq!(
        (pipelines.asked, pipelines.built, pipelines.refused),
        (1, 1, 0)
    );
    assert!(pipelines.build_time > std::time::Duration::ZERO);
    assert_eq!(pipelines.build_time, pipelines.longest);
    assert_eq!(frame(&mut renderer).pipelines.asked, 1);
}

/// What a Shaded frame of four squares says it drew by `pack`: one of the effect `placed`, one of an effect with no technique of the G-buffer, one of an effect the pack does not hold, and one whose bucket no step of the frame draws.
fn refusals(pack: crate::game_shaders::test_pack::PackBuilder) -> Option<FedReport> {
    use crate::game_shaders::pack::GamePack;
    use or_world_gta5::profile::bucket;
    let (device, queue) = gpu("a_material_whose_pass_cannot_be_picked")?;
    let dir = pack.write();
    let pack = Arc::new(GamePack::open(dir.path()).expect("the pack opens"));
    let mut renderer =
        ViewportRenderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, SIZE, SIZE);
    renderer.set_world_pack(&device, Some(pack));
    let named = or_io::hash::string_hash_str;
    let stated = [
        (named("placed"), bucket::OPAQUE),
        (named("synthetic"), bucket::OPAQUE),
        (named("an effect of no pack"), bucket::OPAQUE),
        (named("placed"), bucket::DISPLACEMENT_ALPHA),
    ];
    let draws = stated.iter().enumerate().map(|(at, (effect, bucket))| {
        let fed = FedMaterial {
            effect: *effect,
            bucket: *bucket,
            skinned: false,
            parameters: Vec::new(),
            textures: Vec::new(),
        };
        let material = plain(&device, &renderer, WorldBucket::Opaque);
        let corners = corners([0.0, 0.0], 1.0);
        let square = WorldMesh::new(&device, &corners, &[0, 1, 2, 0, 2, 3], material);
        WorldDraw {
            mesh: Arc::new(square.fed_by(Some(Arc::new(fed)), 0)),
            instances: at as u32..at as u32 + 1,
        }
    });
    let placed = [WorldInstance::of(glam::Mat4::IDENTITY, [1.0; 4]); 4];
    renderer.set_world(&device, &queue, &placed, draws.collect());
    let camera = overhead();
    let started = std::time::Instant::now();
    loop {
        renderer.prepare_world_fed(&device, &queue, &camera, ShadingMode::Shaded);
        let report = renderer.world_fed_report().expect("a pack was given");
        let building = report.pipelines.building();
        if building == 0 || started.elapsed() > std::time::Duration::from_secs(60) {
            return Some(report.clone());
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn a_material_whose_pass_cannot_be_picked_is_drawn_by_the_default_effect_and_listed_or_not_drawn_and_listed(
) {
    use crate::game_shaders::synthetic::{pack_builder, with_default};
    let Some(report) = refusals(with_default(pack_builder())) else {
        return;
    };
    let listed = |listed: &BTreeMap<(String, String), usize>| -> Vec<(String, String, usize)> {
        let rows = listed.iter();
        rows.map(|((effect, why), meshes)| (effect.clone(), why.clone(), *meshes))
            .collect()
    };
    let unnamed = format!(
        "{:#010x}",
        or_io::hash::string_hash_str("an effect of no pack")
    );
    let reasons = [
        (
            unnamed,
            "the pack has no effect of that name".to_string(),
            1,
        ),
        (
            "synthetic".to_string(),
            "no technique deferred_draw".to_string(),
            1,
        ),
    ];
    // Its own effect draws one; the default effect draws the two whose own cannot, each listed with its reason; and what no step draws is listed as not drawn yet.
    assert_eq!(report.own, 1);
    assert_eq!(listed(&report.by_default), reasons);
    assert_eq!(listed(&report.refused), []);
    assert_eq!(report.draws[0], 3);
    let later: Vec<(&str, usize)> = (report.not_drawn_yet.iter())
        .map(|(effect, meshes)| (effect.as_str(), *meshes))
        .collect();
    assert_eq!(later, [("placed", 1)]);
    // With no default effect in the pack the two are not drawn, and are listed with the same reasons.
    let Some(report) = refusals(pack_builder()) else {
        return;
    };
    assert_eq!((report.own, report.draws[0]), (1, 1));
    assert_eq!(listed(&report.by_default), []);
    assert_eq!(listed(&report.refused), reasons);
}

/// The buffers of the engine that the programs of every material of a map share.
const SHARED_BUFFERS: [&str; 6] = [
    "rage_matrices",
    "rage_clipplanes",
    "misc_globals",
    "lighting_globals",
    "more_stuff",
    "csmshader",
];

#[test]
fn every_variable_a_forward_program_reads_of_the_engine_is_fed_or_listed() {
    use crate::game_shaders::fed::frame_names;
    use crate::game_shaders::quad::pair_of;
    use or_world_gta5::profile::{forward_techniques, PER_DRAW};
    const WHAT: &str = "every_variable_a_forward_program_reads_of_the_engine_is_fed_or_listed";
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let manifest = pack.manifest();
    // By variable: the buffer it lies in, and how many effects' forward programs read it.
    let mut unfed: BTreeMap<String, (String, usize)> = BTreeMap::new();
    let (mut effects, mut read) = (0, std::collections::BTreeSet::new());
    for effect in &manifest.effects {
        let has = |name: &&str| effect.techniques.iter().find(|t| t.name == **name);
        let Some(technique) = forward_techniques(false).iter().find_map(has) else {
            continue;
        };
        let Some((vertex, pixel)) = technique.passes.first().and_then(pair_of) else {
            continue;
        };
        effects += 1;
        let mut of_this = std::collections::BTreeSet::new();
        for key in [Some(vertex), pixel].into_iter().flatten() {
            let Some(program) = manifest.programs.get(key) else {
                continue;
            };
            for buffer in manifest.constant_buffers_of(program) {
                // The others are an effect's own, or of one kind of thing a map does not place by a material.
                if !SHARED_BUFFERS.contains(&buffer.name.as_str()) {
                    continue;
                }
                for variable in buffer.variables.iter().filter(|v| v.used) {
                    let name = variable.name.as_str();
                    read.insert(name.to_string());
                    let fed =
                        frame_names().contains(name) || PER_DRAW.iter().any(|set| set.name == name);
                    if !fed && of_this.insert(name.to_string()) {
                        let entry = unfed.entry(name.to_string());
                        entry.or_insert((buffer.name.clone(), 0)).1 += 1;
                    }
                }
            }
        }
    }
    assert!(effects > 200, "{effects} effects have a forward technique");
    let listed: Vec<&str> = (super::fed::FORWARD_NOT_FED.iter())
        .map(|(name, _)| *name)
        .collect();
    let found: Vec<&str> = unfed.keys().map(String::as_str).collect();
    let lines: Vec<String> = unfed
        .iter()
        .map(|(n, (b, c))| format!("{b}.{n} {c}"))
        .collect();
    assert_eq!(found, listed, "{}\nread in all: {read:?}", lines.join("; "));
}
