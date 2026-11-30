use super::*;
use crate::game_shaders::frame::read_back;

fn wgsl(source: &str) -> naga::Module {
    naga::front::wgsl::parse_str(source).expect("the WGSL parses")
}

pub(super) fn gpu(test: &str) -> Option<(wgpu::Device, wgpu::Queue)> {
    gpu_with(test, false)
}

/// A device of the adapter's own limits, or `plain`, one asked for nothing: the limits every
/// adapter gives.
fn gpu_with(test: &str, plain: bool) -> Option<(wgpu::Device, wgpu::Queue)> {
    // `WGPU_BACKEND` picks the backend, so the same frame is drawn through each one a machine has.
    let mut backends = wgpu::InstanceDescriptor::new_without_display_handle();
    backends.backends = wgpu::Backends::from_env().unwrap_or(backends.backends);
    let instance = wgpu::Instance::new(backends);
    let adapter = match crate::instance::headless_adapter(&instance) {
        Ok(adapter) => adapter,
        Err(e) => {
            or_test_support::skip_device(test, format_args!("no wgpu adapter: {e}"));
            return None;
        }
    };
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("meshlet-test"),
        required_limits: match plain {
            true => wgpu::Limits::default(),
            false => adapter.limits(),
        },
        ..Default::default()
    }))
    .ok()
}

/// What `body` made the device refuse, if anything.
fn refused<T>(device: &wgpu::Device, body: impl FnOnce() -> T) -> (T, Option<String>) {
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let made = body();
    (
        made,
        pollster::block_on(validation.pop()).map(|e| e.to_string()),
    )
}

/// A stage shaped as a lowered mesh program is: no vertex buffer, three corners a thread, an
/// instance a meshlet, the vertices and the meshlets read from buffers of dwords.
pub(super) const MESH: &str = "
struct Words { words: array<u32> }
@group(0) @binding(0) var<storage, read> vertices: Words;
@group(0) @binding(1) var<storage, read> meshlets: Words;
@group(0) @binding(2) var<uniform> view: array<vec4<f32>, 4>;

struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) shade: vec3<f32>,
}

@vertex fn main(@builtin(vertex_index) v: u32, @builtin(instance_index) meshlet: u32) -> Out {
    let thread = v / 3u;
    let index = meshlets.words[meshlet * 3u + v % 3u];
    let at = vec3<f32>(
        bitcast<f32>(vertices.words[index * 3u]),
        bitcast<f32>(vertices.words[index * 3u + 1u]),
        bitcast<f32>(vertices.words[index * 3u + 2u]),
    );
    var out: Out;
    out.position = mat4x4<f32>(view[0], view[1], view[2], view[3]) * vec4<f32>(at, 1.0);
    // A meshlet of one primitive: the threads past it export nothing with an area.
    if thread > 0u {
        out.position = vec4<f32>(0.0);
    }
    out.shade = vec3<f32>(1.0, 0.5, 0.25);
    return out;
}";

/// A stage that writes the five targets: the colour of its texture by its constant, a normal
/// along +Z packed as two 12-bit numbers over three bytes, and noughts.
pub(super) const PIXEL: &str = "
@group(1) @binding(0) var<uniform> tint: vec4<f32>;
@group(1) @binding(1) var diffuse: texture_2d<f32>;
@group(1) @binding(2) var diffuse_sampler: sampler;

struct Targets {
    @location(0) colour: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) specular: vec4<f32>,
    @location(3) terms: vec4<f32>,
    @location(4) motion: vec2<f32>,
}

@fragment fn main(@location(0) shade: vec3<f32>) -> Targets {
    let texel = textureSample(diffuse, diffuse_sampler, vec2<f32>(0.5));
    let packed = 2047u | (2047u << 12u);
    let bytes = vec3<f32>(f32(packed & 255u), f32((packed >> 8u) & 255u), f32(packed >> 16u));
    return Targets(
        vec4<f32>(texel.rgb * tint.rgb * shade, 1.0),
        vec4<f32>(0.5, bytes / 255.0),
        vec4<f32>(0.0),
        vec4<f32>(0.0),
        vec2<f32>(0.0),
    );
}";

pub(super) const SIZE: u32 = 16;

