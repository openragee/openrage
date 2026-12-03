//! How open each pixel of a GTA VI frame is to the light from all around, by the game's own
//! program: a compute program takes eight taps of the depth about the pixel and writes the way
//! most of the sky is seen along, its length the share seen, which the lighting programs read.
//! What is here is what it is handed: its constants, the view's axes, a table of noise, and
//! copies of the frame's normals and depth.

use std::sync::Arc;

use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use super::forward::LIT;
use super::frame_light::Axes;
use super::frame_steps::StepGroups;
use super::frame_tone::FrameTone;
use super::resolve::RESOLVE;
use super::shared::Made;
use super::{Feed, FrameFeed, Held};
use crate::game_shaders::targets::render_target;

/// What an install's tuning values and a cycle state of the occlusion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cones {
    /// The radius the depth is searched to, as a share of the frame's height.
    pub falloff: f32,
    /// What multiplies that radius on a surface, and on hair.
    pub radius: f32,
    pub radius_hair: f32,
    /// How fast a tap far in front of or behind the pixel stops counting as an occluder.
    pub thin: f32,
    /// How much of the occlusion the lighting takes, and the two ends the overlap of the open
    /// cone and a surface's own is taken between.
    pub strength: f32,
    pub low: f32,
    pub high: f32,
}

impl Cones {
    /// The game's own numbers where an install's tuning values state none.
    pub const UNSTATED: Self = Self {
        falloff: 0.625,
        radius: 1.0,
        radius_hair: 0.5,
        thin: 0.15,
        strength: 1.0,
        low: -0.5,
        high: 1.0,
    };
}

/// The names the game's programs know what the frame keeps for this step by, as hashes: its
/// constants, the noise, the copies of the normals and of the depth (the second also read under
/// the depth's own name), the target as the step writes it and as the lighting reads it, the
/// texel a tile it writes beside, the view's block and the lights'.
pub const CONSTANTS: u32 = 0x22E3_06C7;
pub const NOISE: u32 = 0x2618_E66D;
pub const NORMAL_COPY: u32 = 0xA85B_7345;
pub const DEPTH_COPY: u32 = 0xCD7F_345E;
pub const WRITTEN: u32 = 0x5AF0_39AA;
pub const CONES: u32 = 0x90E2_5369;
pub const TILES: u32 = 0x2CAA_5D1F;
pub const VIEW: u32 = 0x0748_7391;
pub const LIGHTS: u32 = 0xBC56_297B;

const CONSTANTS_BYTES: usize = 544;
const VIEW_BYTES: usize = 480;
const LIGHTS_BYTES: usize = 544;
/// The radius is held between one pixel and this many near the eye.
const NEAR_CAP: f32 = 64.0;
/// What a surface's own cone loses of the occlusion's strength for each unit of its width.
const STRENGTH_LOST: f32 = 2.0;
/// The noise: eight slices of 128 texels a side, a dword a texel.
const NOISE_WORDS: u32 = 8 * 128 * 128;
/// The words a buffer read by address states before its first element: its element size, then
/// dwords of 32 bits read as unsigned numbers.
const HEADER: [u32; 4] = [4, (4 << 8) | 32, 0, 0];
const NORMALS: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTHS: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

fn put(bytes: &mut [u8], at: usize, floats: &[f32]) {
    for (i, float) in floats.iter().enumerate() {
        bytes[at + 4 * i..at + 4 * i + 4].copy_from_slice(&float.to_le_bytes());
    }
}

/// The step's constants for a target of `size` seen through a view whose half height is
/// `half` at a distance of one.
// A viewer keeps no frame before this one: the word that says there is one (+0x20) is nought,
// with which the program reads none of it; the frame's number (+0x28), which picks the noise's
// slice, stays nought too, so a frame at rest keeps its grain.
fn constants(cones: &Cones, size: (u32, u32), half: f32) -> [u8; CONSTANTS_BYTES] {
    let mut bytes = [0; CONSTANTS_BYTES];
    let (width, height) = (size.0 as f32, size.1 as f32);
    put(
        &mut bytes,
        0x10,
        &[width, height, 1.0 / width, 1.0 / height],
    );
    let radius = [height * cones.falloff, cones.radius, cones.radius_hair];
    put(&mut bytes, 0xC4, &radius);
    put(&mut bytes, 0xD0, &[NEAR_CAP]);
    put(&mut bytes, 0xFC, &[height * 0.5 * cones.thin / half]);
    bytes
}

