use glam::{Mat4, Vec3};

use super::*;
use crate::game_shaders::deferred::GBUFFER_FORMAT;
use crate::game_shaders::frame::read_back;
use crate::game_shaders::pack::GamePack;
use crate::game_shaders::stand_in::uploaded_view;
use crate::game_shaders::test_pack::{gpu, real_pack};
use crate::viewport::{OrbitCamera, ShadingMode};

const SIZE: u32 = 64;
const BACKGROUND: [f32; 4] = [0.1, 0.2, 0.3, 1.0];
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
    renderer.world_material(device, None, None, None, bucket)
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

/// The machine's device as every test takes it, and after it one that issues several draws by one call, where the adapter makes such a device.
fn devices(test: &str) -> Vec<(wgpu::Device, wgpu::Queue)> {
    let Some(first) = gpu(test) else {
        return Vec::new();
    };
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: crate::instance::software_asked(),
    }));
    let wanted = wgpu::Features::INDIRECT_FIRST_INSTANCE;
    let second = adapter
        .ok()
        .filter(|adapter| adapter.features().contains(wanted))
        .and_then(|adapter| {
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("world-test-several-draws"),
                required_features: wanted,
                required_limits: adapter.limits(),
                ..Default::default()
            }))
            .ok()
        });
    [Some(first), second, tabled()]
        .into_iter()
        .flatten()
        .collect()
}