/// A lighting pass shaped as the game's is, for a test that has none of the game's programs:
/// a triangle over the frame at the farthest depth, and a pixel stage that lights the colour
/// target by the directional light's record through the square of the sun's mask, and by the
/// matte light from all around.
const LIGHT_VERTEX: &str = "
@vertex fn main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    return vec4<f32>(corner, 0.0, 1.0);
}";
const LIGHT_PIXEL: &str = "
@group(1) @binding(0) var colour: texture_2d<f32>;
@group(1) @binding(1) var normal: texture_2d<f32>;
@group(1) @binding(2) var mask: texture_2d<f32>;
@group(1) @binding(3) var around: texture_2d<f32>;
// The way the light travels in the words from 68, and its light in those from 75.
@group(1) @binding(4) var<uniform> sun: array<vec4<f32>, 21>;

@fragment fn main(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let texel = vec2<i32>(at.xy);
    let bytes = vec3<u32>(round(textureLoad(normal, texel, 0).yzw * 255.0));
    let packed = bytes.x | (bytes.y << 8u) | (bytes.z << 16u);
    let e = vec2<f32>(f32(packed & 0xFFFu), f32(packed >> 12u)) / 2047.5 - 1.0;
    let n = normalize(vec3<f32>(e, 1.0 - abs(e.x) - abs(e.y)));
    let from_sun = vec3<f32>(sun[18].w, sun[19].x, sun[19].y);
    let root = textureLoad(mask, texel, 0).r;
    let direct = from_sun * max(dot(n, -sun[17].xyz), 0.0) * root * root / 3.14159265;
    let lit = textureLoad(colour, texel, 0).rgb * (direct + textureLoad(around, texel, 0).rgb);
    return vec4<f32>(lit, 1.0);
}";

/// Steps shaped as the game's are that meter, expose and tone a frame, for a test that has
/// none of the game's programs: compute programs that take no range and count nothing, a pass that states
/// no stop, and a pass that shows the lit frame times the editor's exposure by a curve of the
/// tests' own, encoded for the frame.
const TONE_COUNTS: &str = "@compute @workgroup_size(1) fn main() {}";
const TONE_CORNER: &str = "
@vertex fn main(@location(0) corner: vec2<f32>) -> @builtin(position) vec4<f32> {
    return vec4<f32>(corner, 0.0, 1.0);
}";
const TONE_STOPS: &str = "
@fragment fn main() -> @location(0) vec4<f32> { return vec4<f32>(1.0, 0.0, 0.0, 0.0); }";
const TONE_PIXEL: &str = "
@group(1) @binding(0) var lit: texture_2d<f32>;
@group(1) @binding(1) var<uniform> scale: vec4<f32>;
@fragment fn main(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let x = textureLoad(lit, vec2<i32>(at.xy), 0).rgb * scale.x;
    let rolled = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
    let linear = clamp(rolled, vec3<f32>(0.0), vec3<f32>(1.0));
    let high = 1.055 * pow(linear, vec3<f32>(1.0 / 2.4)) - 0.055;
    return vec4<f32>(select(high, linear * 12.92, linear <= vec3<f32>(0.0031308)), 1.0);
}";

/// A step shaped as the game's resolve of the sun's shadow is, for a test that has none of the
/// game's programs: a group a tile, in one row, that writes every pixel's share as one.
const SUN_ROOTS: &str = "
@group(0) @binding(0) var roots: texture_storage_2d<rgba16float, write>;
@compute @workgroup_size(16, 16, 1)
fn main(@builtin(local_invocation_id) thread: vec3<u32>, @builtin(workgroup_id) group: vec3<u32>) {
    let across = (textureDimensions(roots).x + 15u) / 16u;
    let tile = vec2<u32>(group.x % across, group.x / across);
    textureStore(roots, vec2<i32>(tile * 16u + thread.xy), vec4<f32>(1.0));
}";

