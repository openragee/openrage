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

const SIDE: u32 = 64;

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
fn file_bytes() -> (VertexLayout, Vec<u8>, Vec<u32>) {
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
type Stated = (
    &'static str,
    Coverage,
    Vec<(&'static str, Image)>,
    Vec<(&'static str, Vec<f32>)>,
);

/// The four targets of the G-buffer after `renderer` draws a Shaded frame with no sun's shadow.
fn targets(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &ViewportRenderer,
    camera: &OrbitCamera,
) -> Vec<Vec<u8>> {
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(&mut encoder, queue, camera, ShadingMode::Shaded);
    queue.submit([encoder.finish()]);
    let frame = renderer.deferred.as_ref().expect("the frame's passes");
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

/// The G-buffer the same frame fills with the square placed alone in a world by `placed`, as the game's programs draw a world; and what the frame says it drew.
fn of_a_world(
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    pack: &Arc<GamePack>,
    stated: &Stated,
    (camera, placed): (&OrbitCamera, Mat4),
) -> (Vec<Vec<u8>>, crate::world::FedReport) {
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
    renderer.set_shadows(false);
    renderer.set_world_pack(device, Some(Arc::clone(pack)));
    let (layout, vertices, indices) = file_bytes();
    let sizes = Sizes {
        page: (1 << 16, 1 << 16),
        most_buffer: 1 << 28,
    };
    let mut store = Store::default();
    let stored = store
        .put_bytes(device, queue, &sizes, &layout, &vertices, &indices)
        .expect("the square is stored");
    let named = |name: &str| or_io::hash::string_hash_str(name);
    let bucket = match stated.1 {
        Coverage::Cutout => or_world_gta5::profile::bucket::CUTOUT,
        _ => or_world_gta5::profile::bucket::OPAQUE,
    };
    let fed = FedMaterial {
        effect: named(stated.0),
        bucket,
        skinned: false,
        parameters: (stated.3.iter())
            .map(|(name, numbers)| (named(name), numbers.clone()))
            .collect(),
        textures: (stated.2.iter())
            .map(|(name, image)| {
                let view =
                    uploaded_view(device, queue, image.width, image.height, &image.rgba, false);
                (named(name), view)
            })
            .collect(),
    };
    let (vertex_buffer, index_buffer) = store.buffers(&stored).expect("its page");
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
    let instance = WorldInstance::of(placed, [1.0; 4]);
    let draw = WorldDraw {
        mesh: Arc::new(mesh),
        instances: 0..1,
    };
    renderer.set_world(device, queue, &[instance], vec![draw]);
    renderer.prepare_world_fed(device, queue, camera, ShadingMode::Shaded);
    let report = renderer
        .world_fed_report()
        .expect("a pack was given")
        .clone();
    (targets(device, queue, &renderer, camera), report)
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
