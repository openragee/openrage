//! The wind and the grass of a world in the frame of the game's programs: a tree's own vertex program bends its weighted vertices by the wind the frame states, and a batch of grass is drawn by the game's instanced program from the batch's own records.

use std::sync::Arc;

use or_io::gta5::data::branch_bend::BranchBendAndTriWaveMicroMovementsGlobals;
use or_io::gta5::data::weather::CWeatherTypeFromXmlFile;
use or_world::model::{Element, ElementFormat, Semantic, VertexLayout};
use or_world_gta5::wind::WorldWind;

use super::tests::bytes_test_device;
use super::world_fed_tests::{flat, prepared, targets, world_of_meshes, Stated};
use super::*;
use crate::game_shaders::mesh::Coverage;
use crate::game_shaders::pack::GamePack;
use crate::game_shaders::stand_in::uploaded_view;
use crate::game_shaders::store::{Sizes, Store};
use crate::world::{FedMaterial, WorldBatch, WorldBucket, WorldMesh};

/// A square of two triangles as a tree's file lays a vertex, each with `colour` as its first colour: red and blue weigh how far the wind moves it, green is its phase.
fn square(colour: [u8; 4]) -> (VertexLayout, Vec<u8>, Vec<u32>) {
    square_of(colour, 1.0)
}