/// The stand-in steps built for `device`.
pub(super) fn tone(device: &wgpu::Device) -> Arc<FrameTone> {
    use super::frame_tone::{FRAME_SCALE, TONED};
    let counts = || FrameComputeStages {
        module: Arc::new(wgsl(TONE_COUNTS)),
        feeds: BTreeMap::new(),
    };
    let draws = |pixel: &str, feeds| FrameDrawStages {
        vertex: Arc::new(wgsl(TONE_CORNER)),
        fragment: Arc::new(wgsl(pixel)),
        feeds,
    };
    let kept = |hash| Feed::Frame(FrameFeed::Kept(hash));
    let stages = FrameToneStages {
        cones: counts(),
        cascades: FrameComputeStages {
            module: Arc::new(wgsl(SUN_ROOTS)),
            feeds: BTreeMap::from([((0, 0), kept(super::frame_shadow::ROOTS))]),
        },
        range: [counts(), counts(), counts()],
        bins: counts(),
        means: counts(),
        exposure: draws(TONE_STOPS, BTreeMap::new()),
        tone: draws(
            TONE_PIXEL,
            BTreeMap::from([((1, 0), kept(TONED)), ((1, 1), kept(FRAME_SCALE))]),
        ),
    };
    Arc::new(FrameTone::build(device, &stages).expect("the stand-in steps build"))
}

/// Light `scene` by the stand-in pass, as a caller hands a scene the game's.
pub(super) fn light(device: &wgpu::Device, queue: &wgpu::Queue, scene: &MeshletScene) {
    let frame = |feed: FrameFeed| Feed::Frame(feed);
    let stages = FrameLightStages {
        kind: 0,
        vertex: Arc::new(wgsl(LIGHT_VERTEX)),
        fragment: Arc::new(wgsl(LIGHT_PIXEL)),
        feeds: BTreeMap::from([
            ((1, 0), frame(FrameFeed::Target(0))),
            ((1, 1), frame(FrameFeed::Target(1))),
            ((1, 2), frame(FrameFeed::SunMask)),
            ((1, 3), frame(FrameFeed::AroundMatte)),
            ((1, 4), frame(FrameFeed::DirectionalLight)),
        ]),
    };
    let pass = FrameLightPass::build(device, &stages).expect("the stand-in pass builds");
    scene
        .light_with(
            device,
            queue,
            &[Arc::new(pass)],
            &Default::default(),
            &tone(device),
        )
        .expect("the stand-in pass binds");
}

fn dwords(values: &[u32]) -> Vec<u8> {
    bytemuck::cast_slice(values).to_vec()
}

