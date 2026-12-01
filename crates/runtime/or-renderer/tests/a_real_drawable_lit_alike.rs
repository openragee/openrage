//! Real meshes of an install with their real maps, lit by the game's own programs twice: as one drawable in the viewport, its vertices decoded to floats, and placed alone in a world, its vertices read from the file's bytes as the store holds them. The two frames are held to each other.
//!
//! ⚠ Needs an install, a baked pack and a device: without any of them the test records a skip and has checked nothing.

// wgpu's auto-trait chain (`TextureView: Send`) is deeper than the default 128 on this nightly.
#![recursion_limit = "256"]

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::{Mat4, Vec3};
use or_io::codec::texture::{decode_texture_data, GrcTextureFormat};
use or_io::container::rpf::crypto::{extract_keys, Gta5RetailCryptoProvider, RpfCryptoProvider};
use or_renderer::game_shaders::frame::read_back;
use or_renderer::game_shaders::gta5::materials;
use or_renderer::game_shaders::mesh::{Coverage, Image, Material as Drawn, Surface};
use or_renderer::game_shaders::pack::GamePack;
use or_renderer::game_shaders::stand_in::uploaded_view;
use or_renderer::game_shaders::store::{Sizes, Store};
use or_renderer::world::{FedMaterial, WorldBucket, WorldDraw, WorldInstance, WorldMesh};
use or_renderer::{OrbitCamera, ShadingMode, ViewportRenderer};
use or_title::vfs::{build_mounted_game_with, DlcCutoff, MountOptions};
use or_title::GtaInstall;
use or_world::contract::{WorldInstall, WorldSpec};
use or_world::driver::Driver;
use or_world::kept;
use or_world::model::{
    AssetKey, Element, ElementFormat, Mesh, Moment, Semantic, Switched, Texture, TextureFormat,
};
use or_world::streaming::NodeState;
use or_world_gta5::profile::bucket;
use or_world_gta5::{Gta5World, BOX, LEGACY, TITLE};

const WHAT: &str = "a_real_mesh_is_lit_alike_as_one_drawable_and_alone_in_a_world";
const PACK: &str = "OPENRAGE_GAME_PACK";
const SIDE: u32 = 128;
/// The longest side a map is decoded at: both paths are given the same level.
const MAP_SIDE: u32 = 256;
/// Where the models are taken from: a shore with terrain, trees and buildings, and a street.
const CAMERAS: [Vec3; 2] = [
    Vec3::new(1300.0, 4000.0, 80.0),
    Vec3::new(215.0, -900.0, 34.0),
];
/// The kinds of effect a mesh of each is compared for, by how their names begin.
const KINDS: [Kind; 3] = [
    Kind::Begins("terrain_cb"),
    Kind::Begins("trees"),
    Kind::Named(&["normal_spec", "spec", "default"]),
];

enum Kind {
    Begins(&'static str),
    Named(&'static [&'static str]),
}

impl Kind {
    fn holds(&self, effect: &str) -> bool {
        match self {
            Self::Begins(with) => effect.starts_with(with),
            Self::Named(names) => names.contains(&effect),
        }
    }
}

/// The numbers an element of a vertex holds, as a program that declares floats reads them.
fn numbers(element: &Element, vertex: &[u8]) -> Option<[f32; 4]> {
    use ElementFormat as F;
    let at = element.offset as usize;
    let bytes = vertex.get(at..at + element.format.size() as usize)?;
    let float = |i: usize| f32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap());
    let half = |i: usize| {
        or_io::half_to_f32(u16::from_le_bytes(
            bytes[2 * i..2 * i + 2].try_into().unwrap(),
        ))
    };
    let mut out = [0.0, 0.0, 0.0, 1.0];
    match element.format {
        F::F32x2 => (0..2).for_each(|i| out[i] = float(i)),
        F::F32x3 => (0..3).for_each(|i| out[i] = float(i)),
        F::F32x4 => (0..4).for_each(|i| out[i] = float(i)),
        F::F16x2 => (0..2).for_each(|i| out[i] = half(i)),
        F::F16x4 => (0..4).for_each(|i| out[i] = half(i)),
        F::U8x4Norm => (0..4).for_each(|i| out[i] = f32::from(bytes[i]) / 255.0),
        F::S10x3Norm => {
            let packed = u32::from_le_bytes(bytes.try_into().unwrap());
            // Ten bits a number, two's complement, over the 511 the largest holds.
            let signed = |shift: u32| (((packed >> shift) << 22) as i32 >> 22) as f32 / 511.0;
            (0..3).for_each(|i| out[i] = signed(10 * i as u32));
        }
        _ => return None,
    }
    Some(out)
}