/// The view's block as the step reads it: the three rows that take a vector of the view (its
/// right, its up, its back) to the world, the two scales of the projection, and the three rows
/// that take the world to the view.
fn view(axes: &Axes) -> [u8; VIEW_BYTES] {
    let mut bytes = [0; VIEW_BYTES];
    let (across, up) = (axes.across.length(), axes.up.length());
    let basis = [axes.across / across, axes.up / up, -axes.axis];
    for (row, of_view) in basis.iter().enumerate() {
        put(&mut bytes, 0x80 + 16 * row, &of_view.to_array());
        let of_world = basis.map(|axis| axis[row]);
        put(&mut bytes, 16 * row, &of_world);
    }
    put(&mut bytes, 0x40, &[1.0 / across]);
    put(&mut bytes, 0x54, &[1.0 / up]);
    bytes
}

/// The lights' block for a frame whose occlusion has a target of `size`: the directional light
/// on, no other light, and how the occlusion weighs.
fn lights(cones: &Cones, size: (u32, u32)) -> [u8; LIGHTS_BYTES] {
    let mut bytes = [0; LIGHTS_BYTES];
    bytes[0x30..0x34].copy_from_slice(&1u32.to_le_bytes());
    put(&mut bytes, 0x44, &[STRENGTH_LOST, cones.low, cones.high]);
    bytes[0x210..0x214].copy_from_slice(&size.0.to_le_bytes());
    bytes[0x214..0x218].copy_from_slice(&size.1.to_le_bytes());
    bytes
}

/// The noise the step turns and spreads its taps by: a texel's first byte is the angle of its
/// two slices, its second where along them the taps lie.
// ponytail: the game's table is a blue noise, even across neighbouring pixels; this one is a
// hash, each texel on its own, so a frame's grain is coarser than the game's. Build the game's
// table where the grain shows.
fn noise() -> Vec<u32> {
    let hashed = |at: u32| {
        let mut word = at.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
        word = (word ^ (word >> 16)).wrapping_mul(0x7FEB_352D);
        word = (word ^ (word >> 15)).wrapping_mul(0x846C_A68B);
        (word ^ (word >> 16)) & 0x00FF_FFFF
    };
    HEADER
        .into_iter()
        .chain((0..NOISE_WORDS).map(hashed))
        .collect()
}

/// Copies the frame's normals and depth into the two textures the step reads them from: the
/// normal's twenty-four bits in the first three channels with no flag in the fourth, and the
/// depth as it is.
const COPIES: &str = r#"
struct Copies {
    @location(0) normal: vec4<f32>,
    @location(1) depth: vec4<f32>,
}

@fragment fn copies(corner: Corner) -> Copies {
    let texel = vec2<i32>(corner.at.xy);
    let far = textureLoad(depth, texel, 0);
    return Copies(vec4<f32>(textureLoad(normal, texel, 0).yzw, 0.0), vec4<f32>(far, 0.0, 0.0, 0.0));
}
"#;

/// The step bound to a scene's targets, with what the frame keeps for it.
pub(super) struct Open {
    steps: Arc<FrameTone>,
    groups: StepGroups,
    copies: wgpu::RenderPipeline,
    copied: [wgpu::TextureView; 2],
    /// The target the lighting reads, and the lights' block that states its size.
    pub(super) cones: wgpu::TextureView,
    pub(super) lights: wgpu::Buffer,
    constants: wgpu::Buffer,
    view: wgpu::Buffer,
    size: (u32, u32),
    _made: Made,
}