/// A device that binds every material as one table and issues several draws by one call, where the adapter makes such a device.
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
    if table.is_empty() {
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

#[test]
fn the_program_multiplies_a_picked_instance_by_the_tint_the_renderer_states() {
    let [r, g, b] = PICKED_TINT;
    let stated = format!("const PICKED_TINT: vec3<f32> = vec3<f32>({r:?}, {g:?}, {b:?});");
    assert!(shader::WORLD_SHADER.contains(&stated), "{stated}");
    // The constant stated is the one used: a surface is multiplied by it where its instance says it is picked.
    for used in [
        "out.picked = select(0.0, 1.0, in.cast_only > 1.5);",
        "s.albedo = s.albedo * PICKED_TINT;",
    ] {
        assert!(shader::WORLD_SHADER.contains(used), "{used}");
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_picked_instance_of_a_models_material_fills_the_g_buffer_in_the_tint_of_a_pick_and_a_tint_alone_does_not(
) {
    let Some((device, queue, mut renderer)) =
        family_frame("a_picked_instance_of_a_models_material")
    else {
        return;
    };
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let maps = [(slot::colour(0), texel(&device, &queue, [255; 4]))];
    let constants = WorldConstants {
        flags: WorldConstants::default().flags | WorldConstants::MODEL_VERTEX,
        ..WorldConstants::default()
    };
    let family = (WorldFamily::Standard, WorldBucket::Opaque);
    let material = surface(&device, &renderer, family, &maps, constants);
    let mut vertices = corners([0.0, 0.0], 0.5);
    coloured(&mut vertices, (Some(&[[1.0; 4]; 4]), None), (None, None));
    let mesh = Arc::new(WorldMesh::new(&device, &vertices, &SQUARE, material));
    let middle = (SIZE / 2 * SIZE + SIZE / 2) as usize;
    let mut albedo = |tint: [f32; 4], cast_only: f32| {
        let instance = WorldInstance {
            cast_only,
            ..WorldInstance::of(Mat4::IDENTITY, tint)
        };
        let draw = WorldDraw {
            mesh: Arc::clone(&mesh),
            instances: 0..1,
        };
        renderer.set_world(&device, &queue, &[instance], vec![draw]);
        frame(&device, &queue, &renderer, &overhead(), ShadingMode::Shaded);
        words(&device, &queue, &renderer, middle)[0]
    };
    let plain = albedo(WHITE, 0.0);
    assert!(
        plain[0] > 200 && plain[2] > 200,
        "a white surface: {plain:?}"
    );
    // A model's own material takes none of an instance's tint: the tint of a pick laid there would not show.
    let tinted = albedo([PICKED_TINT[0], PICKED_TINT[1], PICKED_TINT[2], 1.0], 0.0);
    assert!(near(tinted, plain, 2), "{tinted:?} against {plain:?}");
    // Picked, it keeps its red, which the tint raises past the most a target holds, and loses most of its blue.
    let picked = albedo(WHITE, PICKED);
    assert!(picked[0] >= plain[0], "{picked:?} against {plain:?}");
    assert!(picked[2] + 40 < plain[2], "{picked:?} against {plain:?}");
    // One that only casts its shadow is still not seen: the pixel holds no surface.
    let unseen = albedo(WHITE, 1.0);
    assert!(
        !near(unseen, plain, 2) && !near(unseen, picked, 2),
        "{unseen:?}"
    );
    assert!(accepted(scope), "the device accepted every pass");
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

/// Whether every channel of two pixels is within `tolerance` of the other's.
fn near(a: [u8; 4], b: [u8; 4], tolerance: u8) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= tolerance)
}

/// `x` from nought to one as a byte of a target.
fn unorm(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The specular word of a surface of `smoothness` whose reflectance at normal incidence is `f0`, as the lighting decodes it: an intensity of one, the exponent whose lobe is as wide as the rough lobe's undone of the lighting's expansion, and one less the reflectance.
fn specular_word(smoothness: f32, f0: f32) -> [u8; 4] {
    let alpha = ((1.0 - smoothness) * (1.0 - smoothness)).max(0.001);
    let n = (2.0 / (alpha * alpha) - 2.0).clamp(1.0, 8196.0);
    let stored = if n <= 1500.0 {
        n / 3.0
    } else {
        500.0 + (n - 1500.0) / 558.0
    };
    [255, unorm((stored / 512.0).sqrt()), unorm(1.0 - f0), 255]
}

/// A square about the origin that reaches half a metre to each side, its vertices of the first colour `first` and the second `second`, drawn with `material`.
fn coloured_square(
    device: &wgpu::Device,
    first: [f32; 4],
    second: [f32; 4],
    material: WorldMaterial,
) -> Arc<WorldMesh> {
    let mut vertices = corners([0.0, 0.0], 0.5);
    // A material not of a model reads the colour as it is and the second colour from the depth bias
    for vertex in &mut vertices {
        vertex.colour = first;
        vertex.depth_bias = colour1(second.map(|c| (c * 255.0).round() as u8));
    }
    Arc::new(WorldMesh::new(device, &vertices, &SQUARE, material))
}

/// A material of `family` in `bucket` that samples each of `maps` in its slot, of the constants `constants`.
fn surface(
    device: &wgpu::Device,
    renderer: &ViewportRenderer,
    (family, bucket): (WorldFamily, WorldBucket),
    maps: &[(usize, wgpu::TextureView)],
    constants: WorldConstants,
) -> WorldMaterial {
    let mut slots = [None; WORLD_MAPS];
    for (at, view) in maps {
        slots[*at] = Some(view);
    }
    let surface = WorldSurface {
        family,
        bucket,
        maps: slots,
        constants,
    };
    renderer.world_surface(device, &surface)
}

/// The G-buffer at the middle of a deferred frame of `meshes` laid one over another about the origin, each one instance tinted `tint`, and the screen there.
fn shade(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut ViewportRenderer,
    meshes: &[(Arc<WorldMesh>, [f32; 4])],
) -> (Vec<[u8; 4]>, [u8; 4]) {
    let camera = overhead();
    let middle = (SIZE / 2 * SIZE + SIZE / 2) as usize;
    let instances: Vec<WorldInstance> = (meshes.iter())
        .map(|(_, tint)| WorldInstance::of(Mat4::IDENTITY, *tint))
        .collect();
    let draws = (meshes.iter().zip(0..))
        .map(|((mesh, _), at)| WorldDraw {
            mesh: Arc::clone(mesh),
            instances: at..at + 1,
        })
        .collect();
    renderer.set_world(device, queue, &instances, draws);
    let image = frame(device, queue, renderer, &camera, ShadingMode::Shaded);
    (words(device, queue, renderer, middle), image[middle])
}

/// A deferred viewport for one family's test, with no shadow to write the targets it reads, or none where the machine has no adapter or no pack.
fn family_frame(test: &str) -> Option<(wgpu::Device, wgpu::Queue, ViewportRenderer)> {
    // The families are shaded through the table where the machine binds one
    let (device, queue) = tabled().or_else(|| gpu(test))?;
    let pack = real_pack(test)?;
    let mut renderer = deferred(&device, &queue, &pack, Vec3::new(0.3, 0.2, 0.9).normalize());
    renderer.set_shadows(false);
    Some((device, queue, renderer))
}

/// A viewport whose Shaded frame is the game's deferred one with no surface of its own, lit by a sun that stands towards `sun`.
fn deferred(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pack: &GamePack,
    sun: Vec3,
) -> ViewportRenderer {
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut renderer = ViewportRenderer::new(device, queue, format, SIZE, SIZE);
    renderer.set_background(BACKGROUND);
    renderer.set_game_sun(Some(sun));
    let report = renderer
        .prepare_deferred(device, queue, pack, &[])
        .expect("the deferred passes prepare");
    assert_eq!(report, (0, Vec::new()));
    renderer
}

/// The four targets of the G-buffer of the frame `renderer` drew last, at the pixel `at`.
fn words(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &ViewportRenderer,
    at: usize,
) -> Vec<[u8; 4]> {
    renderer
        .gbuffer_textures()
        .into_iter()
        .map(|target| {
            let read = read_back(device, queue, target, GBUFFER_FORMAT, SIZE);
            read.bytes.as_chunks::<4>().0[at]
        })
        .collect()
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn the_games_passes_light_an_instance_of_the_world_as_they_light_a_surface_of_the_default_effect() {
    use crate::game_shaders::lighting::Day;
    use crate::game_shaders::mesh::{Image, Material, Surface};
    use crate::game_shaders::synthetic::quad;
    let test = "the_games_passes_light_an_instance_of_the_world";
    let Some((device, queue)) = gpu(test) else {
        return;
    };
    let Some(pack) = real_pack(test) else {
        return;
    };
    let camera = overhead();
    let middle = (SIZE / 2 * SIZE + SIZE / 2) as usize;
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    // A deferred frame of `surfaces`, of one instance of a square tinted `tint` where there is one, under `day` and its sky where there is one: the four targets of its G-buffer and the screen at the middle, and the screen at a corner
    let shaded = |surfaces: &[(Surface, Material)], tint: Option<f32>, day: Option<Day>| {
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut renderer = ViewportRenderer::new(&device, &queue, format, SIZE, SIZE);
        renderer.set_background(BACKGROUND);
        // One flat square shades nothing, and the pass that receives the shadow writes the target compared below
        renderer.set_shadows(false);
        let report = renderer
            .prepare_deferred(&device, &queue, &pack, surfaces)
            .expect("the deferred passes prepare");
        assert_eq!(report, (surfaces.len(), Vec::new()));
        assert!(renderer.has_deferred());
        if let Some(tint) = tint {
            let material = plain(&device, &renderer, WorldBucket::Opaque);
            renderer.set_world(
                &device,
                &queue,
                &[WorldInstance::of(Mat4::IDENTITY, [tint, tint, tint, 1.0])],
                vec![WorldDraw {
                    mesh: square(&device, 1.0, material),
                    instances: 0..1,
                }],
            );
        }
        if day.is_some() {
            renderer.set_day(day);
            renderer.set_sky_background(true);
            renderer.prepare_game_frame(&device, &queue);
        }
        let image = frame(&device, &queue, &renderer, &camera, ShadingMode::Shaded);
        let targets = words(&device, &queue, &renderer, middle);
        (targets, image[middle], image[0])
    };
    // The same square as a surface of the game's default effect, its texture of one grey
    let surface = |grey: u8| {
        let texture = Image {
            width: 1,
            height: 1,
            rgba: vec![grey, grey, grey, 255],
            srgb: false,
        };
        [(
            quad(0.0),
            Material {
                effect: "default".into(),
                textures: [("DiffuseSampler".to_string(), texture)].into(),
                ..Material::default()
            },
        )]
    };

    // A frame with no surface of its own and no world is the background, and its G-buffer is as it was cleared
    let (untouched, nothing, background) = shaded(&[], None, None);
    assert_eq!(untouched, [[0; 4]; 4]);
    assert!(near(nothing, background, 2), "{nothing:?} {background:?}");

    let (world, lit, corner) = shaded(&[], Some(1.0), None);
    let (game, game_lit, _) = shaded(&surface(255), None, None);
    // The albedo, the normal as half of it and a half, the specular word of a fully rough dielectric, and the whole of the natural ambient light
    let written = [
        [255, 255, 255, 255],
        [127, 127, 255, 0],
        specular_word(0.0, 0.04),
        [255, 0, 0, 255],
    ];
    for (target, want) in world.iter().zip(written) {
        assert!(near(*target, want, 1), "{world:?}");
    }
    // Which is what the game's own effect writes, but for the alpha it gives a normal straight up, the artificial light it takes and its matte specular word
    let (mut same, mut game_same) = (world.clone(), game.clone());
    for targets in [&mut same, &mut game_same] {
        targets[1][3] = 0;
        targets[3][1] = 0;
        targets[2] = [0; 4];
    }
    for (target, want) in same.iter().zip(game_same) {
        assert!(near(*target, want, 1), "{world:?} {game:?}");
    }
    assert!(
        lit[..3].iter().all(|c| *c > 30),
        "the world is lit: {lit:?}"
    );
    assert!(!near(lit, background, 8), "{lit:?} {background:?}");
    assert!(near(corner, background, 2), "{corner:?} {background:?}");
    // Lit as the game's surface, and a highlight on it
    let as_lit = |lit: [u8; 4], game: [u8; 4]| {
        let (lit, game) = (lit.map(u16::from), game.map(u16::from));
        (0..3).all(|c| lit[c] + 3 >= game[c] && lit[c] <= game[c] + 40)
    };
    assert!(as_lit(lit, game_lit), "{lit:?} {game_lit:?}");

    // The lighting squares the albedo: a tint of a quarter is stored as a half, as a texture of a half is, and lit as it
    let grey = 128.0 / 255.0;
    let (world, lit, _) = shaded(&[], Some(grey * grey), None);
    let (game, game_lit, _) = shaded(&surface(128), None, None);
    assert!(near(world[0], [128, 128, 128, 255], 1), "{world:?}");
    assert!(near(world[0], game[0], 1), "{world:?} {game:?}");
    assert!(as_lit(lit, game_lit), "{lit:?} {game_lit:?}");

    // Under a day, with its occlusion over the world and its sky round it, the frame of no surface is lit as well
    let mut keyframe = or_io::gta5::data::timecycle::Keyframe::default();
    keyframe.set("ssao_inten", 4.0);
    let day = Day {
        keyframe,
        ..Day::default()
    };
    let (_, lit, sky) = shaded(&[], Some(1.0), Some(day));
    assert!(lit[..3].iter().all(|c| *c > 30), "{lit:?}");
    assert!(!near(lit, sky, 8), "{lit:?} {sky:?}");
    assert!(
        pollster::block_on(validation.pop()).is_none(),
        "the device accepted every pass"
    );
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_surface_of_the_games_own_effect_and_an_instance_of_the_world_fill_one_g_buffer_and_hide_each_other_by_its_one_depth(
) {
    use crate::game_shaders::mesh::{Image, Material};
    use crate::game_shaders::synthetic::quad;
    let test = "a_surface_of_the_games_own_effect_and_an_instance_of_the_world_fill_one_g_buffer";
    let Some((device, queue)) = gpu(test) else {
        return;
    };
    let Some(pack) = real_pack(test) else {
        return;
    };
    let camera = overhead();
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    // The albedo each writes: the game's effect its texture's grey, the world's shader the root of its tint
    const GAME: u8 = 64;
    const WORLD: u8 = 200;
    // One frame of both: the game's quad of a metre to each side at the height `game`, drawn by the pack's own program, and one instance of a square of `half` at the height `world`, drawn by the world's shader. The first target of the G-buffer and the screen at each of `points`, and the screen's corner.
    let both = |game: f32, (world, half): (f32, f32), points: [Vec3; 2]| {
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut renderer = ViewportRenderer::new(&device, &queue, format, SIZE, SIZE);
        renderer.set_background(BACKGROUND);
        renderer.set_shadows(false);
        let texture = Image {
            width: 1,
            height: 1,
            rgba: vec![GAME, GAME, GAME, 255],
            srgb: false,
        };
        let material = Material {
            effect: "default".into(),
            textures: [("DiffuseSampler".to_string(), texture)].into(),
            ..Material::default()
        };
        let report = renderer
            .prepare_deferred(&device, &queue, &pack, &[(quad(game), material)])
            .expect("the deferred passes prepare");
        assert_eq!(report, (1, Vec::new()));
        let tint = (f32::from(WORLD) / 255.0).powi(2);
        let material = plain(&device, &renderer, WorldBucket::Opaque);
        renderer.set_world(
            &device,
            &queue,
            &[WorldInstance::of(
                Mat4::from_translation(Vec3::new(0.0, 0.0, world)),
                [tint, tint, tint, 1.0],
            )],
            vec![WorldDraw {
                mesh: square(&device, half, material),
                instances: 0..1,
            }],
        );
        let image = frame(&device, &queue, &renderer, &camera, ShadingMode::Shaded);
        let at = points.map(|point| pixel_of(&camera, point));
        let albedo = at.map(|at| words(&device, &queue, &renderer, at)[0]);
        (albedo, at.map(|at| image[at]), image[0])
    };
    let grey = |level: u8| [level, level, level, 255];

    // The world's square stands over the middle of the game's quad: it hides the quad there, and the quad shows beside it
    let over = Vec3::new(0.0, 0.0, 0.5);
    let beside = Vec3::new(0.8, 0.0, 0.0);
    let (albedo, lit, corner) = both(0.0, (0.5, 0.5), [over, beside]);
    assert!(near(albedo[0], grey(WORLD), 1), "{albedo:?}");
    assert!(near(albedo[1], grey(GAME), 1), "{albedo:?}");
    // One lighting pass lights both, and leaves what neither drew
    for lit in lit {
        assert!(lit[..3].iter().all(|c| *c > 8), "{lit:?}");
        assert!(!near(lit, corner, 8), "{lit:?} {corner:?}");
    }
    assert!(
        lit[0][0] > lit[1][0],
        "the brighter albedo is lit brighter: {lit:?}"
    );

    // The game's quad stands over a world square that fills the frame: the quad hides it there, and the square shows beside it
    let over = Vec3::new(0.0, 0.0, 0.0);
    let beside = Vec3::new(1.6, 0.0, -0.5);
    let (albedo, lit, _) = both(0.0, (-0.5, 4.0), [over, beside]);
    assert!(near(albedo[0], grey(GAME), 1), "{albedo:?}");
    assert!(near(albedo[1], grey(WORLD), 1), "{albedo:?}");
    assert!(lit[1][0] > lit[0][0], "{lit:?}");
    assert!(
        pollster::block_on(validation.pop()).is_none(),
        "the device accepted every pass"
    );
}

/// Whether the device accepted everything since `scope` was pushed.
fn accepted(scope: wgpu::ErrorScopeGuard) -> bool {
    pollster::block_on(scope.pop()).is_none()
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_palette_row_is_256_colours_whatever_the_width_its_image_is_laid_in_and_one_past_the_last_is_the_last(
) {
    let Some((device, queue, mut renderer)) = family_frame("a_palette_row_is_256_colours") else {
        return;
    };
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    // Four rows of 256 in one row of 1024 texels, white but for the second column of each row: red, green, blue, black
    let mut bytes = vec![255u8; 1024 * 4];
    for (row, rgb) in [[255, 0, 0], [0, 255, 0], [0, 0, 255], [0, 0, 0]]
        .iter()
        .enumerate()
    {
        bytes[(row * 256 + 1) * 4..][..3].copy_from_slice(rgb);
    }
    let palette = uploaded_view(&device, &queue, 1024, 1, &bytes, false);
    // A row past the palette's fourth reads the fourth
    for (row, wanted) in [
        (1.0, [0, 255, 0, 255]),
        (2.0, [0, 0, 255, 255]),
        (9.0, [0, 0, 0, 255]),
    ] {
        let maps = [
            (slot::colour(0), texel(&device, &queue, [255; 4])),
            (slot::TINT, palette.clone()),
        ];
        let constants = WorldConstants {
            palette_row: row,
            ..WorldConstants::default()
        };
        let family = (WorldFamily::Standard, WorldBucket::Opaque);
        let material = surface(&device, &renderer, family, &maps, constants);
        let square = coloured_square(&device, [1.0, 1.0, 1.0 / 255.0, 1.0], [1.0; 4], material);
        let (targets, _) = shade(&device, &queue, &mut renderer, &[(square, WHITE)]);
        assert!(near(targets[0], wanted, 2), "row {row}: {targets:?}");
    }
    assert!(accepted(scope), "the device accepted every pass");
}

/// The ground, a wall turned to the camera and how the plain pass is lit, for the exposure checks: a mid grey of 0.2 under an ambient light twice the pass's own.
const GREY_UNDER_THE_SKY: [f32; 4] = [0.4, 0.4, 0.4, 1.0];

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_noon_sun_south_of_overhead_lights_the_ground_and_a_wall_above_a_floor_once_exposed_and_an_exposure_of_one_changes_nothing(
) {
    let test = "a_noon_sun_south_of_overhead_lights_the_ground_and_a_wall";
    for (device, queue) in devices(test) {
        let mut renderer =
            ViewportRenderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, SIZE, SIZE);
        renderer.set_background(BACKGROUND);
        let camera = OrbitCamera {
            yaw: 0.0,
            pitch: 0.6,
            distance: 6.0,
            ..OrbitCamera::default()
        };
        // The wall stands behind the ground as the camera sees them, turned to face it.
        let towards = (camera.eye() * Vec3::new(1.0, 1.0, 0.0)).normalize();
        let (ground_at, wall_at) = (towards * 0.8, towards * -0.8 + Vec3::Z * 0.6);
        let upright = Mat4::from_quat(glam::Quat::from_rotation_arc(Vec3::Z, towards));
        let instances = [
            WorldInstance::of(Mat4::from_translation(ground_at), GREY_UNDER_THE_SKY),
            WorldInstance::of(
                Mat4::from_translation(wall_at) * upright,
                GREY_UNDER_THE_SKY,
            ),
        ];
        let material = plain(&device, &renderer, WorldBucket::Opaque);
        let draws = vec![WorldDraw {
            mesh: square(&device, 0.5, material.clone()),
            instances: 0..2,
        }];
        renderer.set_world(&device, &queue, &instances, draws);
        let seen = |renderer: &ViewportRenderer| {
            let image = frame(&device, &queue, renderer, &camera, ShadingMode::Material);
            let (ground, wall) = (
                image[pixel_of(&camera, ground_at)],
                image[pixel_of(&camera, wall_at)],
            );
            let background = image[0];
            assert!(
                ground != background && wall != background,
                "both are in view"
            );
            (ground[0], wall[0])
        };
        // The sun 0.6 of a radian from overhead, on the side the wall faces and then behind it; its key is the sun's 1.5 over the tint of 2.
        let (lean, up) = 0.6f32.sin_cos();
        let (in_front, behind) = (
            towards * lean + Vec3::Z * up,
            towards * -lean + Vec3::Z * up,
        );

        renderer.set_key_light(in_front, 0.75);
        let unexposed = seen(&renderer);
        renderer.set_plain_exposure(crate::viewport::PLAIN_EXPOSURE);
        assert_eq!(seen(&renderer), unexposed, "an exposure of one is none");
        assert_eq!(renderer.plain_exposure(), 1.0);

        renderer.set_plain_exposure(1.6);
        let (ground, sunlit) = seen(&renderer);
        renderer.set_key_light(behind, 0.75);
        let (_, shaded) = seen(&renderer);
        // In the target's own linear bytes: the ground and a wall turned to the sun read as day, and a wall turned from it is lit by the sky.
        assert!((90..250).contains(&ground), "the ground: {ground}");
        assert!((70..250).contains(&sunlit), "a wall in the sun: {sunlit}");
        assert!((20..sunlit).contains(&shaded), "a wall in shade: {shaded}");
        assert!(
            ground > unexposed.0 && sunlit > unexposed.1,
            "exposed, a grey is lifted"
        );

        // White under the same light stays under white, where unexposed it clips.
        let white = [WorldInstance::of(
            Mat4::from_translation(ground_at),
            [2.0, 2.0, 2.0, 1.0],
        )];
        let draws = vec![WorldDraw {
            mesh: square(&device, 0.5, material.clone()),
            instances: 0..1,
        }];
        renderer.set_world(&device, &queue, &white, draws);
        renderer.set_key_light(in_front, 0.75);
        let image = frame(&device, &queue, &renderer, &camera, ShadingMode::Material);
        let exposed = image[pixel_of(&camera, ground_at)][0];
        renderer.set_plain_exposure(1.0);
        let image = frame(&device, &queue, &renderer, &camera, ShadingMode::Material);
        let clipped = image[pixel_of(&camera, ground_at)][0];
        assert!(exposed > ground && exposed < 255, "{exposed}");
        assert_eq!(clipped, 255);
        // A value that is no exposure leaves the pass as it began.
        renderer.set_plain_exposure(f32::NAN);
        assert_eq!(renderer.plain_exposure(), 1.0);
    }
}