/// `mesh` as the frame of one drawable takes a surface: each element decoded to floats; `None` where it holds an element this does not decode.
fn surface_of(mesh: &Mesh) -> Option<Surface> {
    let stride = mesh.layout.stride as usize;
    let mut surface = Surface {
        indices: mesh.indices.clone(),
        ..Surface::default()
    };
    for vertex in mesh.vertices.chunks_exact(stride) {
        for element in &mesh.layout.elements {
            let read = numbers(element, vertex)?;
            match element.semantic {
                Semantic::Position => surface.positions.push([read[0], read[1], read[2]]),
                Semantic::Normal => surface.normals.push([read[0], read[1], read[2]]),
                Semantic::Tangent => surface.tangents.push(read),
                Semantic::Colour(n) => surface.colours.entry(u32::from(n)).or_default().push(read),
                Semantic::TexCoord(n) => {
                    let uvs = surface.uvs.entry(u32::from(n)).or_default();
                    uvs.push([read[0], read[1]]);
                }
                Semantic::BlendWeights | Semantic::BlendIndices => return None,
            }
        }
    }
    Some(surface)
}

/// The first level of `texture` no longer than [`MAP_SIDE`] a side, decoded.
fn image_of(texture: &Texture) -> Option<Image> {
    let format = match texture.format {
        TextureFormat::Rgba8 => None,
        TextureFormat::Bc1 => Some(GrcTextureFormat::DXT1),
        TextureFormat::Bc2 => Some(GrcTextureFormat::DXT3),
        TextureFormat::Bc3 => Some(GrcTextureFormat::DXT5),
        TextureFormat::Bc4 => Some(GrcTextureFormat::DXT5A),
        TextureFormat::Bc5 => Some(GrcTextureFormat::DXN),
        TextureFormat::Bc7 => Some(GrcTextureFormat::BC7),
        TextureFormat::A8 => return None,
    };
    let side = |level: usize| {
        (
            (texture.width >> level).max(1),
            (texture.height >> level).max(1),
        )
    };
    let level = (0..texture.levels.len()).find(|level| {
        let (width, height) = side(*level);
        width.max(height) <= MAP_SIDE
    })?;
    let (width, height) = side(level);
    let rgba = match format {
        None => texture.levels[level].clone(),
        Some(format) => {
            decode_texture_data(format, width, height, &texture.levels[level])
                .ok()?
                .data
        }
    };
    (rgba.len() as u32 == width * height * 4).then_some(Image {
        width,
        height,
        rgba,
        srgb: false,
    })
}

/// One mesh of the install as both paths are given it.
struct Case {
    effect: String,
    mesh: Mesh,
    surface: Surface,
    bucket: u8,
    /// Each parameter by the hash of its name, and by its name where the pack's effect has a variable of that hash.
    parameters: Vec<(u32, Vec<f32>)>,
    named: Vec<(String, Vec<[f32; 4]>)>,
    /// Each map by the hash of its sampler's name and by that name.
    maps: Vec<(u32, String, Image)>,
}

/// A camera that sees the whole of `surface` from above and to one side.
fn camera_on(surface: &Surface) -> OrbitCamera {
    let places = surface.positions.iter().map(|p| Vec3::from(*p));
    let (min, max) = places.fold((Vec3::MAX, Vec3::MIN), |(min, max), p| {
        (min.min(p), max.max(p))
    });
    let radius = ((max - min).length() * 0.5).max(0.5);
    OrbitCamera {
        target: (min + max) * 0.5,
        distance: radius * 2.2,
        yaw: 0.6,
        pitch: 0.7,
        near: (radius * 0.05).max(0.05),
        far: radius * 20.0,
        ..OrbitCamera::default()
    }
}