impl Open {
    /// The step of `steps` bound for a frame of `size` whose targets a group of the layout `resolve` holds,
    /// with the view's record `record`.
    pub(super) fn bind(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        steps: &Arc<FrameTone>,
        (resolve, record): (&wgpu::BindGroupLayout, &wgpu::Buffer),
        size: (u32, u32),
    ) -> Result<Self, super::MeshletError> {
        // A block a frame writes; a lighting program reads the lights' as a buffer of words.
        let block = |label, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM
                    | wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let (constants, view, lights) = (
            block("frame-cones", CONSTANTS_BYTES),
            block("frame-cones-view", VIEW_BYTES),
            block("frame-cones-lights", LIGHTS_BYTES),
        );
        let noise = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("frame-cones-noise"),
            contents: bytemuck::cast_slice(&noise()),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let none = wgpu::TextureUsages::empty();
        let stored = wgpu::TextureUsages::STORAGE_BINDING;
        let copied = [
            render_target(device, "frame-cones-normals", size, NORMALS, none),
            render_target(device, "frame-cones-depth", size, DEPTHS, none),
        ];
        let cones = render_target(device, "frame-cones-open", size, LIT, stored);
        let tiles = (size.0.div_ceil(8), size.1.div_ceil(8));
        let tiles = render_target(device, "frame-cones-tiles", tiles, LIT, stored);
        let seen = |view: &wgpu::TextureView| Some(Feed::Held(Held::View(view.clone())));
        let buffer = |buffer: &wgpu::Buffer| Some(Feed::Held(Held::Buffer(buffer.clone())));
        let kept = |frame: FrameFeed| match frame {
            FrameFeed::Kept(CONSTANTS) => buffer(&constants),
            FrameFeed::Kept(VIEW) => buffer(&view),
            FrameFeed::Kept(NOISE) => buffer(&noise),
            FrameFeed::ViewRecord => buffer(record),
            FrameFeed::Kept(NORMAL_COPY) => seen(&copied[0]),
            FrameFeed::Kept(DEPTH_COPY) | FrameFeed::Depth => seen(&copied[1]),
            FrameFeed::Kept(WRITTEN) => seen(&cones),
            FrameFeed::Kept(TILES) => seen(&tiles),
            _ => None,
        };
        let mut made = Made::clamped(device);
        let groups = steps.cones.bind(device, queue, &kept, &mut made)?;
        Ok(Self {
            steps: Arc::clone(steps),
            groups,
            copies: steps.cones_copies_pipeline(device, resolve),
            copied,
            cones,
            lights,
            constants,
            view,
            size,
            _made: made,
        })
    }

    /// The copy of the depth, as floats a sampler filters.
    pub(super) fn depth(&self) -> &wgpu::TextureView {
        &self.copied[1]
    }

    /// Write what `cones` states and the view of `view_proj` from `eye` into what the step and
    /// the lighting read.
    pub(super) fn write(&self, queue: &wgpu::Queue, cones: &Cones, view_proj: Mat4, eye: Vec3) {
        let axes = Axes::of(view_proj, eye);
        let half = axes.up.length();
        queue.write_buffer(&self.constants, 0, &constants(cones, self.size, half));
        queue.write_buffer(&self.view, 0, &view(&axes));
        queue.write_buffer(&self.lights, 0, &lights(cones, self.size));
    }

    /// Copy the normals and the depth `resolve`, the scene's group, holds, and run the step
    /// over them, a pass each: how many groups were bound.
    pub(super) fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        resolve: &wgpu::BindGroup,
    ) -> u32 {
        let attachments = self.copied.each_ref().map(|view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("frame-cones-copies"),
            color_attachments: &attachments,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.copies);
        pass.set_bind_group(0, resolve, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        // A group takes eight by eight threads, each a pair of pixels side by side.
        let count = [(self.size.0 + 7) >> 4, (self.size.1 + 7) >> 3, 1];
        self.steps.cones.dispatch(encoder, &self.groups, count);
        1 + self.groups.len() as u32
    }
}