/// A model of six vertices and two meshlets of a triangle each: one across the middle of the
/// frame, one in its upper left corner.
pub(super) fn surface() -> MeshletSurface {
    let vertices: [[f32; 3]; 6] = [
        [-0.6, -0.6, 0.5],
        [0.6, -0.6, 0.5],
        [0.0, 0.6, 0.5],
        [-1.0, 1.0, 0.5],
        [-1.0, 0.5, 0.5],
        [-0.5, 1.0, 0.5],
    ];
    let positions: Vec<u32> = vertices.iter().flatten().map(|v| v.to_bits()).collect();
    let red = Image {
        width: 1,
        height: 1,
        rgba: vec![255, 0, 0, 255],
        srgb: false,
    };
    let feeds = BTreeMap::from([
        ((0, 0), Feed::Bytes(dwords(&positions))),
        ((0, 1), Feed::Bytes(dwords(&[0, 1, 2, 3, 4, 5]))),
        (
            (0, 2),
            Feed::View {
                bytes: vec![0; 64],
                view_proj: Some(0),
            },
        ),
        (
            (1, 0),
            Feed::Bytes(bytemuck::cast_slice(&[1.0f32; 4]).to_vec()),
        ),
        ((1, 1), Feed::Textures(vec![Some(Arc::new(red))])),
    ]);
    MeshletSurface {
        vertex: Arc::new(wgsl(MESH)),
        fragment: Arc::new(wgsl(PIXEL)),
        feeds,
        meshlets: 2,
        primitives: 1,
        two_sided: false,
        forward: None,
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_model_drawn_by_a_mesh_and_a_pixel_stage_is_lit_onto_the_frame() {
    let Some((device, queue)) = gpu("a_model_drawn_by_a_mesh_and_a_pixel_stage") else {
        return;
    };
    let frame = Target {
        colour: wgpu::TextureFormat::Rgba8Unorm,
        depth: DEPTH,
        depth_compare: wgpu::CompareFunction::GreaterEqual,
        blend: None,
        colour_attachments: Some(1),
    };
    let size = (SIZE, SIZE);
    let (shown, error) = refused(&device, || {
        let mut pipelines = MeshletPipelines::default();
        let surfaces = [surface()];
        // A worker builds the pass: until it has, there is no scene, and asking again starts no other.
        let mut prepare = || loop {
            let scene =
                MeshletScene::prepare(&device, &queue, &mut pipelines, &surfaces, size, &frame)
                    .expect("the scene prepares");
            match scene {
                Some(scene) => break scene,
                None => std::thread::sleep(std::time::Duration::from_millis(5)),
            }
        };
        let scene = prepare();
        light(&device, &queue, &scene);
        // The same two stages again build nothing more.
        prepare();
        assert_eq!(pipelines.len(), 1);
        assert_eq!(scene.drawn(), 1);
        assert!(scene.refused.is_empty());
        // Beside a surface whose pixel stage is none, the first still draws, and the other is
        // named with why; alone, it is the reason there is no scene.
        let mut unbound = surface();
        unbound.fragment = Arc::clone(&unbound.vertex);
        let mixed = [surface(), unbound.clone()];
        let mut prepare = |surfaces: &[MeshletSurface]| loop {
            match MeshletScene::prepare(&device, &queue, &mut pipelines, surfaces, size, &frame) {
                // A pass is refused by the worker that builds it: until then its surface waits.
                Ok(Some(scene)) if scene.waiting.is_empty() => {
                    break Ok((scene.drawn(), scene.refused))
                }
                Ok(_) => std::thread::sleep(std::time::Duration::from_millis(5)),
                Err(why) => break Err(why),
            }
        };
        let (drawn, refused) = prepare(&mixed).expect("one surface draws");
        assert_eq!((drawn, refused.len()), (1, 1));
        assert_eq!(refused[0].0, 1);
        assert_eq!(prepare(&[unbound]).err(), Some(refused[0].1.clone()));
        let colour = render_target(
            &device,
            "frame",
            size,
            frame.colour,
            wgpu::TextureUsages::COPY_SRC,
        );
        let depth = render_target(&device, "depth", size, DEPTH, wgpu::TextureUsages::empty());
        let lighting = super::Lighting {
            view_proj: Mat4::IDENTITY,
            sky: overhead(),
            camera: Vec3::Z,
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
        let normal = scene.target(1).expect("a second target");
        (
            read_back(&device, &queue, colour.texture(), frame.colour, SIZE),
            read_back(
                &device,
                &queue,
                normal,
                wgpu::TextureFormat::Rgba8Unorm,
                SIZE,
            ),
        )
    });
    assert_eq!(error, None);
    let (lit, normal) = shown;
    // The triangle across the middle covers the centre and leaves the corners; the one in the
    // corner is the second instance.
    let pixel = |x: u32, y: u32| {
        let at = ((y * SIZE + x) * 4) as usize;
        [
            lit.bytes[at],
            lit.bytes[at + 1],
            lit.bytes[at + 2],
            lit.bytes[at + 3],
        ]
    };
    let [r, g, b, a] = pixel(SIZE / 2, SIZE / 2);
    // Red by the texture, bright since the light lies along the normal; the gloss of the
    // surface adds some of every colour.
    assert!(
        r > 200 && g < r / 2 && b < r / 2 && a == 255,
        "{:?}",
        [r, g, b, a]
    );
    assert_eq!(pixel(SIZE - 1, SIZE - 1), [0; 4]);
    assert_ne!(pixel(1, 1), [0; 4], "the second meshlet drew nothing");
    assert!(lit.touched() < (SIZE * SIZE) as usize);
    assert!(normal.touched() > 0);
}

#[test]
fn a_stage_s_bindings_are_read_with_their_group_and_a_light_of_no_length_points_up() {
    let module = wgsl(MESH);
    let required = arrayed(&module).expect("its bindings read");
    assert_eq!(required.len(), 3);
    assert!(required
        .iter()
        .all(|(r, count)| r.group == 0 && count.is_none()));
    // A way of no length is the way up.
    let lit = |towards: Vec3| {
        let lighting = super::Lighting {
            view_proj: Mat4::IDENTITY,
            sky: Sky {
                towards,
                ..overhead()
            },
            camera: Vec3::ONE,
        };
        light_bytes(&lighting, false)
    };
    assert_eq!(lit(Vec3::ZERO), lit(Vec3::Z));
}

/// A white sun straight overhead and no sky.
fn overhead() -> Sky {
    Sky {
        towards: Vec3::Z,
        sun: Vec3::splat(std::f32::consts::PI),
        sky: Vec3::ZERO,
        ground: Vec3::ZERO,
        exposure: 1.0,
        tone: None,
        scene: Scene::default(),
    }
}

#[test]
fn the_built_in_sky_has_a_sun_by_day_a_dim_moon_by_night_and_less_of_both_under_clouds() {
    let (noon, night, dusk) = (Sky::at(12.0, 0.0), Sky::at(0.0, 0.0), Sky::at(17.5, 0.0));
    assert!(
        noon.towards.z > 0.9 && night.towards.z > 0.9,
        "{noon:?} {night:?}"
    );
    assert!(noon.sun.max_element() > 5.0 * night.sun.max_element());
    assert!(noon.sky.z > 5.0 * night.sky.z);
    assert!(night.sun.min_element() > 0.1 && night.sky.min_element() > 0.03);
    // Low in the west, and warmer than at noon.
    assert!(dusk.towards.x < 0.0 && dusk.towards.z > 0.0 && dusk.towards.z < 0.3);
    assert!(dusk.sun.z / dusk.sun.x < 0.6 * noon.sun.z / noon.sun.x);
    let storm = Sky::at(12.0, 0.95);
    assert!(storm.sun.max_element() < 0.3 * noon.sun.max_element());
    assert!((storm.sky.x - storm.sky.z).abs() < 0.05, "{storm:?}");
    for hours in 0..48 {
        let sky = Sky::at(hours as f32 / 2.0, 0.3);
        assert!((sky.towards.length() - 1.0).abs() < 1e-4 && sky.towards.z > -0.06);
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn the_passes_of_a_scene_are_built_no_more_at_once_than_the_workers_and_kept_once_and_whole() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let test = "the_passes_of_a_scene_are_built_no_more_at_once_than_the_workers";
    let Some((device, queue)) = gpu(test) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("kept").join("an-adapter-and-its-driver");
    let whole: Vec<u8> = (0..1 << 20).map(|at| (at % 251) as u8).collect();
    // How often the driver's work was asked for, the builds begun and those ended.
    let counts = Arc::new([const { AtomicUsize::new(0) }; 3]);
    let (theirs, data) = (Arc::clone(&counts), whole.clone());
    let workers = pass_workers(2, Some(file.clone()), move || {
        theirs[0].fetch_add(1, SeqCst);
        Some(data.clone())
    });
    // No build goes on before every pass of the scene is asked for, then all do.
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let (wait, theirs) = (Mutex::new(wait), Arc::clone(&counts));
    let before = move || {
        theirs[1].fetch_add(1, SeqCst);
        let _ = wait.lock().map(|wait| wait.recv());
        theirs[2].fetch_add(1, SeqCst);
    };
    let mut pipelines = MeshletPipelines {
        workers: Some(workers),
        before: Some(Arc::new(before)),
        ..MeshletPipelines::default()
    };
    // Six surfaces, each of two stages of its own: six passes.
    let surfaces: Vec<MeshletSurface> = (0..6).map(|_| surface()).collect();
    let frame = Target {
        colour: wgpu::TextureFormat::Rgba8Unorm,
        depth: DEPTH,
        depth_compare: wgpu::CompareFunction::GreaterEqual,
        blend: None,
        colour_attachments: Some(1),
    };
    let mut prepare = || {
        MeshletScene::prepare(
            &device,
            &queue,
            &mut pipelines,
            &surfaces,
            (SIZE, SIZE),
            &frame,
        )
        .expect("the scene prepares")
    };
    assert!(prepare().is_none(), "a scene before any pass is built");
    let begun = || counts[1].load(SeqCst);
    let started = std::time::Instant::now();
    while begun() < 2 && started.elapsed() < std::time::Duration::from_secs(20) {
        std::thread::yield_now();
    }
    // Long enough for a third worker to begin a build, were there one.
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(begun(), 2, "builds at once on two workers");
    for _ in 0..6 {
        go.send(()).unwrap();
    }
    let scene = loop {
        match prepare() {
            Some(scene) if scene.waiting.is_empty() => break scene,
            _ => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    };
    assert_eq!((scene.drawn(), scene.refused.len()), (6, 0));
    while !file.is_file() && started.elapsed() < std::time::Duration::from_secs(60) {
        std::thread::yield_now();
    }
    // Long enough for a second write to begin, were there one.
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(std::fs::read(&file).unwrap(), whole);
    let [asked, begun, ended] = [0, 1, 2].map(|at| counts[at].load(SeqCst));
    assert_eq!((begun, ended), (6, 6));
    assert_eq!(asked, 1, "writes of the file while six passes built");
}

#[test]
fn the_passes_of_a_batch_keep_what_the_driver_compiled_once_and_whole() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("kept").join("an-adapter-and-its-driver");
    let whole: Vec<u8> = (0..1 << 20).map(|at| (at % 251) as u8).collect();
    let asked = Arc::new(AtomicUsize::new(0));
    let (theirs, data) = (Arc::clone(&asked), whole.clone());
    let workers = pass_workers(or_job::workers(), Some(file.clone()), move || {
        theirs.fetch_add(1, SeqCst);
        Some(data.clone())
    });
    // Three passes of one batch: none ends before the last is handed over, then all do.
    let (end, ends) = std::sync::mpsc::channel::<()>();
    let ends = Arc::new(Mutex::new(ends));
    for _ in 0..3 {
        let ends = Arc::clone(&ends);
        let pass = move || drop(ends.lock().map(|ends| ends.recv()));
        workers.run(pass).unwrap();
    }
    for _ in 0..3 {
        end.send(()).unwrap();
    }
    let started = std::time::Instant::now();
    while !file.is_file() && started.elapsed() < std::time::Duration::from_secs(20) {
        std::thread::yield_now();
    }
    // Long enough for a second write to begin, were there one.
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(std::fs::read(&file).unwrap(), whole);
    assert_eq!(
        asked.load(SeqCst),
        1,
        "writes of the file while three passes built"
    );
    let beside: Vec<_> = std::fs::read_dir(file.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(beside, ["an-adapter-and-its-driver"]);
    // A backend that keeps nothing writes nothing.
    keep(&dir.path().join("none"), None);
    assert!(!dir.path().join("none").exists());
}

#[test]
fn the_developer_s_aids_are_words_separated_by_commas() {
    let aids = Aids::parse(
        "target=3, pixel=C:/a b/p.wgsl,over=o.wgsl,plain-device,unknown,mesh=m.wgsl,record=r.bin,unguarded,lit=all,light=l.wgsl",
    );
    assert_eq!(
        aids,
        Aids {
            target: 3.0,
            pixel: Some("C:/a b/p.wgsl".into()),
            over: Some("o.wgsl".into()),
            mesh: Some("m.wgsl".into()),
            record: Some("r.bin".into()),
            plain_device: true,
            unguarded: true,
            every_kind: true,
            light: Some("l.wgsl".into()),
        }
    );
    assert_eq!(Aids::parse(""), Aids::default());
    assert!(!Aids::parse("lit=game").every_kind);
}

/// The pixel stage with `more` constant buffers beside its own, each read, declared as bound
/// or as the stage's own noughts.
fn pixel_with(more: u32, bound: impl Fn(u32) -> bool) -> naga::Module {
    let mut text = PIXEL.replace(
        "texel.rgb * tint.rgb * shade",
        "texel.rgb * tint.rgb * shade + others()",
    );
    let mut sum = String::from("vec3<f32>(0.0)");
    for n in 0..more {
        let declared = match bound(n) {
            true => format!("@group(1) @binding({}) var<uniform>", 3 + n),
            false => "var<private>".to_string(),
        };
        text += &format!("\n{declared} other{n}: vec4<f32>;");
        sum += &format!(" + other{n}.rgb");
    }
    text += &format!("\nfn others() -> vec3<f32> {{ return {sum}; }}");
    wgsl(&text)
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_stage_with_more_constant_buffers_than_a_default_device_gives_draws_once_the_noughts_bind_nothing(
) {
    let Some((device, queue)) = gpu_with("a_stage_with_more_constant_buffers", true) else {
        return;
    };
    let frame = Target {
        colour: wgpu::TextureFormat::Rgba8Unorm,
        depth: DEPTH,
        depth_compare: wgpu::CompareFunction::GreaterEqual,
        blend: None,
        colour_attachments: Some(1),
    };
    // With its own, the stage declares two more than the device gives.
    let more = device.limits().max_uniform_buffers_per_shader_stage + 1;
    let prepared = |bound: &dyn Fn(u32) -> bool| {
        let mut surface = surface();
        surface.fragment = Arc::new(pixel_with(more, bound));
        let mut pipelines = MeshletPipelines::default();
        loop {
            let size = (SIZE, SIZE);
            match MeshletScene::prepare(
                &device,
                &queue,
                &mut pipelines,
                &[surface.clone()],
                size,
                &frame,
            ) {
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(5)),
                Ok(Some(scene)) => break Ok(scene.drawn()),
                Err(why) => break Err(why),
            }
        }
    };
    let (all_bound, _) = refused(&device, || prepared(&|_| true));
    assert!(all_bound.is_err(), "the device took {more} more buffers");
    let (two_less, error) = refused(&device, || prepared(&|n| n >= 2));
    assert_eq!((two_less, error), (Ok(1), None));
}

#[test]
fn every_entry_of_an_array_is_bound_and_its_last_is_blank_as_an_unfilled_one_is() {
    let image = |side: u32| {
        Some(Arc::new(Image {
            width: side,
            height: side,
            rgba: vec![0; (side * side * 4) as usize],
            srgb: false,
        }))
    };
    // More images than the array has entries, and one entry among them that none fills.
    let mut images: Vec<_> = (1..=300).map(image).collect();
    images[7] = None;
    let side = |entry, entries| image_at(&images, entry, entries).map(|image| image.width);
    assert_eq!(side(0, Some(256)), Some(1));
    assert_eq!(side(7, Some(256)), None);
    assert_eq!(side(254, Some(256)), Some(255));
    assert_eq!(
        side(255, Some(256)),
        None,
        "the entry any past the array is"
    );
    // A texture bound alone is its image, and a short list leaves the rest blank.
    assert_eq!(side(0, None), Some(1));
    assert_eq!(image_at(&images[..2], 2, Some(256)).map(|i| i.width), None);
}

#[test]
fn a_pass_whose_mesh_stage_nests_loops_is_refused_at_build_on_an_amd_card_under_direct3d_12() {
    use crate::instance::{made_up, AMD};
    use wgpu::Backend::{Dx12, Vulkan};
    let mesh = |work: &str| {
        format!(
            "@vertex fn main(@builtin(vertex_index) at: u32) -> @builtin(position) vec4<f32> {{
                var sum = 0u;
                {work}
                return vec4<f32>(f32(sum));
            }}"
        )
    };
    let nested =
        mesh("for (var i = 0u; i < at; i++) { for (var j = 0u; j < i; j++) { sum += j; } }");
    let pixel = "@fragment fn main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }";
    let stages = (Arc::new(wgsl(&nested)), Arc::new(wgsl(pixel)));
    let amd = made_up(AMD, 0x1681, Dx12);
    let refused = stages_drawn(&amd, &stages, &Aids::default(), false).err();
    let why = refused.expect("the pass is refused");
    assert!(why.contains("AMD") && why.contains("Vulkan"), "{why}");
    // The same card under Vulkan builds it.
    let vulkan = made_up(AMD, 0x1681, Vulkan);
    assert!(stages_drawn(&vulkan, &stages, &Aids::default(), false).is_ok());
    // A mesh stage a developer's aid puts in its place is the one the driver is handed.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mesh.wgsl");
    std::fs::write(&file, mesh("sum = at;")).unwrap();
    let aided = Aids {
        mesh: Some(file.to_string_lossy().into_owned()),
        ..Aids::default()
    };
    assert!(stages_drawn(&amd, &stages, &aided, false).is_ok());
    let plain = (Arc::new(wgsl(&mesh("sum = at;"))), Arc::clone(&stages.1));
    std::fs::write(&file, &nested).unwrap();
    assert!(stages_drawn(&amd, &plain, &aided, false).is_err());
}

#[test]
fn the_over_aid_takes_the_place_of_a_forward_pass_s_pixel_stage_and_of_no_other() {
    use crate::instance::made_up;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("over.wgsl");
    let constant =
        "@fragment fn over() -> @location(0) vec4<f32> { return vec4<f32>(1.0, 0.0, 1.0, 1.0); }";
    std::fs::write(&file, constant).unwrap();
    let mesh = "@vertex fn main() -> @builtin(position) vec4<f32> { return vec4<f32>(0.0); }";
    let pixel = "@fragment fn main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }";
    let stages = (Arc::new(wgsl(mesh)), Arc::new(wgsl(pixel)));
    let aids = Aids {
        over: Some(file.to_string_lossy().into_owned()),
        ..Aids::default()
    };
    let vulkan = made_up(0x10DE, 0x2684, wgpu::Backend::Vulkan);
    let entry = |forward| {
        let (_, fragment) = stages_drawn(&vulkan, &stages, &aids, forward).expect("drawn");
        fragment.entry_points[0].name.clone()
    };
    assert_eq!(entry(true), "over");
    assert_eq!(entry(false), "main");
}

#[test]
fn a_pixel_stage_finds_the_clip_space_w_in_its_position_on_every_backend() {
    use crate::instance::made_up;
    use naga::{BinaryOperator, Expression, Statement};
    // As the lowering reads the position: stored whole into a private, read from there.
    let pixel = "var<private> at: vec4<f32>;
        @fragment fn main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
            at = position;
            return vec4<f32>(at.w);
        }";
    let mesh = "@vertex fn main() -> @builtin(position) vec4<f32> { return vec4<f32>(0.0); }";
    let stages = (Arc::new(wgsl(mesh)), Arc::new(wgsl(pixel)));
    let stored = |backend| {
        let (_, fragment) = stages_drawn(
            &made_up(0x10DE, 0x2684, backend),
            &stages,
            &Aids::default(),
            false,
        )
        .expect("drawn");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&fragment)
        .expect("the stage drawn is valid");
        let function = &fragment.entry_points[0].function;
        let value = function.body.iter().find_map(|s| match s {
            Statement::Store { value, .. } => Some(*value),
            _ => None,
        });
        let w = match &function.expressions[value.expect("a store")] {
            Expression::Compose { components, .. } => components[3],
            other => return format!("{other:?}"),
        };
        match &function.expressions[w] {
            Expression::Binary {
                op: BinaryOperator::Divide,
                ..
            } => "one over w".to_owned(),
            other => format!("{other:?}"),
        }
    };
    // Vulkan, Metal and GL put one over w there, which the program is handed back as w.
    assert_eq!(stored(wgpu::Backend::Vulkan), "one over w");
    assert_eq!(stored(wgpu::Backend::Metal), "one over w");
    // Direct3D 12 puts w there, as the game's own device did.
    assert_eq!(stored(wgpu::Backend::Dx12), "FunctionArgument(0)");
}

#[test]
fn an_image_of_colour_carries_the_levels_below_its_first_and_another_does_not() {
    // Four texels a side: black and white in checks, which a texture seen small shows grey.
    let rgba: Vec<u8> = (0..16u32)
        .flat_map(|i| {
            let v = if (i % 4 + i / 4) % 2 == 0 { 0 } else { 255 };
            [v, v, v, 255]
        })
        .collect();
    let (texels, levels) = with_levels(4, 4, &rgba, false, true);
    assert_eq!(levels, 3, "four, two and one texels a side");
    assert_eq!(texels.len(), 4 * (16 + 4 + 1));
    assert_eq!(&texels[..64], &rgba[..], "the first level as it was");
    assert_eq!(
        &texels[64..68],
        &[128, 128, 128, 255],
        "the average of four"
    );
    let (texels, levels) = with_levels(4, 4, &rgba, false, false);
    assert_eq!(
        (texels.len(), levels),
        (64, 1),
        "an image of numbers keeps one level"
    );
}

#[test]
fn a_pass_into_the_targets_culls_back_faces_unless_two_sided_or_its_pixel_stage_reads_the_facing() {
    let one_sided =
        wgsl("@fragment fn main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }");
    let two_sided = wgsl(
        "@fragment fn main(@builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
            return select(vec4<f32>(0.0), vec4<f32>(1.0), front);
        }",
    );
    assert_eq!(culled(&one_sided, None, false), Some(wgpu::Face::Back));
    assert_eq!(culled(&two_sided, None, false), None);
    assert_eq!(culled(&one_sided, None, true), None, "a terrain cell");
}