/// The lit frame `renderer` draws from `camera`, with no sun's shadow: the one tile of a drawable and the cascades of a world are fitted otherwise.
fn lit(
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    renderer: &ViewportRenderer,
    camera: &OrbitCamera,
) -> Vec<u8> {
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(&mut encoder, queue, camera, ShadingMode::Shaded);
    queue.submit([encoder.finish()]);
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    read_back(device, queue, renderer.colour_texture(), format, SIDE).bytes
}

fn of_a_drawable(
    on: (&wgpu::Device, &wgpu::Queue),
    pack: &Arc<GamePack>,
    case: &Case,
    camera: &OrbitCamera,
) -> Result<Vec<u8>, String> {
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut renderer = ViewportRenderer::new(on.0, on.1, format, SIDE, SIDE);
    let material = Drawn {
        effect: case.effect.clone(),
        coverage: match case.bucket {
            bucket::CUTOUT => Coverage::Cutout,
            _ => Coverage::Opaque,
        },
        textures: (case.maps.iter())
            .map(|(_, name, image)| (name.clone(), image.clone()))
            .collect(),
        vectors: case.named.clone(),
        ..Drawn::default()
    };
    renderer.prepare_deferred(on.0, on.1, pack, &[(case.surface.clone(), material)])?;
    renderer.set_shadows(false);
    Ok(lit(on, &renderer, camera))
}