/// [`square`] with its corners `half` from its middle.
fn square_of(colour: [u8; 4], half: f32) -> (VertexLayout, Vec<u8>, Vec<u32>) {
    let element = |semantic, format, offset| Element {
        semantic,
        format,
        offset,
    };
    let layout = VertexLayout {
        stride: 40,
        elements: vec![
            element(Semantic::Position, ElementFormat::F32x3, 0),
            element(Semantic::Normal, ElementFormat::F32x3, 12),
            element(Semantic::Colour(0), ElementFormat::U8x4Norm, 24),
            element(Semantic::Colour(1), ElementFormat::U8x4Norm, 28),
            element(Semantic::TexCoord(0), ElementFormat::F32x2, 32),
        ],
    };
    let corners = [[-1.0f32, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
    let mut bytes = Vec::new();
    for corner in corners {
        let floats =
            |numbers: &[f32]| -> Vec<u8> { numbers.iter().flat_map(|n| n.to_le_bytes()).collect() };
        bytes.extend(floats(&[corner[0] * half, corner[1] * half, 0.0]));
        bytes.extend(floats(&[0.0, 0.0, 1.0]));
        bytes.extend(colour);
        bytes.extend([255; 4]);
        bytes.extend(floats(&[corner[0] * 0.5 + 0.5, corner[1] * 0.5 + 0.5]));
    }
    (layout, bytes, vec![0, 1, 2, 0, 2, 3])
}

/// How many pixels of the first target of the G-buffer differ between two frames.
fn moved(before: &[Vec<u8>], after: &[Vec<u8>]) -> usize {
    let (before, after) = (before[0].as_chunks::<4>().0, after[0].as_chunks::<4>().0);
    let pixels = before.iter().zip(after);
    pixels.filter(|(before, after)| before != after).count()
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_weighted_vertex_of_a_tree_moves_with_the_clock_by_more_in_a_stronger_wind_and_one_of_no_weight_stays(
) {
    const WHAT: &str =
        "a_weighted_vertex_of_a_tree_moves_with_the_clock_by_more_in_a_stronger_wind";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    // Well over the water, which stands at nought where a world has no sea: under it a tree moves by another rule.
    let stands = Vec3::new(0.0, 0.0, 40.0);
    let camera = OrbitCamera {
        target: stands,
        pitch: std::f32::consts::FRAC_PI_2 - 0.05,
        distance: 6.0,
        ..OrbitCamera::default()
    };
    let on = (&device, &queue);
    let tree: Stated = (
        "trees",
        Coverage::Cutout,
        vec![("DiffuseSampler", flat([40, 160, 40], 255))],
        Vec::new(),
    );
    let wind_of = |least: f32| {
        let weather = CWeatherTypeFromXmlFile {
            wind_min: least,
            wind_max: 1.0,
            ..CWeatherTypeFromXmlFile::default()
        };
        // Stiff enough that the strongest wind here moves a corner by less than half the square's side: a bend keeps a vertex as far from the tree's foot as it was, so a wind that moved it further would fold the square onto itself.
        let globals = BranchBendAndTriWaveMicroMovementsGlobals {
            alpha_card_only_global_stiffness: 0.95,
            ..BranchBendAndTriWaveMicroMovementsGlobals::default()
        };
        WorldWind::held_under(&weather, 1.0, globals)
    };
    // The G-buffer of a frame of the square at each of two times of the clock, in a wind.
    let frames = |colour: [u8; 4], wind: Option<WorldWind>| {
        let bucket = or_world_gta5::profile::bucket::CUTOUT;
        let entities = [(&tree, bucket, Mat4::from_translation(stands))];
        let mut renderer = world_of_meshes(on, &pack, &entities, &camera, square(colour));
        renderer.set_shadows(false);
        renderer.set_world_wind(wind);
        let mut at = |seconds: f32| {
            renderer.set_game_seconds(Some(seconds));
            prepared(&device, &queue, &mut renderer, &camera);
            let report = renderer.world_fed_report().expect("a pack");
            assert_eq!(report.own, 1, "the tree's own effect draws it: {report:?}");
            targets(&device, &queue, &renderer, &camera)
        };
        [at(0.0), at(2.0)]
    };
    let weighted = [255, 64, 255, 255];
    let covered = |frame: &[Vec<u8>]| {
        frame[0]
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] != 0)
            .count()
    };
    let [light_then, light_later] = frames(weighted, Some(wind_of(0.25)));
    let [strong_then, strong_later] = frames(weighted, Some(wind_of(0.75)));
    assert!(covered(&light_then) > 500, "the square is in the picture");
    let (in_light, in_strong) = (
        moved(&light_then, &light_later),
        moved(&strong_then, &strong_later),
    );
    assert!(in_light > 0, "a weighted vertex moves with the clock");
    assert!(
        in_strong > in_light,
        "by more in a stronger wind: {in_strong} pixels against {in_light}"
    );
    // The wind itself bends it: the same clock, another wind, another picture.
    assert!(moved(&light_then, &strong_then) > 0);
    // A vertex that weighs nothing stays, whatever the clock and the wind.
    let unweighted = [0, 64, 0, 255];
    let [still_then, still_later] = frames(unweighted, Some(wind_of(0.25)));
    let [gale_then, gale_later] = frames(unweighted, Some(wind_of(0.75)));
    assert_eq!(moved(&still_then, &still_later), 0);
    assert_eq!(moved(&gale_then, &gale_later), 0);
    assert_eq!(moved(&still_then, &gale_then), 0);
}

/// A viewport whose Shaded frame of a world draws the grass list `list` as one batch of small squares that lie level.
fn batch_of(
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    pack: &Arc<GamePack>,
    list: &or_world_gta5::grass::GrassList,
    camera: &OrbitCamera,
) -> ViewportRenderer {
    let side = 128;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut renderer = ViewportRenderer::new(device, queue, format, side, side);
    renderer
        .prepare_deferred(device, queue, pack, &[])
        .expect("the deferred passes prepare");
    renderer.set_world_pack(device, Some(Arc::clone(pack)));
    renderer.set_shadows(false);
    // A blade that neither the clock nor a foot moves: no weight in its first colour's red, all of its blue.
    let (layout, vertices, indices) = square_of([0, 0, 255, 255], 0.25);
    let sizes = Sizes {
        page: (1 << 16, 1 << 16),
        most_buffer: 1 << 28,
    };
    let mut store = Store::default();
    let stored = store
        .put_bytes(device, queue, &sizes, &layout, &vertices, &indices)
        .expect("the square is stored");
    let named = |name: &str| or_io::hash::string_hash_str(name);
    let white = uploaded_view(device, queue, 1, 1, &[255; 4], false);
    let fed = FedMaterial {
        effect: named("grass_batch"),
        bucket: or_world_gta5::profile::bucket::CUTOUT,
        skinned: false,
        parameters: Vec::new(),
        textures: vec![(named("DiffuseSampler"), white)],
    };
    let (vertex_buffer, index_buffer) = store.buffers(&stored).expect("its page");
    let mesh = WorldMesh::shared(
        vertex_buffer.clone(),
        index_buffer.clone(),
        Arc::clone(store.layout(&stored).expect("its layout")),
        stored.place.base_vertex as i32,
        stored.place.first_index,
        stored.place.indices,
        renderer.world_material(device, None, WorldBucket::Opaque),
    )
    .fed_by(Some(Arc::new(fed)), 0);
    let raw = wgpu::util::DeviceExt::create_buffer_init(
        device,
        &wgpu::util::BufferInitDescriptor {
            label: Some("test-grass-batch"),
            contents: &list.raw_instances(),
            usage: wgpu::BufferUsages::STORAGE,
        },
    );
    let centre = (list.min + list.max) / 2.0;
    renderer.set_world_batches(vec![WorldBatch {
        id: 7,
        meshes: vec![Arc::new(mesh)],
        raw,
        count: list.instances.len() as u32,
        parameters: (list.draw_parameters().into_iter())
            .map(|(name, numbers)| (named(name), numbers))
            .collect(),
        sphere: [centre.x, centre.y, centre.z, (list.max - list.min).length()],
        entity: Default::default(),
    }]);
    prepared(device, queue, &mut renderer, camera);
    renderer
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_batch_of_grass_is_one_draw_of_every_instance_by_the_grass_effect_and_each_lands_where_its_record_puts_it(
) {
    use or_world_gta5::grass::{GrassList, Packed};
    const WHAT: &str = "a_batch_of_grass_is_one_draw_of_every_instance_by_the_grass_effect";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    let instance = |position: [u16; 3], colour: [u8; 3]| Packed {
        position,
        // The ground lies level under it.
        normal: [127, 127],
        colour,
        scale: 255,
        ao: 255,
    };
    let list = GrassList {
        archetype: 1,
        lod_dist: 80.0,
        min: Vec3::new(100.0, 200.0, 30.0),
        max: Vec3::new(104.0, 204.0, 30.0),
        scale_range: (1.0, 1.0),
        scale_variation: 0.0,
        orient_to_terrain: 0.0,
        instances: vec![
            instance([8192, 8192, 0], [255, 0, 0]),
            instance([57343, 8192, 0], [0, 255, 0]),
            instance([32768, 57343, 0], [0, 0, 255]),
        ],
    };
    let camera = OrbitCamera {
        target: (list.min + list.max) / 2.0,
        pitch: std::f32::consts::FRAC_PI_2 - 0.05,
        distance: 8.0,
        ..OrbitCamera::default()
    };
    let renderer = batch_of((&device, &queue), &pack, &list, &camera);
    let report = renderer.world_fed_report().expect("a pack").clone();
    assert!(report.batches_not_drawn.is_empty(), "{report:?}");
    assert_eq!((report.batch_draws, report.batch_instances), (1, 3));
    let (frame, record) =
        crate::recorder::recording(|| targets(&device, &queue, &renderer, &camera));
    let by_the_grass: Vec<u32> = (record.draws())
        .filter(|(_, draw)| draw.effect == "grass_batch")
        .map(|(_, draw)| draw.instances)
        .collect();
    assert_eq!(by_the_grass, [3], "one draw of the three instances");
    // The albedo where a place of the world falls in the picture.
    let albedo_at = |at: Vec3| {
        let clip = camera.view_proj(1.0).project_point3(at);
        let x = ((clip.x * 0.5 + 0.5) * 128.0) as usize;
        let y = ((0.5 - clip.y * 0.5) * 128.0) as usize;
        let pixel = &frame[0][4 * (y * 128 + x)..][..3];
        [pixel[0], pixel[1], pixel[2]]
    };
    // Each stands where its record puts it, as a plain mode stands it, in the colour it states.
    for (packed, strongest) in list.instances.iter().zip(0..3usize) {
        let (stands, _) = list.placed(packed);
        let albedo = albedo_at(stands);
        let others = (0..3).filter(|part| *part != strongest);
        assert!(
            others
                .into_iter()
                .all(|part| albedo[strongest] > albedo[part] + 40),
            "the instance at {stands} is drawn in its colour: {albedo:?}"
        );
    }
    // Nothing is drawn at the lowest corner of the box, where a record of noughts would stand, nor at its middle.
    assert_eq!(albedo_at(list.min), [0, 0, 0]);
    assert_eq!(albedo_at((list.min + list.max) / 2.0), [0, 0, 0]);
}
