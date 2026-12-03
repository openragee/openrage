use super::*;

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
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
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
                Ok(None) => {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "timed out waiting for MeshletScene::prepare"
                    );
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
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
    let why = refused.expect("the pass is refused").to_string();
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