fn of_a_world(
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    pack: &Arc<GamePack>,
    case: &Case,
    camera: &OrbitCamera,
) -> Result<Vec<u8>, String> {
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut renderer = ViewportRenderer::new(device, queue, format, SIDE, SIDE);
    renderer.prepare_deferred(device, queue, pack, &[])?;
    renderer.set_world_pack(device, Some(Arc::clone(pack)));
    renderer.set_shadows(false);
    let sizes = Sizes {
        page: (1 << 20, 1 << 20),
        most_buffer: 1 << 28,
    };
    let mut store = Store::default();
    let (layout, mesh) = (&case.mesh.layout, &case.mesh);
    let stored = (store.put_bytes(device, queue, &sizes, layout, &mesh.vertices, &mesh.indices))
        .map_err(|_| "the store refuses the mesh".to_string())?;
    let fed = FedMaterial {
        effect: or_io::string_hash(case.effect.as_bytes()),
        bucket: case.bucket,
        skinned: false,
        parameters: case.parameters.clone(),
        textures: (case.maps.iter())
            .map(|(sampler, _, image)| {
                let (width, height) = (image.width, image.height);
                let view = uploaded_view(device, queue, width, height, &image.rgba, false);
                (*sampler, view)
            })
            .collect(),
    };
    let (vertices, indices) = store.buffers(&stored).ok_or("no page")?;
    let plain = renderer.world_material(device, None, WorldBucket::Opaque);
    let mesh = WorldMesh::shared(
        vertices.clone(),
        indices.clone(),
        Arc::clone(store.layout(&stored).ok_or("no layout")?),
        stored.place.base_vertex as i32,
        stored.place.first_index,
        stored.place.indices,
        plain,
    )
    .fed_by(Some(Arc::new(fed)), 0);
    let draw = WorldDraw {
        mesh: Arc::new(mesh),
        instances: 0..1,
    };
    let placed = [WorldInstance::of(Mat4::IDENTITY, [1.0; 4])];
    renderer.set_world(device, queue, &placed, vec![draw]);
    renderer.set_world_spheres(&[[camera.target.x, camera.target.y, camera.target.z, 1e4]]);
    let started = std::time::Instant::now();
    loop {
        renderer.prepare_world_fed(device, queue, camera, ShadingMode::Shaded);
        let report = renderer.world_fed_report().ok_or("no pack")?;
        if report.pipelines.building() == 0 && report.waiting == 0 {
            if report.own != 1 {
                return Err(format!("its own effect does not draw it: {report:?}"));
            }
            break;
        }
        assert!(
            started.elapsed().as_secs() < 120,
            "the pipelines never came"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    Ok(lit((device, queue), &renderer, camera))
}

/// The meshes compared: for each of [`KINDS`], the first mesh met at the cameras that an effect of that kind draws whole, with every map it binds read.
fn cases(
    world: &Arc<Gta5World>,
    index: &Arc<or_world::model::Index>,
    pack: &GamePack,
) -> Vec<Case> {
    let hashed = |name: &str| or_io::string_hash(name.to_ascii_lowercase().as_bytes());
    let mut found: Vec<Option<Case>> = KINDS.iter().map(|_| None).collect();
    let at = Moment::noon(u64::from(or_io::string_hash(b"CLEAR")));
    for eye in CAMERAS {
        let as_install: Arc<dyn WorldInstall> = world.clone();
        let mut driver = Driver::new(as_install, Arc::clone(index));
        let view = (driver.policy()).view(eye, Vec3::ZERO, std::f32::consts::FRAC_PI_4);
        driver.stream(&view, &at, &Switched::default(), None, usize::MAX);
        let selected = driver.select(&view, &at, &|_: AssetKey| NodeState::Ready);
        let asks: Vec<AssetKey> = (selected.instances.models.iter().copied())
            .filter(|ask| *ask != BOX)
            .collect();
        let mut outcomes = Vec::new();
        world.read_models(index, &asks, &mut outcomes);
        for model in outcomes.iter().filter_map(|o| o.model.as_ref().ok()) {
            let Some(record) = materials(model) else {
                continue;
            };
            let Some(level) = model.lods.first() else {
                continue;
            };
            for (at, mesh) in level.meshes.iter().enumerate() {
                let Some((material, drawn_by)) = record.of_mesh(0, at) else {
                    continue;
                };
                let effects = pack.manifest().effects.iter();
                let Some(effect) = effects.clone().find(|e| hashed(&e.name) == material.shader)
                else {
                    continue;
                };
                let kind = KINDS.iter().position(|kind| kind.holds(&effect.name));
                let whole = [bucket::OPAQUE, bucket::CUTOUT].contains(&material.draw_bucket);
                let (Some(kind), true, false) = (kind, whole, drawn_by.skinned) else {
                    continue;
                };
                if found[kind].is_some() || mesh.vertex_count() > 60_000 {
                    continue;
                }
                let Some(surface) = surface_of(mesh) else {
                    continue;
                };
                // Every map it binds, read; a mesh one of whose maps does not read is passed over.
                let asked: Vec<_> = material.textures.iter().map(|bound| bound.ask).collect();
                let mut read = Vec::new();
                world.read_textures(index, &asked, &mut read);
                let programs = (effect.techniques.iter())
                    .flat_map(|technique| &technique.passes)
                    .flat_map(|pass| pass.stages.values())
                    .filter_map(|key| pack.manifest().programs.get(key));
                let mut names: HashMap<u32, String> = HashMap::new();
                for program in programs {
                    for binding in &program.reflection.bindings {
                        names.insert(hashed(&binding.name), binding.name.clone());
                    }
                    for buffer in pack.manifest().constant_buffers_of(program) {
                        for variable in &buffer.variables {
                            names.insert(hashed(&variable.name), variable.name.clone());
                        }
                    }
                }
                let maps: Option<Vec<(u32, String, Image)>> = (material.textures.iter())
                    .map(|bound| {
                        let texture = read.iter().find(|(ask, _)| *ask == bound.ask)?;
                        let image = image_of(texture.1.as_ref().ok()?)?;
                        Some((bound.parameter, names.get(&bound.parameter)?.clone(), image))
                    })
                    .collect();
                let Some(maps) = maps.filter(|maps| !maps.is_empty()) else {
                    continue;
                };
                let named = (material.parameters.iter())
                    .filter_map(|(hash, numbers)| {
                        let rows = numbers.chunks(4).map(|row| {
                            let mut whole = [0.0; 4];
                            whole[..row.len()].copy_from_slice(row);
                            whole
                        });
                        Some((names.get(hash)?.clone(), rows.collect()))
                    })
                    .collect();
                found[kind] = Some(Case {
                    effect: effect.name.clone(),
                    mesh: mesh.clone(),
                    surface,
                    bucket: material.draw_bucket,
                    parameters: material.parameters.clone(),
                    named,
                    maps,
                });
            }
        }
    }
    found.into_iter().flatten().collect()
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_real_mesh_is_lit_alike_as_one_drawable_and_alone_in_a_world() {
    let roots = or_test_support::game_roots();
    let Some(root) = roots.first() else {
        let variable = or_test_support::GAME_ROOT_ENV;
        or_test_support::skip_install(WHAT, format_args!("set {variable} to an install root"));
        return;
    };
    let Some(pack) = std::env::var_os(PACK).map(PathBuf::from) else {
        or_test_support::skip_install(WHAT, format_args!("{PACK} names no pack"));
        return;
    };
    let game = or_title::Game::detect_from_root(root).expect("a game in the folder");
    if game.profile().id() != LEGACY.0 {
        or_test_support::skip_install(WHAT, format_args!("the pack is the Legacy install's"));
        return;
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) = or_renderer::instance::headless_adapter(&instance) else {
        or_test_support::skip_device(WHAT, format_args!("no wgpu adapter"));
        return;
    };
    let asked = wgpu::DeviceDescriptor {
        required_features: adapter.features() & wgpu::Features::TEXTURE_COMPRESSION_BC,
        ..Default::default()
    };
    let (device, queue) = pollster::block_on(adapter.request_device(&asked)).expect("a device");
    let pack = Arc::new(GamePack::open(pack).expect("the pack opens"));
    let exe = game.find_executable(root).expect("its executable");
    let root = std::fs::canonicalize(root).expect("the install's folder");
    let keys = extract_keys(&exe, &|_| {}).expect("the keys of the executable");
    let crypto: Arc<dyn RpfCryptoProvider> =
        Arc::new(Gta5RetailCryptoProvider::new(Arc::new(keys)));
    let install = GtaInstall { root: root.clone() };
    let options = MountOptions::install_only();
    let mounted = build_mounted_game_with(&install, crypto, DlcCutoff::All, options)
        .expect("the install mounts");
    let world = Arc::new(Gta5World::over(mounted, root.clone()));
    let spec = WorldSpec::of(LEGACY, &root);
    // The index the suite of the streams keeps, so that the install's maps are read once for both.
    let config = Path::new(env!("CARGO_TARGET_TMPDIR")).join("the-streams-a-real-install-feeds");
    let file = kept::file_for(&config, TITLE, &spec);
    let as_install: &dyn WorldInstall = &*world;
    let (index, _) = kept::refresh(TITLE, &spec, as_install, &file).expect("the index builds");
    let index = Arc::new(index);
    let cases = cases(&world, &index, &pack);
    assert_eq!(cases.len(), KINDS.len(), "a mesh of each kind is found");
    let on = (&device, &queue);
    let mut compared: BTreeMap<String, (usize, u8)> = BTreeMap::new();
    for case in &cases {
        let camera = camera_on(&case.surface);
        let drawable = of_a_drawable(on, &pack, case, &camera).expect("one drawable draws");
        let placed = of_a_world(on, &pack, case, &camera).expect("a world draws");
        // Something of the mesh is seen, so that two frames of the background are not what agrees.
        let background = &drawable[..4];
        let seen = drawable.chunks(4).filter(|p| *p != background).count();
        assert!(seen > 200, "{}: {seen} pixels of it are seen", case.effect);
        // ⚠ A normal the file packs in ten bits is read by the store in eight, where one drawable's is decoded whole: a step or two of a lit pixel either way is that, and no more is let by.
        let apart = |a: &[u8], b: &[u8]| (0..3).map(|at| a[at].abs_diff(b[at])).max().unwrap_or(0);
        let pairs = drawable.chunks(4).zip(placed.chunks(4));
        let differing = pairs.clone().filter(|(a, b)| apart(a, b) > 6).count();
        let most = pairs.map(|(a, b)| apart(a, b)).max().unwrap_or(0);
        compared.insert(case.effect.clone(), (differing, most));
        if let Some(folder) = std::env::var_os("OPENRAGE_LIT_ALIKE_OUT") {
            for (name, frame) in [("drawable", &drawable), ("world", &placed)] {
                let file = Path::new(&folder).join(format!("{}_{name}.png", case.effect));
                let _ = image::save_buffer(file, frame, SIDE, SIDE, image::ColorType::Rgba8);
            }
        }
        // A few pixels on an edge may fall either side of it.
        // A few pixels on an edge fall either side of it, and a highlight moves by the step of a normal: no more than one pixel in fifty is let be apart, and none far apart.
        assert!(
            differing * 50 <= seen && most <= 32,
            "{}: {differing} of {seen} pixels are lit otherwise, by {most} at most",
            case.effect
        );
    }
    println!("lit alike as one drawable and alone in a world, by effect (pixels apart by more than 6 of 255, and the most): {compared:?}");
}