/// The pass that writes the two copies from a group of the layout `resolve`.
pub(super) fn build_copies(
    device: &wgpu::Device,
    resolve: &wgpu::BindGroupLayout,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("frame-cones-copies"),
        source: wgpu::ShaderSource::Wgsl(format!("{RESOLVE}{COPIES}").into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("frame-cones-copies"),
        bind_group_layouts: &[Some(resolve)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("frame-cones-copies"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("at_corner"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("copies"),
            compilation_options: Default::default(),
            targets: &[Some(NORMALS.into()), Some(DEPTHS.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn float(bytes: &[u8], at: usize) -> f32 {
        f32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
    }

    #[test]
    fn the_step_s_constants_state_the_target_the_radius_and_no_frame_before() {
        let cones = Cones {
            falloff: 0.03,
            thin: 0.005,
            ..Cones::UNSTATED
        };
        let bytes = constants(&cones, (400, 200), 0.5);
        let sizes: Vec<f32> = (0..4).map(|i| float(&bytes, 0x10 + 4 * i)).collect();
        assert_eq!(sizes, [400.0, 200.0, 1.0 / 400.0, 1.0 / 200.0]);
        // The radius in pixels of the target, and what multiplies it on a surface and on hair.
        assert_eq!(float(&bytes, 0xC4), 6.0);
        assert_eq!((float(&bytes, 0xC8), float(&bytes, 0xCC)), (1.0, 0.5));
        assert_eq!(float(&bytes, 0xD0), NEAR_CAP);
        assert_eq!(float(&bytes, 0xFC), 200.0 * 0.5 * 0.005 / 0.5);
        // No frame before, and the noise's first slice.
        assert_eq!(bytes[0x20..0x2C], [0; 12]);
    }

    #[test]
    fn the_view_s_block_holds_the_axes_both_ways_and_the_projection_s_scales() {
        // A view that looks along +Y with +Z up, twice as wide as it is high.
        let axes = Axes {
            across: Vec3::X * 2.0,
            up: Vec3::Z,
            axis: Vec3::Y,
            near: 0.1,
            far: 100.0,
        };
        let bytes = view(&axes);
        let row = |at: usize| [0, 4, 8].map(|i| float(&bytes, at + i));
        // The world's axes as the view's right, up and back hold them.
        assert_eq!(row(0x00), [1.0, 0.0, 0.0]);
        assert_eq!(row(0x10), [0.0, 0.0, -1.0]);
        assert_eq!(row(0x20), [0.0, 1.0, 0.0]);
        // The view's right, up and back along the world's axes.
        assert_eq!(row(0x80), [1.0, 0.0, 0.0]);
        assert_eq!(row(0x90), [0.0, 0.0, 1.0]);
        assert_eq!(row(0xA0), [0.0, -1.0, 0.0]);
        assert_eq!((float(&bytes, 0x40), float(&bytes, 0x54)), (0.5, 1.0));
    }

    #[test]
    fn the_lights_block_turns_the_sun_on_and_states_how_the_occlusion_weighs() {
        let bytes = lights(&Cones::UNSTATED, (640, 360));
        assert_eq!(bytes[0x30..0x34], 1u32.to_le_bytes());
        let weighs: Vec<f32> = (0..3).map(|i| float(&bytes, 0x44 + 4 * i)).collect();
        assert_eq!(weighs, [STRENGTH_LOST, -0.5, 1.0]);
        assert_eq!(bytes[0x210..0x214], 640u32.to_le_bytes());
        assert_eq!(bytes[0x214..0x218], 360u32.to_le_bytes());
        // Nothing else is stated: no local light.
        let rest = bytes[..0x30].iter().chain(&bytes[0x34..0x44]);
        assert!(rest.chain(&bytes[0x50..0x210]).all(|byte| *byte == 0));
    }

    #[test]
    fn the_noise_is_headed_and_holds_three_bytes_a_texel_and_the_copies_parse() {
        let words = noise();
        assert_eq!(words[..4], HEADER);
        assert_eq!(words.len() as u32, 4 + NOISE_WORDS);
        assert!(words[4..].iter().all(|word| word >> 24 == 0));
        // Its first byte spreads over every angle about evenly.
        let mut bins = [0u32; 8];
        for word in &words[4..] {
            bins[(word & 0xFF) as usize >> 5] += 1;
        }
        let even = NOISE_WORDS / 8;
        assert!(
            bins.iter().all(|bin| bin.abs_diff(even) < even / 20),
            "{bins:?}"
        );
        let source = format!("{RESOLVE}{COPIES}");
        let module = naga::front::wgsl::parse_str(&source).map_err(|e| e.emit_to_string(&source));
        assert!(module.is_ok(), "{}", module.err().unwrap_or_default());
    }
}
