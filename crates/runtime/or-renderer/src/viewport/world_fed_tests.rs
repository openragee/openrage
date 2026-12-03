//! A world drawn by the game's own programs, held to the frame of one drawable: the same surfaces fill the same targets by either path.

use std::sync::Arc;

use or_world::model::{Element, ElementFormat, Semantic, VertexLayout};

use super::tests::bytes_test_device;
use super::*;
use crate::game_shaders::mesh::{Coverage, Image, Material, Surface};
use crate::game_shaders::pack::GamePack;
use crate::game_shaders::stand_in::uploaded_view;
use crate::game_shaders::store::{Sizes, Store};
use crate::world::{FedMaterial, WorldBucket, WorldDraw, WorldInstance, WorldMesh};

const SIDE: u32 = 128;

/// A map of four texels, each of another colour.
fn map(seed: u8) -> Image {
    let texel = |at: u8| [seed.wrapping_mul(at + 1), 255 - 40 * at, 60 + 50 * at, 255];
    Image {
        width: 2,
        height: 2,
        rgba: (0..4).flat_map(texel).collect(),
        srgb: false,
    }
}

/// A square of two triangles as a drawable's decoded surface, with a colour and a tangent a vertex.
fn surface() -> Surface {
    let corners = [[-1.0f32, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
    Surface {
        positions: corners.iter().map(|c| [c[0], c[1], 0.0]).collect(),
        normals: vec![[0.0, 0.0, 1.0]; 4],
        tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
        uvs: [(
            0,
            (corners.iter())
                .map(|c| [c[0] * 0.5 + 0.5, c[1] * 0.5 + 0.5])
                .collect(),
        )]
        .into(),
        colours: [(
            0,
            (0..4u8)
                .map(|at| [255, 255 - 60 * at, 51 * at, 255].map(|byte| f32::from(byte) / 255.0))
                .collect(),
        )]
        .into(),
        indices: vec![0, 1, 2, 0, 2, 3],
        ..Surface::default()
    }
}

/// [`surface`] as a file lays a vertex: a position, a normal, a colour of four bytes, a coordinate and a tangent.
pub(super) fn file_bytes() -> (VertexLayout, Vec<u8>, Vec<u32>) {
    let element = |semantic, format, offset| Element {
        semantic,
        format,
        offset,
    };
    let layout = VertexLayout {
        stride: 52,
        elements: vec![
            element(Semantic::Position, ElementFormat::F32x3, 0),
            element(Semantic::Normal, ElementFormat::F32x3, 12),
            element(Semantic::Colour(0), ElementFormat::U8x4Norm, 24),
            element(Semantic::TexCoord(0), ElementFormat::F32x2, 28),
            element(Semantic::Tangent, ElementFormat::F32x4, 36),
        ],
    };
    let surface = surface();
    let mut bytes = Vec::new();
    for at in 0..surface.positions.len() {
        let floats = |numbers: &[f32]| numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
        let colour = surface.colours[&0][at].map(|part| (part * 255.0).round() as u8);
        let parts: [Vec<u8>; 5] = [
            floats(&surface.positions[at]),
            floats(&surface.normals[at]),
            colour.to_vec(),
            floats(&surface.uvs[&0][at]),
            floats(&surface.tangents[at]),
        ];
        bytes.extend(parts.concat());
    }
    (layout, bytes, surface.indices)
}

/// What a material of `effect` states: its maps by their samplers' names, and its parameters by their names.
pub(super) type Stated = (
    &'static str,
    Coverage,
    Vec<(&'static str, Image)>,
    Vec<(&'static str, Vec<f32>)>,
);

/// The four targets of the G-buffer after `renderer` draws a Shaded frame with no sun's shadow.
pub(super) fn targets(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &ViewportRenderer,
    camera: &OrbitCamera,
) -> Vec<Vec<u8>> {
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(&mut encoder, queue, camera, ShadingMode::Shaded);
    queue.submit([encoder.finish()]);
    let frame = renderer
        .deferred
        .frame
        .as_ref()
        .expect("the frame's passes");
    let read = |texture: &wgpu::Texture| {
        let format = crate::game_shaders::deferred::GBUFFER_FORMAT;
        crate::game_shaders::frame::read_back(device, queue, texture, format, SIDE).bytes
    };
    frame.gbuffer.textures().map(read).collect()
}

/// The G-buffer the frame of one drawable fills with the square drawn by `stated`.
fn of_a_drawable(
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    pack: &Arc<GamePack>,
    stated: &Stated,
    camera: &OrbitCamera,
) -> Vec<Vec<u8>> {
    let mut renderer = ViewportRenderer::new(
        device,
        queue,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        SIDE,
        SIDE,
    );
    let material = Material {
        effect: stated.0.into(),
        coverage: stated.1,
        textures: (stated.2.iter())
            .map(|(name, image)| (name.to_string(), image.clone()))
            .collect(),
        vectors: (stated.3.iter())
            .map(|(name, numbers)| {
                let mut row = [0.0; 4];
                row[..numbers.len()].copy_from_slice(numbers);
                (name.to_string(), vec![row])
            })
            .collect(),
        ..Material::default()
    };
    renderer
        .prepare_deferred(device, queue, pack, &[(surface(), material)])
        .expect("the deferred passes prepare");
    renderer.set_shadows(false);
    targets(device, queue, &renderer, camera)
}

/// A viewport whose Shaded frame draws the square by `stated` once for each of `placed`, as the game's programs draw a world.
fn world_of(
    on: (&wgpu::Device, &wgpu::Queue),
    pack: &Arc<GamePack>,
    stated: &Stated,
    (camera, placed): (&OrbitCamera, &[Mat4]),
) -> ViewportRenderer {
    let bucket = match stated.1 {
        Coverage::Cutout => or_world_gta5::profile::bucket::CUTOUT,
        _ => or_world_gta5::profile::bucket::OPAQUE,
    };
    let entities: Vec<(&Stated, u8, Mat4)> =
        placed.iter().map(|at| (stated, bucket, *at)).collect();
    world_of_each(on, pack, &entities, camera)
}

/// A viewport whose Shaded frame draws a world of squares, each an entity of its own: what its material states, the draw bucket its file gives it, and where it stands.
pub(super) fn world_of_each(
    on: (&wgpu::Device, &wgpu::Queue),
    pack: &Arc<GamePack>,
    entities: &[(&Stated, u8, Mat4)],
    camera: &OrbitCamera,
) -> ViewportRenderer {
    world_of_meshes(on, pack, entities, camera, file_bytes())
}

/// [`world_of_each`] with every entity drawing the mesh a file lays as `file`: its layout, its vertices and its indices.
pub(super) fn world_of_meshes(
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    pack: &Arc<GamePack>,
    entities: &[(&Stated, u8, Mat4)],
    camera: &OrbitCamera,
    file: (VertexLayout, Vec<u8>, Vec<u32>),
) -> ViewportRenderer {
    let mut renderer = ViewportRenderer::new(
        device,
        queue,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        SIDE,
        SIDE,
    );
    renderer
        .prepare_deferred(device, queue, pack, &[])
        .expect("the deferred passes prepare");
    renderer.set_world_pack(device, Some(Arc::clone(pack)));
    let (layout, vertices, indices) = file;
    let sizes = Sizes {
        page: (1 << 16, 1 << 16),
        most_buffer: 1 << 28,
    };
    let mut store = Store::default();
    let stored = store
        .put_bytes(device, queue, &sizes, &layout, &vertices, &indices)
        .expect("the square is stored");
    let named = |name: &str| or_io::hash::string_hash_str(name);
    let (vertex_buffer, index_buffer) = store.buffers(&stored).expect("its page");
    let mut draws = Vec::new();
    for (at, (stated, bucket, _)) in entities.iter().enumerate() {
        let fed = FedMaterial {
            effect: named(stated.0),
            bucket: *bucket,
            skinned: false,
            parameters: (stated.3.iter())
                .map(|(name, numbers)| (named(name), numbers.clone()))
                .collect(),
            textures: (stated.2.iter())
                .map(|(name, image)| {
                    let (width, height) = (image.width, image.height);
                    let view = uploaded_view(device, queue, width, height, &image.rgba, false);
                    (named(name), view)
                })
                .collect(),
        };
        let plain = renderer.world_material(device, None, WorldBucket::Opaque);
        let mesh = WorldMesh::shared(
            vertex_buffer.clone(),
            index_buffer.clone(),
            Arc::clone(store.layout(&stored).expect("its layout")),
            stored.place.base_vertex as i32,
            stored.place.first_index,
            stored.place.indices,
            plain,
        )
        .fed_by(Some(Arc::new(fed)), 0);
        draws.push(WorldDraw {
            mesh: Arc::new(mesh),
            instances: at as u32..at as u32 + 1,
        });
    }
    let placed: Vec<Mat4> = entities.iter().map(|(_, _, at)| *at).collect();
    let instances: Vec<WorldInstance> = (placed.iter())
        .map(|placed| WorldInstance::of(*placed, [1.0; 4]))
        .collect();
    renderer.set_world(device, queue, &instances, draws);
    let spheres: Vec<[f32; 4]> = (placed.iter())
        .map(|placed| {
            let centre = placed.transform_point3(Vec3::ZERO);
            // What holds the square as it is scaled.
            let radius = placed.transform_vector3(Vec3::new(1.0, 1.0, 0.0)).length();
            [centre.x, centre.y, centre.z, radius]
        })
        .collect();
    renderer.set_world_spheres(&spheres);
    prepared(device, queue, &mut renderer, camera);
    renderer
}

/// Make the draws of a Shaded frame of the world, once every pipeline it asks for has come from its worker.
pub(super) fn prepared(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut ViewportRenderer,
    camera: &OrbitCamera,
) {
    let started = std::time::Instant::now();
    loop {
        renderer.prepare_world_fed(device, queue, camera, ShadingMode::Shaded);
        let report = renderer.world_fed_report().expect("a pack was given");
        if report.pipelines.building() == 0 {
            break;
        }
        assert!(
            started.elapsed().as_secs() < 120,
            "the pipelines never came"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// The G-buffer the same frame fills with the square placed alone in a world by `placed`, with no sun's shadow; and what the frame says it drew.
fn of_a_world(
    on: (&wgpu::Device, &wgpu::Queue),
    pack: &Arc<GamePack>,
    stated: &Stated,
    (camera, placed): (&OrbitCamera, Mat4),
) -> (Vec<Vec<u8>>, crate::world::FedReport) {
    let mut renderer = world_of(on, pack, stated, (camera, &[placed]));
    renderer.set_shadows(false);
    prepared(on.0, on.1, &mut renderer, camera);
    let report = renderer
        .world_fed_report()
        .expect("a pack was given")
        .clone();
    (targets(on.0, on.1, &renderer, camera), report)
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_drawable_in_the_viewport_and_the_same_placed_alone_in_a_world_fill_the_same_gbuffer() {
    const WHAT: &str = "a_drawable_and_the_same_placed_alone_in_a_world_fill_the_same_gbuffer";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    let camera = OrbitCamera {
        yaw: 0.3,
        pitch: std::f32::consts::FRAC_PI_2 - 0.4,
        ..OrbitCamera::default()
    };
    let cases: [Stated; 3] = [
        (
            "default",
            Coverage::Opaque,
            vec![("DiffuseSampler", map(37))],
            vec![("matMaterialColorScale", vec![0.5, 0.0, 0.0, 1.0])],
        ),
        (
            "normal_spec",
            Coverage::Opaque,
            vec![
                ("DiffuseSampler", map(37)),
                ("BumpSampler", map(91)),
                ("SpecSampler", map(13)),
            ],
            vec![
                ("bumpiness", vec![0.75]),
                ("specularIntensityMult", vec![0.5]),
                ("specularFalloffMult", vec![80.0]),
            ],
        ),
        (
            "cutout_fence",
            Coverage::Cutout,
            vec![("DiffuseSampler", map(37))],
            Vec::new(),
        ),
    ];
    for stated in &cases {
        let on = (&device, &queue);
        let drawable = of_a_drawable(on, &pack, stated, &camera);
        let (world, report) = of_a_world(on, &pack, stated, (&camera, Mat4::IDENTITY));
        assert_eq!(report.draws, [1], "{}: one draw an entity", stated.0);
        assert_eq!((report.own, report.refused.len()), (1, 0), "{}", stated.0);
        assert_eq!(drawable.len(), 4);
        // Something is drawn, so that two empty frames are not what agrees.
        let drawn = |target: &[u8]| {
            target
                .chunks(4)
                .filter(|p| p.iter().any(|b| *b != 0))
                .count()
        };
        assert!(
            drawn(&drawable[0]) > 200,
            "{}: {}",
            stated.0,
            drawn(&drawable[0])
        );
        for (at, (one, placed)) in drawable.iter().zip(&world).enumerate() {
            let differing = (one.chunks(4).zip(placed.chunks(4)))
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(differing, 0, "{}: target {at} differs", stated.0);
        }
        // Moved, the entity fills them otherwise: the comparison sees where a surface lands.
        let moved = Mat4::from_translation(Vec3::new(0.5, 0.0, 0.0));
        let (elsewhere, _) = of_a_world(on, &pack, stated, (&camera, moved));
        assert_ne!(elsewhere[0], drawable[0], "{}", stated.0);
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn an_entity_of_a_world_shadows_another_below_it_by_its_own_caster_in_the_cascades() {
    const WHAT: &str = "an_entity_of_a_world_shadows_another_below_it_in_the_cascades";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    let white = Image {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
        srgb: false,
    };
    let stated: Stated = (
        "default",
        Coverage::Opaque,
        vec![("DiffuseSampler", white)],
        Vec::new(),
    );
    // Near, where the first cascades hold the shadow; and from far through a long lens, four times the size, where the last does.
    for (size, distance, fov_y) in [(1.0, 9.0, 60f32), (4.0, 114.0, 10.0)] {
        shadowed_alike((&device, &queue), &pack, &stated, (size, distance, fov_y));
    }
}

/// Hold the shadow a square of `2 * size` metres throws, from `size` metres up, on a floor twice its size in a world to the one the same two surfaces throw as one drawable, seen from `distance` metres above through a lens of `fov_y` degrees.
fn shadowed_alike(
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    pack: &Arc<GamePack>,
    stated: &Stated,
    (size, distance, fov_y): (f32, f32, f32),
) {
    // The sun, travelling across and down, throws the square's shadow half its height along the floor.
    let floor = Mat4::from_scale(Vec3::new(2.0 * size, 2.0 * size, 1.0));
    let top = Mat4::from_translation(Vec3::Z * size) * Mat4::from_scale(Vec3::new(size, size, 1.0));
    // Seen from above and from the side the shadow falls on, so that the square does not hide it.
    let camera = OrbitCamera {
        yaw: std::f32::consts::PI,
        pitch: std::f32::consts::FRAC_PI_2 - 0.2,
        distance,
        fov_y: fov_y.to_radians(),
        ..OrbitCamera::default()
    };
    let on = (device, queue);
    let mut renderer = world_of(on, pack, stated, (&camera, &[floor, top]));
    let sun = Vec3::new(1.0, 0.0, 2.0).normalize();
    renderer.set_game_sun(Some(sun));
    prepared(device, queue, &mut renderer, &camera);
    let report = renderer
        .world_fed_report()
        .expect("a pack was given")
        .clone();
    // Two entities in the camera's view, and each cast once into each cascade its sphere reaches, by its own material's caster.
    assert_eq!(report.draws.len(), 1 + crate::world::shadow::CASCADES);
    assert_eq!(report.draws[0], 2);
    assert!(report.draws[1..].iter().sum::<usize>() >= 2, "{report:?}");
    let ((), record) = crate::recorder::recording(|| {
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.render(&mut encoder, queue, &camera, ShadingMode::Shaded);
        queue.submit([encoder.finish()]);
    });
    let cast = record
        .pass("sun-shadow-cast")
        .expect("the cascades are cast");
    assert!(!cast.draws.is_empty());
    let own = |draw: &crate::recorder::DrawRecord| {
        draw.effect == "default" && draw.technique == "wdcascade_draw"
    };
    assert!(cast.draws.iter().all(own), "{:?}", cast.draws);
    // How bright the floor is at a place of the world, as a frame draws it.
    let lit = |renderer: &ViewportRenderer, at: Vec3| {
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.render(&mut encoder, queue, &camera, ShadingMode::Shaded);
        queue.submit([encoder.finish()]);
        let read = crate::game_shaders::frame::read_back;
        let texture = renderer.colour_texture();
        let pixels = read(device, queue, texture, renderer.colour_format, SIDE).bytes;
        let clip = camera.view_proj(1.0).project_point3(at);
        let x = ((clip.x * 0.5 + 0.5) * SIDE as f32) as usize;
        let y = ((0.5 - clip.y * 0.5) * SIDE as f32) as usize;
        let pixel = &pixels[4 * (y * SIDE as usize + x)..][..3];
        pixel.iter().map(|part| u32::from(*part)).sum::<u32>()
    };
    // Under the square's shadow, beside the square; and as far the other side of it, in the sun.
    let (shaded, sunlit) = (Vec3::X * -1.25 * size, Vec3::X * 1.5 * size);
    let (dark, bright) = (lit(&renderer, shaded), lit(&renderer, sunlit));
    assert!(dark < bright, "the shadow is {dark} and the sun {bright}");
    // The same two surfaces as one drawable, whose shadow is the one tile fitted to it, are as dark and as bright there.
    let moved = |by: Mat4| {
        let mut moved = surface();
        for position in &mut moved.positions {
            *position = by.transform_point3(Vec3::from(*position)).to_array();
        }
        moved
    };
    let material = Material {
        effect: stated.0.into(),
        textures: (stated.2.iter())
            .map(|(name, image)| (name.to_string(), image.clone()))
            .collect(),
        ..Material::default()
    };
    let mut drawable = ViewportRenderer::new(
        device,
        queue,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        SIDE,
        SIDE,
    );
    let surfaces = [(moved(floor), material.clone()), (moved(top), material)];
    drawable
        .prepare_deferred(device, queue, pack, &surfaces)
        .expect("the deferred passes prepare");
    drawable.set_game_sun(Some(sun));
    let (one_dark, one_bright) = (lit(&drawable, shaded), lit(&drawable, sunlit));
    assert!(one_dark < one_bright, "{one_dark} and {one_bright}");
    assert!(dark.abs_diff(one_dark) <= 6, "{dark} and {one_dark}");
    assert!(
        bright.abs_diff(one_bright) <= 6,
        "{bright} and {one_bright}"
    );
    // With shadows set off the two places are lit alike.
    renderer.set_shadows(false);
    prepared(device, queue, &mut renderer, &camera);
    let (open, bright) = (lit(&renderer, shaded), lit(&renderer, sunlit));
    assert_eq!(open, bright);
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_material_of_an_effect_the_pack_lacks_is_drawn_by_the_games_default_effect_and_marked_where_asked(
) {
    const WHAT: &str = "a_material_of_an_effect_the_pack_lacks_is_drawn_by_the_default_effect";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    let camera = OrbitCamera {
        yaw: 0.3,
        pitch: std::f32::consts::FRAC_PI_2 - 0.4,
        ..OrbitCamera::default()
    };
    let maps = vec![("DiffuseSampler", map(37))];
    let own: Stated = ("default", Coverage::Opaque, maps.clone(), Vec::new());
    let lacking: Stated = ("an effect of no pack", Coverage::Opaque, maps, Vec::new());
    let on = (&device, &queue);
    // By the default effect with its own map, the square fills the G-buffer as one whose effect is the default.
    let (wanted, _) = of_a_world(on, &pack, &own, (&camera, Mat4::IDENTITY));
    let (drawn, report) = of_a_world(on, &pack, &lacking, (&camera, Mat4::IDENTITY));
    assert_eq!(drawn, wanted);
    assert_eq!((report.own, report.draws[0]), (0, 1));
    assert_eq!(report.by_default.values().sum::<usize>(), 1);
    // The overlay marks it where a person asks, and nowhere else: the frame of what its own effect draws is as it was.
    let picture = |stated: &Stated, marked: bool| {
        let mut renderer = world_of(on, &pack, stated, (&camera, &[Mat4::IDENTITY]));
        renderer.set_world_refusals_marked(marked);
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.render(&mut encoder, &queue, &camera, ShadingMode::Shaded);
        queue.submit([encoder.finish()]);
        let read = crate::game_shaders::frame::read_back;
        let texture = renderer.colour_texture();
        read(&device, &queue, texture, renderer.colour_format, SIDE).bytes
    };
    let differing =
        |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count();
    assert!(differing(&picture(&lacking, false), &picture(&lacking, true)) > 200);
    assert_eq!(differing(&picture(&own, false), &picture(&own, true)), 0);
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn an_entity_out_of_the_cameras_sight_is_cast_into_the_cascades_and_drawn_in_no_view_of_the_camera()
{
    const WHAT: &str = "an_entity_out_of_the_cameras_sight_is_cast_into_the_cascades";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    let white = Image {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
        srgb: false,
    };
    let maps = vec![("DiffuseSampler", white)];
    let stated: Stated = ("default", Coverage::Opaque, maps, Vec::new());
    // A floor seen from 9 m above through a narrow lens, and a square 20 m up along the way to the sun: behind the camera, and its shadow in the middle of the floor.
    let sun = Vec3::new(1.0, 0.0, 2.0).normalize();
    let floor = Mat4::from_scale(Vec3::new(4.0, 4.0, 1.0));
    let above = Mat4::from_translation(sun * (20.0 / sun.z));
    let camera = OrbitCamera {
        yaw: std::f32::consts::PI,
        pitch: std::f32::consts::FRAC_PI_2 - 0.2,
        distance: 9.0,
        fov_y: 30f32.to_radians(),
        ..OrbitCamera::default()
    };
    let on = (&device, &queue);
    let lit = |renderer: &ViewportRenderer, at: Vec3| {
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.render(&mut encoder, &queue, &camera, ShadingMode::Shaded);
        queue.submit([encoder.finish()]);
        let read = crate::game_shaders::frame::read_back;
        let texture = renderer.colour_texture();
        let pixels = read(&device, &queue, texture, renderer.colour_format, SIDE).bytes;
        let clip = camera.view_proj(1.0).project_point3(at);
        let x = ((clip.x * 0.5 + 0.5) * SIDE as f32) as usize;
        let y = ((0.5 - clip.y * 0.5) * SIDE as f32) as usize;
        let pixel = &pixels[4 * (y * SIDE as usize + x)..][..3];
        pixel.iter().map(|part| u32::from(*part)).sum::<u32>()
    };
    let mut renderer = world_of(on, &pack, &stated, (&camera, &[floor, above]));
    renderer.set_game_sun(Some(sun));
    prepared(&device, &queue, &mut renderer, &camera);
    let report = renderer
        .world_fed_report()
        .expect("a pack was given")
        .clone();
    // The camera's view draws the floor alone, and the cascades both.
    assert_eq!(report.draws[0], 1, "{report:?}");
    assert!(report.draws[1..].iter().sum::<usize>() >= 2, "{report:?}");
    let (under, beside) = (Vec3::ZERO, Vec3::new(0.0, 2.5, 0.0));
    let (dark, bright) = (lit(&renderer, under), lit(&renderer, beside));
    assert!(dark < bright, "the shadow is {dark} and the sun {bright}");
    // With the square left out, the middle of the floor is as bright as its side.
    let mut alone = world_of(on, &pack, &stated, (&camera, &[floor]));
    alone.set_game_sun(Some(sun));
    prepared(&device, &queue, &mut alone, &camera);
    assert_eq!(lit(&alone, under), lit(&alone, beside));
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn an_entity_inside_its_fade_band_covers_the_share_of_pixels_its_stipple_states_and_takes_the_ambient_its_bytes_scale(
) {
    use crate::world::FedEntity;
    use or_world_gta5::profile::{coverage, draw_values, EntityWord};
    const WHAT: &str = "an_entity_inside_its_fade_band_covers_the_share_its_stipple_states";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    let white = Image {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
        srgb: false,
    };
    let maps = vec![("DiffuseSampler", white)];
    let stated: Stated = ("default", Coverage::Opaque, maps, Vec::new());
    let camera = OrbitCamera {
        pitch: std::f32::consts::FRAC_PI_2 - 0.01,
        distance: 1.5,
        ..OrbitCamera::default()
    };
    let on = (&device, &queue);
    // The G-buffer of the square placed alone as `entity` says, and the technique its draw took.
    let drawn = |entity: FedEntity| {
        let mut renderer = world_of(on, &pack, &stated, (&camera, &[Mat4::IDENTITY]));
        renderer.set_shadows(false);
        renderer.set_world_entities(&[entity]);
        prepared(&device, &queue, &mut renderer, &camera);
        let (targets, record) =
            crate::recorder::recording(|| targets(&device, &queue, &renderer, &camera));
        let pass = record.pass("viewport-gbuffer-pass").expect("the G-buffer");
        let technique = pass.draws.first().map(|draw| draw.technique.clone());
        (targets, technique.unwrap_or_default())
    };
    let covered = |target: &[u8]| {
        let pixels = target.chunks(4);
        pixels.filter(|p| p.iter().any(|b| *b != 0)).count()
    };
    let (whole, technique) = drawn(FedEntity::default());
    assert_eq!(technique, "deferred_draw");
    let all = covered(&whole[0]);
    assert!(
        all * 2 > (SIDE * SIDE) as usize,
        "the square is seen: {all}"
    );
    // Inside its band it is drawn by the technique that clips, and covers the share of pixels its stipple states: none, a quarter, a half, three quarters, and the whole in the band's last steps.
    for fade in [0.02f32, 0.2, 0.5, 0.75, 0.9] {
        let values = draw_values(EntityWord::UNSTATED, fade);
        let wanted = coverage(or_world_gta5::profile::alpha_of(fade));
        assert!(values.fading && (wanted < 1.0 || fade == 0.9));
        let (faded, technique) = drawn(values.into());
        assert_eq!(technique, "deferredalphaclip_draw", "{fade}");
        let share = covered(&faded[0]) as f32 / all as f32;
        // The square's edge does not fall on a whole square of the pattern, so the share is the pattern's but for a row or a column of pixels.
        assert!(
            (share - wanted).abs() < 0.02,
            "{fade}: {share} is not {wanted}"
        );
    }
    // An entity whose archetype has its ambient scaled writes the natural scale its byte states into the target that holds it: of what the byte takes off the whole, a byte of 128 takes the share (255 - 128) / 255 that a byte of nought takes.
    let scaled = |natural: u8| {
        let word = EntityWord {
            natural,
            artificial: 255,
            scales_ambient: true,
            ..EntityWord::UNSTATED
        };
        let (targets, _) = drawn(draw_values(word, 1.0).into());
        let middle = 4 * ((SIDE / 2) * SIDE + SIDE / 2) as usize;
        // The target holds the root of half the scale.
        (f32::from(targets[3][middle]) / 255.0).powi(2)
    };
    let (whole, half, none) = (scaled(254), scaled(128), scaled(0));
    assert!(whole > half && half > none, "{whole} {half} {none}");
    let share = (whole - half) / (whole - none);
    let wanted = (254.0 - 128.0) / 254.0;
    assert!((share - wanted).abs() < 0.03, "{share} is not {wanted}");
}

/// How many pixels of two targets differ in a channel `channels` names by its place, and in any other.
fn differing_in(before: &[u8], after: &[u8], channels: [bool; 4]) -> (usize, usize) {
    let (mut named, mut other) = (0, 0);
    for (a, b) in before.chunks(4).zip(after.chunks(4)) {
        let differs = |wanted: bool| (0..4).any(|at| channels[at] == wanted && a[at] != b[at]);
        named += usize::from(differs(true));
        other += usize::from(differs(false));
    }
    (named, other)
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_decal_over_a_wall_changes_the_targets_its_pass_writes_where_its_alpha_covers_and_no_other() {
    use or_io::gta5::shaders::render_state as rs;
    use or_world_gta5::profile::bucket;
    const WHAT: &str = "a_decal_over_a_wall_changes_the_targets_its_pass_writes";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    let camera = OrbitCamera {
        yaw: 0.3,
        pitch: std::f32::consts::FRAC_PI_2 - 0.4,
        ..OrbitCamera::default()
    };
    let on = (&device, &queue);
    // A map of one colour and one alpha.
    let flat = |rgb: [u8; 3], alpha: u8| Image {
        width: 1,
        height: 1,
        rgba: vec![rgb[0], rgb[1], rgb[2], alpha],
        srgb: false,
    };
    let wall: Stated = (
        "default",
        Coverage::Opaque,
        vec![("DiffuseSampler", flat([40, 200, 90], 255))],
        Vec::new(),
    );
    // The G-buffer of the wall with, over its middle, a decal of `effect` whose map has the alpha `alpha`, by `pack`; and what the frame says and records of it.
    let over = |pack: &Arc<GamePack>, effect: &'static str, alpha: u8| {
        let decal: Stated = (
            effect,
            Coverage::Opaque,
            vec![
                ("DiffuseSampler", flat([230, 30, 200], alpha)),
                ("BumpSampler", flat([200, 90, 255], 255)),
                ("SpecSampler", flat([255, 255, 255], 255)),
            ],
            Vec::new(),
        );
        let lifted = Mat4::from_translation(Vec3::Z * 0.01) * Mat4::from_scale(Vec3::splat(0.5));
        let entities = [
            (&wall, bucket::OPAQUE, Mat4::IDENTITY),
            (&decal, bucket::DECAL, lifted),
        ];
        let mut renderer = world_of_each(on, pack, &entities, &camera);
        renderer.set_shadows(false);
        prepared(&device, &queue, &mut renderer, &camera);
        let report = renderer.world_fed_report().expect("a pack").clone();
        let (targets, record) =
            crate::recorder::recording(|| targets(&device, &queue, &renderer, &camera));
        (targets, report, record)
    };
    let (bare, _) = of_a_world(on, &pack, &wall, (&camera, Mat4::IDENTITY));
    // The masks each effect's pass of the G-buffer states for the four targets, read from the pack and not written here.
    let stated = |effect: &str| {
        let pass = (pack.manifest().effects.iter())
            .find(|e| e.name == effect)
            .and_then(|e| e.techniques.iter().find(|t| t.name == "deferred_draw"))
            .and_then(|t| t.passes.first())
            .expect("the pass");
        let masks = [
            rs::COLORWRITEENABLE,
            rs::COLORWRITEENABLE1,
            rs::COLORWRITEENABLE2,
            rs::COLORWRITEENABLE3,
        ];
        masks.map(|state| {
            let found = pass.states.iter().find(|s| s.state == state);
            let mask = found.expect("the pass states the mask").value;
            [0, 1, 2, 3].map(|channel| mask & (1 << channel) != 0)
        })
    };
    for effect in ["decal", "normal_spec_decal", "spec_decal"] {
        let masks = stated(effect);
        let (with, report, record) = over(&pack, effect, 255);
        // The wall by the G-buffer's technique, then the decal by its own after it, in the one pass.
        assert_eq!((report.draws[0], report.decal_draws), (1, 1), "{effect}");
        assert_eq!((report.own, report.own_decals), (2, 1), "{effect}");
        assert!(report.not_drawn_yet.is_empty(), "{effect}");
        let pass = record.pass("viewport-gbuffer-pass").expect("the G-buffer");
        let drew: Vec<(&str, &str)> = (pass.draws.iter())
            .map(|draw| (draw.effect.as_str(), draw.technique.as_str()))
            .collect();
        assert_eq!(
            drew,
            [("default", "deferred_draw"), (effect, "deferred_draw")]
        );
        for (at, mask) in masks.iter().enumerate() {
            let (written, kept) = differing_in(&bare[at], &with[at], *mask);
            // A channel the pass's mask leaves out is as the wall left it, byte for byte.
            assert_eq!(kept, 0, "{effect}: target {at} outside its mask");
            if at == 0 {
                assert!(
                    mask[..3] == [true; 3] && written > 200,
                    "{effect}: {written}"
                );
            }
        }
        // Where its alpha covers nothing, it changes nothing.
        let (clear, _, _) = over(&pack, effect, 0);
        for (at, (clear, bare)) in clear.iter().zip(&bare).enumerate() {
            let changed = differing_in(bare, clear, [true; 4]).0;
            assert_eq!(
                changed, 0,
                "{effect}: a decal of no alpha changes target {at}"
            );
        }
    }
    // The check reads the mask: with the normal's stated as written whole, the decal that left it alone writes it.
    let normal = (rs::COLORWRITEENABLE1, 0b1111);
    let forced = super::tests::stating(pack.manifest(), ("decal", "deferred_draw"), normal);
    let forced = Arc::new(pack.with_manifest(forced));
    let (with, _, _) = over(&forced, "decal", 255);
    let (written, _) = differing_in(&bare[1], &with[1], [true; 4]);
    assert!(
        written > 200,
        "the normal is written once its mask is: {written}"
    );
}

/// The frame `renderer` shows of a Shaded world from `camera`, as the bytes of its colour target.
pub(super) fn shown(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &ViewportRenderer,
    camera: &OrbitCamera,
) -> Vec<u8> {
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(&mut encoder, queue, camera, ShadingMode::Shaded);
    queue.submit([encoder.finish()]);
    let read = crate::game_shaders::frame::read_back;
    let texture = renderer.colour_texture();
    read(device, queue, texture, renderer.colour_format, SIDE).bytes
}

/// The pixel of a frame of [`shown`] the point `at` of the world falls on, from `camera`.
pub(super) fn pixel_at(pixels: &[u8], camera: &OrbitCamera, at: Vec3) -> [u8; 3] {
    let clip = camera.view_proj(1.0).project_point3(at);
    let x = ((clip.x * 0.5 + 0.5) * SIDE as f32) as usize;
    let y = ((0.5 - clip.y * 0.5) * SIDE as f32) as usize;
    let pixel = &pixels[4 * (y * SIDE as usize + x)..][..3];
    [pixel[0], pixel[1], pixel[2]]
}

/// A map of one colour and one alpha.
pub(super) fn flat(rgb: [u8; 3], alpha: u8) -> Image {
    Image {
        width: 1,
        height: 1,
        rgba: vec![rgb[0], rgb[1], rgb[2], alpha],
        srgb: false,
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn what_blends_is_blended_as_its_pass_states_and_by_its_entitys_alpha() {
    use crate::world::FedEntity;
    use or_io::gta5::shaders::render_state as rs;
    use or_world_gta5::profile::{bucket, draw_values, EntityWord};
    const WHAT: &str = "what_blends_is_blended_as_its_pass_states_and_by_its_entitys_alpha";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    let camera = OrbitCamera {
        pitch: std::f32::consts::FRAC_PI_2 - 0.2,
        distance: 6.0,
        ..OrbitCamera::default()
    };
    let on = (&device, &queue);
    let wall: Stated = (
        "default",
        Coverage::Opaque,
        vec![("DiffuseSampler", flat([90, 90, 90], 255))],
        Vec::new(),
    );
    // What is seen in the middle of a wall with a square of `stated` over it, its entity fed as `entity`, by `pack`.
    let middle = |pack: &Arc<GamePack>, stated: Option<&Stated>, entity: FedEntity| {
        let mut entities = vec![(&wall, bucket::OPAQUE, Mat4::from_scale(Vec3::splat(2.0)))];
        let lifted = Mat4::from_translation(Vec3::Z * 0.5);
        entities.extend(stated.map(|stated| (stated, bucket::ALPHA, lifted)));
        let mut renderer = world_of_each(on, pack, &entities, &camera);
        renderer.set_shadows(false);
        renderer.set_world_entities(&[FedEntity::default(), entity]);
        prepared(&device, &queue, &mut renderer, &camera);
        let pixels = shown(&device, &queue, &renderer, &camera);
        pixel_at(&pixels, &camera, Vec3::new(0.0, 0.0, 0.5))
    };
    let sum = |pixel: [u8; 3]| pixel.iter().map(|part| u32::from(*part)).sum::<u32>();
    let whole = FedEntity::default();
    let bare = sum(middle(&pack, None, whole));
    // A surface that glows and is added to what is behind it: its pass states that it adds, and the wall is brighter under it.
    let glow: Stated = (
        "emissive_additive_alpha",
        Coverage::Blended,
        vec![("DiffuseSampler", flat([60, 60, 60], 255))],
        vec![("emissiveMultiplier", vec![1.0])],
    );
    const ADDED: (&str, &str) = ("emissive_additive_alpha", "lightweight0_draw");
    let states = |effect: &str| {
        (pack.manifest().effects.iter())
            .find(|e| e.name == effect)
            .and_then(|e| e.techniques.iter().find(|t| t.name == ADDED.1))
            .and_then(|t| t.passes.first())
            .map(|pass| pass.states.clone())
            .unwrap_or_default()
    };
    let adds = states(ADDED.0)
        .iter()
        .any(|s| s.state == rs::DESTBLEND && s.value == 2);
    assert!(adds, "the pass states that what is there is kept whole");
    let added = sum(middle(&pack, Some(&glow), whole));
    assert!(added > bare, "added {added} to {bare}");
    // The check reads the pass: stated as covering what is there, the same surface darkens the wall to its own colour.
    let covering = super::tests::stating(pack.manifest(), ADDED, (rs::DESTBLEND, 1));
    let covering = Arc::new(pack.with_manifest(covering));
    let covered = sum(middle(&covering, Some(&glow), whole));
    assert!(covered < added, "covered {covered}, added {added}");
    // A surface of a pass that states nothing blends by its alpha, and by its entity's: half gone, it lies between the wall and the surface whole.
    let dark: Stated = (
        "default",
        Coverage::Blended,
        vec![("DiffuseSampler", flat([0, 0, 0], 255))],
        Vec::new(),
    );
    assert!(states("default").is_empty());
    let full = sum(middle(&pack, Some(&dark), whole));
    let fading: FedEntity = draw_values(EntityWord::UNSTATED, 0.5).into();
    assert!(fading.alpha > 0.49 && fading.alpha < 0.51);
    let half = sum(middle(&pack, Some(&dark), fading));
    assert!(
        full < bare,
        "the surface covers the wall: {full} and {bare}"
    );
    assert!(full < half && half < bare, "{full}, {half}, {bare}");
    let gone: FedEntity = draw_values(EntityWord::UNSTATED, 0.0).into();
    assert_eq!(sum(middle(&pack, Some(&dark), gone)), bare);
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn what_blends_reads_the_suns_shadow_of_the_cascades_for_itself() {
    use or_world_gta5::profile::bucket;
    const WHAT: &str = "what_blends_reads_the_suns_shadow_of_the_cascades_for_itself";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    let on = (&device, &queue);
    let white = |coverage| -> Stated {
        let maps = vec![("DiffuseSampler", flat([255, 255, 255], 255))];
        ("default", coverage, maps, Vec::new())
    };
    let (blended, opaque) = (white(Coverage::Blended), white(Coverage::Opaque));
    // A floor that blends, drawn over the lit frame by its forward technique, and a square a metre above half of it that the sun, travelling across and down, throws a shadow of onto the floor beside it.
    let floor = Mat4::from_scale(Vec3::new(2.0, 2.0, 1.0));
    let top = Mat4::from_translation(Vec3::Z);
    let camera = OrbitCamera {
        yaw: std::f32::consts::PI,
        pitch: std::f32::consts::FRAC_PI_2 - 0.2,
        distance: 9.0,
        ..OrbitCamera::default()
    };
    // ⚠ Under it a ground that is opaque: with no sky, a frame shows its background wherever nothing opaque was drawn, whatever blends there.
    let ground = Mat4::from_translation(Vec3::Z * -0.05) * Mat4::from_scale(Vec3::splat(3.0));
    let entities = [
        (&opaque, bucket::OPAQUE, ground),
        (&blended, bucket::ALPHA, floor),
        (&opaque, bucket::OPAQUE, top),
    ];
    let mut renderer = world_of_each(on, &pack, &entities, &camera);
    renderer.set_game_sun(Some(Vec3::new(1.0, 0.0, 2.0).normalize()));
    prepared(&device, &queue, &mut renderer, &camera);
    let report = renderer.world_fed_report().expect("a pack").clone();
    assert_eq!(
        (report.draws[0], report.forward_draws),
        (2, 1),
        "{report:?}"
    );
    let lit = |renderer: &ViewportRenderer, at: Vec3| {
        let pixels = shown(&device, &queue, renderer, &camera);
        let pixel = pixel_at(&pixels, &camera, at);
        pixel.iter().map(|part| u32::from(*part)).sum::<u32>()
    };
    // Under the square's shadow, beside the square; and as far the other side of it, in the sun.
    let (shaded, sunlit) = (Vec3::X * -1.25, Vec3::X * 1.5);
    let (dark, bright) = (lit(&renderer, shaded), lit(&renderer, sunlit));
    assert!(dark < bright, "the shadow is {dark} and the sun {bright}");
    // With shadows set off the two places are lit alike.
    renderer.set_shadows(false);
    prepared(&device, &queue, &mut renderer, &camera);
    let (open, bright) = (lit(&renderer, shaded), lit(&renderer, sunlit));
    assert_eq!(open, bright);
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_surface_that_glows_writes_how_much_into_the_gbuffer_by_its_own_program() {
    const WHAT: &str = "a_surface_that_glows_writes_how_much_into_the_gbuffer_by_its_own_program";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    let camera = OrbitCamera {
        pitch: std::f32::consts::FRAC_PI_2 - 0.01,
        distance: 1.5,
        ..OrbitCamera::default()
    };
    // The blue of the fourth target in the middle of a square of `effect` whose material glows by `by`: how much it emits, over sixteen.
    let glow = |effect: &'static str, by: f32| {
        let stated: Stated = (
            effect,
            Coverage::Opaque,
            vec![("DiffuseSampler", flat([200, 200, 200], 255))],
            vec![("emissiveMultiplier", vec![by])],
        );
        let (targets, report) =
            of_a_world((&device, &queue), &pack, &stated, (&camera, Mat4::IDENTITY));
        assert_eq!((report.own, report.draws[0]), (1, 1), "{effect}");
        let middle = 4 * ((SIDE / 2) * SIDE + SIDE / 2) as usize;
        targets[3][middle + 2]
    };
    // An opaque surface that glows needs no pass of its own: its program of the G-buffer writes it, the more the more its material states.
    for effect in ["emissive", "emissivestrong"] {
        let (none, some, more) = (glow(effect, 0.0), glow(effect, 2.0), glow(effect, 8.0));
        assert_eq!(none, 0, "{effect}");
        assert!(some > 0 && more > some, "{effect}: {some} and {more}");
    }
    assert_eq!(glow("default", 8.0), 0, "a surface that does not glow");
}
#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_window_is_drawn_by_its_glass_effect_after_the_lit_frame_and_the_wall_behind_shows_through_it()
{
    use or_world_gta5::profile::bucket;
    const WHAT: &str = "a_window_is_drawn_by_its_glass_effect_after_the_lit_frame";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    let camera = OrbitCamera {
        pitch: std::f32::consts::FRAC_PI_2 - 0.2,
        distance: 6.0,
        ..OrbitCamera::default()
    };
    let on = (&device, &queue);
    let wall = |rgb: [u8; 3]| -> Stated {
        let maps = vec![("DiffuseSampler", flat(rgb, 255))];
        ("default", Coverage::Opaque, maps, Vec::new())
    };
    let glass = |effect: &'static str, alpha: u8| -> Stated {
        let maps = vec![
            ("DiffuseSampler", flat([90, 90, 90], alpha)),
            ("BumpSampler", flat([128, 128, 255], 255)),
            ("SpecSampler", flat([0, 0, 0], 255)),
        ];
        (effect, Coverage::Blended, maps, Vec::new())
    };
    // A wall twice the size of the frame's middle, and windows over it as `windows` state them and stand: what the frame shows, says and records.
    let frame = |wall: &Stated, windows: &[(&Stated, Mat4)]| {
        let mut entities = vec![(wall, bucket::OPAQUE, Mat4::from_scale(Vec3::splat(2.0)))];
        entities.extend(
            windows
                .iter()
                .map(|(stated, at)| (*stated, bucket::ALPHA, *at)),
        );
        let mut renderer = world_of_each(on, &pack, &entities, &camera);
        renderer.set_shadows(false);
        prepared(&device, &queue, &mut renderer, &camera);
        let report = renderer.world_fed_report().expect("a pack").clone();
        let (pixels, record) =
            crate::recorder::recording(|| shown(&device, &queue, &renderer, &camera));
        (pixels, report, record)
    };
    let lifted = |by: f32| Mat4::from_translation(Vec3::Z * by);
    let (red, green) = (wall([200, 40, 40]), wall([40, 200, 40]));
    for effect in ["glass_pv", "glass_env", "glass_spec", "glass_emissivenight"] {
        let half = glass(effect, 110);
        let (through, report, record) = frame(&red, &[(&half, lifted(0.5))]);
        // The wall into the G-buffer, and the window by its own forward technique into the pass over the lit frame.
        assert_eq!((report.draws[0], report.forward_draws), (1, 1), "{effect}");
        assert_eq!((report.own, report.own_forward), (2, 1), "{effect}");
        assert!(report.not_drawn_yet.is_empty(), "{effect}: {report:?}");
        let over = record.pass("viewport-blended-pass").expect("the pass");
        let drew: Vec<(&str, &str)> = (over.draws.iter())
            .map(|draw| (draw.effect.as_str(), draw.technique.as_str()))
            .collect();
        assert_eq!(drew, [(effect, "lightweight0_draw")]);
        let lit = record
            .passes
            .iter()
            .position(|p| p.label == "viewport-lighting-pass");
        let blended = record
            .passes
            .iter()
            .position(|p| p.label == "viewport-blended-pass");
        assert!(
            lit.is_some() && lit < blended,
            "{effect}: after the lit frame"
        );
        // The window changes what is seen of the wall, and the wall is still seen through it: another wall behind the same window is another picture there.
        let (bare, _, _) = frame(&red, &[]);
        let (other, _, _) = frame(&green, &[(&half, lifted(0.5))]);
        let middle = |pixels: &[u8]| pixel_at(pixels, &camera, Vec3::new(0.0, 0.0, 0.5));
        assert_ne!(
            middle(&through),
            middle(&bare),
            "{effect}: the window is seen"
        );
        let (seen, behind) = (middle(&through), middle(&other));
        assert!(
            seen[0] > behind[0] + 20 && behind[1] > seen[1] + 20,
            "{effect}: the wall shows through, {seen:?} over red and {behind:?} over green"
        );
    }
    // Two windows one before the other are drawn the farther first, in whichever order the world holds them.
    let (near, far) = (glass("glass_pv", 110), glass("glass_env", 110));
    for windows in [
        [(&near, lifted(1.0)), (&far, lifted(0.4))],
        [(&far, lifted(0.4)), (&near, lifted(1.0))],
    ] {
        let (_, report, record) = frame(&red, &windows);
        assert_eq!(report.forward_draws, 2);
        let over = record.pass("viewport-blended-pass").expect("the pass");
        let drew: Vec<&str> = over.draws.iter().map(|draw| draw.effect.as_str()).collect();
        assert_eq!(drew, ["glass_env", "glass_pv"]);
    }
    // A mirror's programs read its own view of the world, which no pass draws: the default effect draws it in their place, and it is listed with that reason.
    let mirror = glass("mirror_default", 255);
    let (_, report, record) = frame(&red, &[(&mirror, lifted(0.5))]);
    let listed: Vec<(&str, &str)> = (report.by_default.keys())
        .map(|(effect, why)| (effect.as_str(), why.as_str()))
        .collect();
    let why = or_world_gta5::profile::unfed_effect("mirror_default").expect("a reason");
    assert_eq!(listed, [("mirror_default", why)]);
    let over = record.pass("viewport-blended-pass").expect("the pass");
    let drew: Vec<&str> = over.draws.iter().map(|draw| draw.effect.as_str()).collect();
    assert_eq!(drew, ["default"]);
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_river_and_a_pool_are_drawn_by_their_own_technique_with_the_sea_and_a_river_flows_with_the_clock(
) {
    use crate::game_shaders::lighting::Day;
    use crate::game_shaders::water::WaterTextures;
    use or_world_gta5::profile::{bucket, WATER_TECHNIQUES};
    const WHAT: &str = "a_river_and_a_pool_are_drawn_by_their_own_technique_with_the_sea";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    let camera = OrbitCamera {
        pitch: std::f32::consts::FRAC_PI_2 - 0.2,
        distance: 6.0,
        ..OrbitCamera::default()
    };
    let on = (&device, &queue);
    let bed: Stated = {
        let maps = vec![("DiffuseSampler", flat([200, 40, 40], 255))];
        ("default", Coverage::Opaque, maps, Vec::new())
    };
    // Water that flows along its first coordinate, and whose ripples stand still but for the flow.
    let water = |effect: &'static str| -> Stated {
        let maps = vec![("FlowSampler", flat([255, 128, 0], 255))];
        let still = vec![("RippleSpeed", vec![0.0])];
        (effect, Coverage::Blended, maps, still)
    };
    // A world of a bed and a sheet of `stated` water over it, under a day, with a sea of no sheet to lend the water its maps.
    let world = |stated: &Stated| {
        let entities = [
            (&bed, bucket::OPAQUE, Mat4::from_scale(Vec3::splat(2.0))),
            (stated, bucket::WATER, Mat4::from_translation(Vec3::Z * 0.5)),
        ];
        let mut renderer = world_of_each(on, &pack, &entities, &camera);
        renderer.set_shadows(false);
        let some = |seed: u8| Some(map(seed));
        renderer.set_water_textures(WaterTextures {
            bump: some(3),
            bump2: some(7),
            foam: some(11),
            fog: some(13),
            noise: some(17),
        });
        renderer.set_day(Some(Day {
            hours: 12.0,
            ..Day::default()
        }));
        renderer.set_sky_background(true);
        renderer.set_world_sea(Some(Arc::new(crate::world::WorldSea {
            sea: Default::default(),
            tune: Default::default(),
            weather: Default::default(),
        })));
        renderer
    };
    let at = |renderer: &mut ViewportRenderer, seconds: f32| {
        renderer.set_game_seconds(Some(seconds));
        renderer.prepare_game_frame(&device, &queue);
        prepared(&device, &queue, renderer, &camera);
        // Once more, so that the frame makes the depth the water reads.
        prepared(&device, &queue, renderer, &camera);
        let report = renderer.world_fed_report().expect("a pack").clone();
        let (pixels, record) =
            crate::recorder::recording(|| shown(&device, &queue, renderer, &camera));
        (pixels, report, record)
    };
    let cases = [
        ("water_river", WATER_TECHNIQUES[0]),
        ("water_riverlod", WATER_TECHNIQUES[0]),
        ("water_fountain", WATER_TECHNIQUES[0]),
        ("water_poolenv", WATER_TECHNIQUES[1]),
        ("water_shallow", WATER_TECHNIQUES[1]),
    ];
    for (effect, technique) in cases {
        let stated = water(effect);
        let mut renderer = world(&stated);
        let (_, report, record) = at(&mut renderer, 3.0);
        // The bed into the G-buffer, and the water by its own technique into the pass of the sea.
        assert_eq!((report.draws[0], report.water_draws), (1, 1), "{effect}");
        assert_eq!((report.own, report.own_water), (2, 1), "{effect}");
        assert!(report.not_drawn_yet.is_empty(), "{effect}: {report:?}");
        assert!(report.refused.is_empty(), "{effect}: {report:?}");
        let sea = record.pass(SEA_PASS).expect("the pass of the water");
        let drew: Vec<(&str, &str)> = (sea.draws.iter())
            .map(|draw| (draw.effect.as_str(), draw.technique.as_str()))
            .collect();
        assert_eq!(drew, [(effect, technique)]);
        // After the light, and before the fog, the sky and what blends.
        let place = |label: &str| record.passes.iter().position(|p| p.label == label);
        let water_at = place(SEA_PASS);
        assert!(place("viewport-lighting-pass") < water_at, "{effect}");
        for later in [FOG_PASS, "viewport-sky-pass", "viewport-blended-pass"] {
            let later_at = place(later);
            assert!(
                later_at.is_some() && water_at < later_at,
                "{effect}: {later}"
            );
        }
    }
    // A river's surface is another picture at another moment of the clock, and the same one at the same moment.
    let river = water("water_river");
    let mut renderer = world(&river);
    let middle = Vec3::new(0.0, 0.0, 0.5);
    let (first, _, _) = at(&mut renderer, 3.0);
    let (later, _, _) = at(&mut renderer, 3.2);
    let (again, _, _) = at(&mut renderer, 3.0);
    let (bare, _, _) = at(&mut world(&bed), 3.0);
    assert_ne!(
        pixel_at(&first, &camera, middle),
        pixel_at(&bare, &camera, middle),
        "the river is seen"
    );
    assert!(first != later, "the river flows with the clock");
    assert!(first == again, "and stands as it stood at the same moment");
    // A river's foam reads what no pass leaves: it is not drawn, and listed with the reason.
    let foam = water("water_riverfoam");
    let (_, report, _) = at(&mut world(&foam), 3.0);
    let listed: Vec<(&str, &str)> = (report.refused.keys())
        .map(|(effect, why)| (effect.as_str(), why.as_str()))
        .collect();
    let why = or_world_gta5::profile::unfed_effect("water_riverfoam").expect("a reason");
    assert_eq!(listed, [("water_riverfoam", why)]);
    assert_eq!(report.water_draws, 0);
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_far_pane_of_glass_is_fogged_as_the_wall_beside_it_is() {
    use crate::game_shaders::lighting::Day;
    use or_world_gta5::profile::bucket;
    const WHAT: &str = "a_far_pane_of_glass_is_fogged_as_the_wall_beside_it_is";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    // From far above, so that both lie deep in the fog.
    let camera = OrbitCamera {
        pitch: std::f32::consts::FRAC_PI_2 - 0.2,
        distance: 600.0,
        far: 3000.0,
        ..OrbitCamera::default()
    };
    let on = (&device, &queue);
    let wall: Stated = {
        let maps = vec![("DiffuseSampler", flat([200, 40, 40], 255))];
        ("default", Coverage::Opaque, maps, Vec::new())
    };
    let pane: Stated = {
        let maps = vec![
            ("DiffuseSampler", flat([40, 200, 40], 255)),
            ("BumpSampler", flat([128, 128, 255], 255)),
            ("SpecSampler", flat([0, 0, 0], 255)),
        ];
        ("glass_pv", Coverage::Blended, maps, Vec::new())
    };
    let (left, right) = (Vec3::new(-100.0, 0.0, 0.0), Vec3::new(100.0, 0.0, 0.0));
    let stands = |at: Vec3| Mat4::from_translation(at) * Mat4::from_scale(Vec3::splat(80.0));
    // The two side by side under a day whose fog is as thick as `density` says.
    let shown_under = |density: f32| {
        let entities = [
            (&wall, bucket::OPAQUE, stands(left)),
            (&pane, bucket::ALPHA, stands(right)),
        ];
        let mut renderer = world_of_each(on, &pack, &entities, &camera);
        renderer.set_shadows(false);
        let mut day = Day {
            hours: 12.0,
            ..Day::default()
        };
        for (name, value) in [
            ("fog_start", 0.0),
            ("fog_density", density),
            ("fog_falloff", 0.0),
            ("fog_alpha", 1.0),
            ("fog_haze_density", density),
            ("fog_haze_alpha", 1.0),
        ] {
            day.keyframe.set(name, value);
        }
        renderer.set_day(Some(day));
        // ⚠ With no sky a frame shows its background wherever nothing opaque was drawn, whatever blends there.
        renderer.set_sky_background(true);
        renderer.prepare_game_frame(&device, &queue);
        prepared(&device, &queue, &mut renderer, &camera);
        assert!(renderer.world_fog_applied());
        let pixels = shown(&device, &queue, &renderer, &camera);
        (
            pixel_at(&pixels, &camera, left),
            pixel_at(&pixels, &camera, right),
        )
    };
    let far = |a: [u8; 3], b: [u8; 3]| -> i32 {
        (0..3)
            .map(|c| (i32::from(a[c]) - i32::from(b[c])).abs())
            .sum()
    };
    let (clear_wall, clear_pane) = shown_under(0.0);
    let (fogged_wall, fogged_pane) = shown_under(60.0);
    let (lost_wall, lost_pane) = shown_under(6000.0);
    // In clear air the two are two colours, and lost in the fog they are one: the fog's.
    assert!(
        far(clear_wall, clear_pane) > 90,
        "{clear_wall:?} {clear_pane:?}"
    );
    assert!(
        far(lost_wall, lost_pane) <= 6,
        "lost in the fog both are its colour: {lost_wall:?} {lost_pane:?}"
    );
    // Between the two, the fog takes the same share of each: of the wall by its red, of the pane by its green.
    let share = |clear: [u8; 3], fogged: [u8; 3], lost: [u8; 3], channel: usize| {
        let of = |pixel: [u8; 3]| f32::from(pixel[channel]);
        (of(clear) - of(fogged)) / (of(clear) - of(lost))
    };
    let of_the_wall = share(clear_wall, fogged_wall, lost_wall, 0);
    let of_the_pane = share(clear_pane, fogged_pane, lost_pane, 1);
    assert!(
        of_the_wall > 0.5 && of_the_wall < 0.98,
        "the wall stands in the fog, not lost in it: {of_the_wall}"
    );
    assert!(
        (of_the_wall - of_the_pane).abs() < 0.03,
        "the fog takes {of_the_wall} of the wall and {of_the_pane} of the pane"
    );
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_far_tree_card_that_states_no_alpha_to_cut_under_is_left_out_of_the_frame_and_listed() {
    use or_world_gta5::profile::{bucket, left_out, ALPHA_TEST};
    const WHAT: &str = "a_far_tree_card_that_states_no_alpha_to_cut_under_is_left_out";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    let camera = OrbitCamera {
        pitch: std::f32::consts::FRAC_PI_2 - 0.2,
        distance: 6.0,
        ..OrbitCamera::default()
    };
    let on = (&device, &queue);
    let card = |effect: &'static str, cut_under: Option<f32>| -> Stated {
        let maps = vec![("DiffuseSampler", flat([40, 160, 40], 255))];
        let stated = cut_under.map(|alpha| (ALPHA_TEST, vec![alpha]));
        (effect, Coverage::Cutout, maps, stated.into_iter().collect())
    };
    let frame = |stated: &Stated| {
        let entities = [(stated, bucket::CUTOUT, Mat4::IDENTITY)];
        let renderer = world_of_each(on, &pack, &entities, &camera);
        let report = renderer.world_fed_report().expect("a pack").clone();
        let record = crate::recorder::recording(|| shown(&device, &queue, &renderer, &camera)).1;
        let by_a_tree =
            |(_, draw): &(&str, &crate::recorder::DrawRecord)| draw.effect.starts_with("trees");
        (report, record.draws().filter(by_a_tree).count())
    };
    for effect in ["trees_lod", "trees_lod2"] {
        let why = left_out(effect, 0.0).expect("a reason");
        // One that states nought, and one that states nothing and takes its effect's nought: in no view, and listed.
        for stated in [card(effect, Some(0.0)), card(effect, None)] {
            let (report, issued) = frame(&stated);
            let listed: Vec<(&str, &str, usize)> = (report.left_out.iter())
                .map(|((effect, why), meshes)| (effect.as_str(), why.as_str(), *meshes))
                .collect();
            assert_eq!(listed, [(effect, why, 1)]);
            assert_eq!(report.draws.iter().sum::<usize>(), 0, "{report:?}");
            assert_eq!((report.own, issued), (0, 0), "{report:?}");
        }
        // One that states an alpha to cut under is drawn by its own program, and casts.
        let (report, _) = frame(&card(effect, Some(0.3)));
        assert!(report.left_out.is_empty(), "{report:?}");
        assert_eq!((report.own, report.draws[0]), (1, 1), "{report:?}");
    }
    // A tree that is no far card is drawn whatever it states.
    let (report, _) = frame(&card("trees", Some(0.0)));
    assert!(report.left_out.is_empty(), "{report:?}");
    assert_eq!(report.own, 1, "{report:?}");
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_lamp_of_a_world_lights_a_wall_within_its_reach_by_the_games_own_pass_and_nothing_past_it() {
    use crate::world::WorldLights;
    use crate::{CapsuleLight, PointLight, SpotLight};
    use or_world_gta5::profile::bucket;
    const WHAT: &str = "a_lamp_of_a_world_lights_a_wall_within_its_reach";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    let camera = OrbitCamera {
        pitch: std::f32::consts::FRAC_PI_2 - 0.2,
        distance: 14.0,
        ..OrbitCamera::default()
    };
    let on = (&device, &queue);
    let wall: Stated = {
        let maps = vec![("DiffuseSampler", flat([120, 120, 120], 255))];
        ("default", Coverage::Opaque, maps, Vec::new())
    };
    let entities = [(&wall, bucket::OPAQUE, Mat4::from_scale(Vec3::splat(5.0)))];
    // Under the lamp, and well past what it reaches.
    let (under, past) = (Vec3::new(0.4, 0.0, 0.0), Vec3::new(3.5, 0.0, 0.0));
    let (colour, intensity, radius, falloff) = (Vec3::new(1.0, 0.6, 0.2), 20.0, 2.0, 1.0);
    let above = Vec3::new(0.0, 0.0, 1.0);
    let point = PointLight {
        position: above,
        colour,
        intensity,
        radius,
        falloff,
    };
    let spot = SpotLight {
        position: above,
        direction: Vec3::NEG_Z,
        colour,
        intensity,
        radius,
        falloff,
        outer_degrees: 60.0,
        inner_degrees: 30.0,
    };
    let capsule = CapsuleLight {
        position: above,
        direction: Vec3::Y,
        length: 1.0,
        colour,
        intensity,
        radius,
        falloff,
    };
    let lamps = [
        (
            "point",
            WorldLights {
                points: vec![point],
                ..WorldLights::default()
            },
        ),
        (
            "spot",
            WorldLights {
                spots: vec![spot],
                ..WorldLights::default()
            },
        ),
        (
            "capsule",
            WorldLights {
                capsules: vec![capsule],
                ..WorldLights::default()
            },
        ),
    ];
    let mut renderer = world_of_each(on, &pack, &entities, &camera);
    renderer.set_shadows(false);
    prepared(&device, &queue, &mut renderer, &camera);
    let frame = |renderer: &ViewportRenderer| {
        crate::recorder::recording(|| shown(&device, &queue, renderer, &camera))
    };
    let (dark, _) = frame(&renderer);
    let brightness = |pixel: [u8; 3]| pixel.iter().map(|c| i32::from(*c)).sum::<i32>();
    for (kind, lamp) in lamps {
        renderer.set_world_lights(lamp);
        let counted = renderer.world_lights();
        assert_eq!(counted.iter().sum::<usize>(), 1, "{kind}");
        let (lit, record) = frame(&renderer);
        // Under it the wall is brighter, and warmer as the lamp is; past its reach not a pixel changes.
        let (was, now) = (
            pixel_at(&dark, &camera, under),
            pixel_at(&lit, &camera, under),
        );
        assert!(
            brightness(now) > brightness(was) + 30,
            "{kind}: {was:?} {now:?}"
        );
        assert!(
            i32::from(now[0]) - i32::from(was[0]) > i32::from(now[2]) - i32::from(was[2]),
            "{kind}: the lamp's own colour, {was:?} {now:?}"
        );
        assert_eq!(
            pixel_at(&dark, &camera, past),
            pixel_at(&lit, &camera, past),
            "{kind}"
        );
        // By the game's own pass for a light of its kind, in the pass that lights the frame, after the sun.
        let lighting = record.pass("viewport-lighting-pass").expect("the pass");
        let drew: Vec<&str> = (lighting.draws.iter())
            .map(|draw| draw.effect.as_str())
            .collect();
        let (last, before) = drew.split_last().expect("the light's draw");
        assert_eq!(*last, kind, "{drew:?}");
        assert!(
            !before.is_empty() && before.iter().all(|effect| *effect == "directional"),
            "{drew:?}"
        );
    }
    // With no light of the world the frame is as it was.
    renderer.set_world_lights(WorldLights::default());
    assert!(frame(&renderer).0 == dark);
}
