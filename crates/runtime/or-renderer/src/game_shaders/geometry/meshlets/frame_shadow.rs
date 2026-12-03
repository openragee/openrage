//! The sun's shadow on a GTA VI frame, by the game's own program: a compute program takes each
//! pixel of a tile of sixteen by sixteen to the map the surfaces were drawn into as the light
//! sees them, compares, searches for what stands before the pixel, filters, and writes the root
//! of the share of the light that arrives, which the lighting programs read. What is here is
//! what it is handed: the cascades' constants for the editor's one tile, the view, the tiles of
//! the frame, a table of noise, and a copy of the map for the sampler that does not compare.

use std::sync::Arc;

use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use super::forward::LIT;
use super::frame_light::Axes;
use super::frame_steps::StepGroups;
use super::frame_tone::FrameTone;
use super::shared::Made;
use super::sun_shadow::{BIAS, TILE};
use super::{Feed, FrameFeed, Held, MeshletScene};
use crate::game_shaders::targets::render_target;

/// What an install's tuning values state of the sun's shadow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cascades {
    /// How far a cascade's edge is dithered, as twelfths of a texel of the map.
    pub edge_filter: f32,
    /// What a surface's lean away from the light adds to the depth it is compared at.
    pub slope_bias: f32,
    /// How far behind what casts it, in the world's units, a shadow's edge stops widening.
    pub soft_within: f32,
    /// The angle the sun's disc is seen under, in degrees, on a clear day and under full cloud.
    pub sun: f32,
    pub sun_covered: f32,
    /// What multiplies the filter's width indoors.
    pub interior: f32,
}

impl Cascades {
    /// The game's own numbers where an install's tuning values state none.
    pub const UNSTATED: Self = Self {
        edge_filter: 5.0,
        slope_bias: 0.25,
        soft_within: 30.0,
        sun: 0.53,
        sun_covered: 10.0,
        interior: 0.2,
    };
}

/// The names the game's programs know what the frame keeps for this step by, as hashes: the
/// cascades' constants, the block of the view and of the march through the screen, the tiles
/// as the step reads and marks them and as the lighting reads them, the map, the noise, the
/// two textures the step writes, and the lights' block.
pub const CASCADES: u32 = 0xA6D7_79F9;
pub const MARCH: u32 = 0x37F2_F968;
pub const TILES: u32 = 0x7BBD_A276;
pub const TILES_READ: u32 = 0x5414_EF43;
pub const MAP: u32 = 0x7826_2FB4;
pub const NOISE: u32 = 0x12A7_C75B;
pub const ROOTS: u32 = 0xD21D_C24E;
pub const TINT: u32 = 0x9982_2A87;
const LIGHTS: u32 = 0xBC56_297B;

const CASCADE_BYTES: usize = 656;
const MARCH_BYTES: usize = 560;
/// The cascades the block states: the editor's one tile, four times.
const COUNT: usize = 4;
/// What each cascade multiplies the slope's bias by, the most that bias comes to, and the most
/// texels its filter reaches, for a map of 1024 texels a side.
const SLOPE: [f32; COUNT] = [1.8125, 2.084_375, 2.265_625, 2.265_625];
const SLOPE_CAP: [f32; COUNT] = [0.003, 0.002_25, 0.003, 0.003_75];
pub(super) const WIDEST: [f32; COUNT] = [96.0, 24.0, 24.0, 8.0];
/// How far behind what casts it a shadow's edge stops widening, in multiples of the sun's
/// disc at a distance of one, before the install's own limit.
const SOFT_DISCS: f32 = 50.0;
/// The pixels a side of a tile, and the most tiles a side a tile's word can number.
const TILE_PIXELS: u32 = 16;
const MOST_TILES: u32 = 256;
/// The flag of a tile's word that has the clouds' share taken into the mask.
const CLOUDS: u32 = 0x8;
/// The words a buffer read by address states before its first element: its element size, then
/// dwords of 32 bits read as unsigned numbers.
const HEADER: [u32; 4] = [4, (4 << 8) | 32, 0, 0];
/// The noise: one slice of 64 texels a side, a byte a texel.
const NOISE_SIDE: u32 = 64;
const DEPTHS: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

fn put(bytes: &mut [u8], at: usize, floats: &[f32]) {
    for (i, float) in floats.iter().enumerate() {
        bytes[at + 4 * i..at + 4 * i + 4].copy_from_slice(&float.to_le_bytes());
    }
}

/// The cascades' constants for a shadow cast by `cast`, the matrix from the world to the
/// editor's tile, as a frame seen from `eye` reads them; with none cast, noughts, with which
/// the program takes every pixel as lit.
// The program takes a place about the eye to a cascade by three axes, a scale and an offset,
// to -0.5..0.5 across and down and 0..1 in depth, the nearest the light at nought; a cascade's
// row of the map is a quarter of its height, so the tile is the first of four and every
// cascade is stated as that one. The game fits four boxes about its camera, far deeper than
// they are wide; the fit here is the editor's, a tile as deep as it is wide, and so are two
// numbers that follow from it. No caster stands farther from what it shades than the tile is
// deep, so a shadow's edge widens no farther than that. And the constant bias holds a surface
// that leans to the light clear of itself as far as the filter's taps reach across it, and a
// texel and a half more: the game's is a share of its own boxes' sizes, and its biases by
// the slope, stated here as it states them, are shares of a depth far greater than the tile's.
fn cascade_block(tuned: &Cascades, cast: Option<Mat4>, eye: Vec3) -> [u8; CASCADE_BYTES] {
    let mut bytes = [0; CASCADE_BYTES];
    let Some(to_tile) = cast else {
        return bytes;
    };
    let rows = [to_tile.row(0), to_tile.row(1), to_tile.row(2)];
    let lengths = rows.map(|row| row.truncate().length());
    // Across the tile, down it (the map's rows run down where the tile's clip space runs up)
    // and into it.
    let axes = [
        rows[0].truncate() / lengths[0],
        -rows[1].truncate() / lengths[1],
        rows[2].truncate() / lengths[2],
    ];
    for world in 0..3 {
        put(&mut bytes, 16 * world, &axes.map(|axis| axis[world]));
    }
    let scale = [lengths[0] * 0.5, lengths[1] * 0.5, lengths[2]];
    let at_eye = rows.map(|row| row.dot(eye.extend(1.0)));
    let offset = [at_eye[0] * 0.5, -at_eye[1] * 0.5, at_eye[2], 0.0];
    let side = TILE as f32;
    put(&mut bytes, 0x2C, &[tuned.edge_filter * 12.0 / side]);
    put(&mut bytes, 0x3C, &[COUNT as f32]);
    let half = |degrees: f32| (degrees * std::f32::consts::PI / 360.0).tan();
    let disc = half(tuned.sun);
    let softness = [disc, half(tuned.sun_covered) - disc, tuned.interior];
    put(&mut bytes, 0x50, &softness);
    // On a clear day: the penumbra of the sun's disc behind a caster as far as the limit.
    let deep = 1.0 / scale[2];
    let widens = disc * SOFT_DISCS.min(tuned.soft_within).min(deep);
    for cascade in 0..COUNT {
        let reach = (widens * side * scale[0]).min(WIDEST[cascade]);
        put(&mut bytes, 0x60 + 4 * cascade, &[reach]);
        put(
            &mut bytes,
            0x70 + 4 * cascade,
            &[side * scale[0] / scale[2]],
        );
        let scales = [scale[0], scale[1], scale[2], 1.0 / scale[2]];
        put(&mut bytes, 0x90 + 16 * cascade, &scales);
        put(&mut bytes, 0xD0 + 16 * cascade, &offset);
        put(&mut bytes, 0x110 + 4 * cascade, &[reach / side + BIAS]);
        let slope = tuned.slope_bias * SLOPE[cascade] * 1024.0 / side;
        put(&mut bytes, 0x120 + 4 * cascade, &[slope]);
        put(
            &mut bytes,
            0x130 + 4 * cascade,
            &[SLOPE_CAP[cascade] * 1024.0 / side],
        );
    }
    // Past the tile's edge the share fades to one, and a place is in a cascade by its depth too.
    put(&mut bytes, 0x88, &[1.0]);
    put(&mut bytes, 0x150, &[side, side, 1.0 / side, 1.0 / side]);
    put(&mut bytes, 0x1C4, &[1.0]);
    bytes
}

/// The block that states the view to the step: its right and its up with the frame's half
/// width and half height at a distance of one, its back, and where the eye stands.
// The rest of the block is the shadow's march through the screen: its lengths, thicknesses
// and opacities. They are left at nought, with which the march changes no pixel: the game
// multiplies them by numbers it holds only while it runs, which are not read.
fn march_block(axes: &Axes, eye: Vec3) -> [u8; MARCH_BYTES] {
    let mut bytes = [0; MARCH_BYTES];
    let (across, up) = (axes.across.length(), axes.up.length());
    let right = axes.across / across;
    put(&mut bytes, 0x00, &[right.x, right.y, right.z, across]);
    let above = axes.up / up;
    put(&mut bytes, 0x10, &[above.x, above.y, above.z, up]);
    put(&mut bytes, 0x20, &(-axes.axis).to_array());
    put(&mut bytes, 0x30, &eye.to_array());
    bytes
}

/// The tiles of a frame of `size` as the step reads them: after the header, a word a tile that
/// holds where it lies across and down and its flags, every tile of the frame in the first
/// bucket; then two words a tile more, the second of which the step marks where a tile's
/// filter ran wide, for the lighting to rebuild its pixels' shares. `Err` for a frame of more
/// tiles a side than a word numbers.
fn tiles(size: (u32, u32)) -> Result<Vec<u32>, super::MeshletError> {
    let (across, down) = (size.0.div_ceil(TILE_PIXELS), size.1.div_ceil(TILE_PIXELS));
    if across > MOST_TILES || down > MOST_TILES {
        return Err(super::MeshletError::Other(format!(
            "the frame is {across} by {down} tiles and the shadow's program numbers {MOST_TILES} a side"
        )));
    }
    let listed = (0..down).flat_map(|y| (0..across).map(move |x| x | y << 8 | CLOUDS << 16));
    let unmarked = std::iter::repeat_n(0, 2 * (across * down) as usize);
    Ok(HEADER.into_iter().chain(listed).chain(unmarked).collect())
}

/// The noise the step turns its taps by: a byte a texel, the turn of the pixel's taps.
// ponytail: the game's table is a blue noise, even across neighbouring pixels; this one is a
// hash, each texel on its own, so a soft edge's grain is coarser than the game's before the
// lighting rebuilds it. Build the game's table where the grain shows.
fn noise() -> Vec<u8> {
    let hashed = |at: u32| {
        let mut word = at.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
        word = (word ^ (word >> 16)).wrapping_mul(0x7FEB_352D);
        word = (word ^ (word >> 15)).wrapping_mul(0x846C_A68B);
        (word >> 24) as u8
    };
    (0..NOISE_SIDE * NOISE_SIDE).map(hashed).collect()
}

/// Two copies no program of the game's makes here: the map's depths into a texture a sampler
/// that does not compare reads, and the traced rays' mask into the texture the lighting reads
/// the step's from.
const COPIES: &str = r#"
@group(0) @binding(0) var map: texture_depth_2d;
@group(0) @binding(1) var traced: texture_2d<f32>;

@vertex fn at_corner(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    return vec4<f32>(corner, 0.0, 1.0);
}

@fragment fn depths(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(textureLoad(map, vec2<i32>(at.xy), 0), 0.0, 0.0, 0.0);
}

@fragment fn roots(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(textureLoad(traced, vec2<i32>(at.xy), 0).r);
}
"#;

/// The step bound to a scene's targets, with what the frame keeps for it.
pub(super) struct Cast {
    steps: Arc<FrameTone>,
    groups: StepGroups,
    /// The root of the share of the light each pixel takes, which the lighting reads, the
    /// tiles' words and the cascades' block, which it reads too.
    pub(super) roots: wgpu::TextureView,
    pub(super) tiles: wgpu::Buffer,
    pub(super) cascades: wgpu::Buffer,
    march: wgpu::Buffer,
    /// The map as floats, and the passes that copy it and the traced rays' mask.
    depths: wgpu::TextureView,
    copies: [wgpu::RenderPipeline; 2],
    copied: wgpu::BindGroup,
    /// The tiles of the frame, and where the words the step marks begin, in bytes.
    count: u32,
    marked: u64,
}

impl Cast {
    /// The step of `steps` bound to `scene`'s targets and map for a frame of `size`, with the
    /// copy of the depth `depth`, the view's record `record` and the lights' block `lights`;
    /// the records of the frame's light are those `made` holds.
    pub(super) fn bind(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        steps: &Arc<FrameTone>,
        scene: &MeshletScene,
        (depth, record, lights): (&wgpu::TextureView, &wgpu::Buffer, &wgpu::Buffer),
        made: &mut Made,
        size: (u32, u32),
    ) -> Result<Self, super::MeshletError> {
        // The step reads the cascades' block as constants and as a buffer of words.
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
        let cascades = block("frame-shadow-cascades", CASCADE_BYTES);
        let march = block("frame-shadow-march", MARCH_BYTES);
        let words = tiles(size)?;
        let count = (words.len() - HEADER.len()) as u32 / 3;
        let tiles = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("frame-shadow-tiles"),
            contents: bytemuck::cast_slice(&words),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let noise = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("frame-shadow-noise"),
                size: wgpu::Extent3d {
                    width: NOISE_SIDE,
                    height: NOISE_SIDE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::default(),
            &noise(),
        );
        let noise = noise.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let stored = wgpu::TextureUsages::STORAGE_BINDING;
        let roots = render_target(device, "frame-shadow-roots", size, LIT, stored);
        let tint = render_target(device, "frame-shadow-tint", size, LIT, stored);
        let none = wgpu::TextureUsages::empty();
        let map = scene.shadow_map.texture().size();
        let map = (map.width, map.height);
        let depths = render_target(device, "frame-shadow-depths", map, DEPTHS, none);
        let seen = |view: &wgpu::TextureView| Some(Feed::Held(Held::View(view.clone())));
        let buffer = |buffer: &wgpu::Buffer| Some(Feed::Held(Held::Buffer(buffer.clone())));
        let kept = |frame: FrameFeed| match frame {
            FrameFeed::Kept(CASCADES) => buffer(&cascades),
            FrameFeed::Kept(MARCH) => buffer(&march),
            FrameFeed::Kept(TILES) => buffer(&tiles),
            FrameFeed::Kept(LIGHTS) => buffer(lights),
            FrameFeed::ViewRecord => buffer(record),
            FrameFeed::Kept(NOISE) => seen(&noise),
            FrameFeed::Compared(MAP) => seen(&scene.shadow_map),
            FrameFeed::Kept(MAP) => seen(&depths),
            FrameFeed::Kept(ROOTS) => seen(&roots),
            FrameFeed::Kept(TINT) => seen(&tint),
            FrameFeed::Depth => seen(depth),
            // A device with no room for the fifth target has none: noughts, which is no coat.
            FrameFeed::Target(at) => match scene.targets.get(usize::from(at)) {
                Some(Some(target)) => seen(target),
                _ => Some(Feed::Bytes(Vec::new())),
            },
            _ => None,
        };
        let groups = steps.cascades.bind(device, queue, &kept, made)?;
        let (copies, copied) = copies(
            device,
            &steps.shadow_copies,
            &scene.shadow_map,
            &scene.mask.roots,
        );
        Ok(Self {
            steps: Arc::clone(steps),
            groups,
            roots,
            tiles,
            cascades,
            march,
            depths,
            copies,
            copied,
            count,
            marked: 4 * (HEADER.len() as u64 + 2 * u64::from(count)),
        })
    }

    /// Write what `tuned` states of the shadow `cast` casts, none where it is `None`, and the
    /// view of `view_proj` from `eye`, into what the step reads.
    pub(super) fn write(
        &self,
        queue: &wgpu::Queue,
        tuned: &Cascades,
        cast: Option<Mat4>,
        (view_proj, eye): (Mat4, Vec3),
    ) {
        queue.write_buffer(&self.cascades, 0, &cascade_block(tuned, cast, eye));
        let axes = Axes::of(view_proj, eye);
        queue.write_buffer(&self.march, 0, &march_block(&axes, eye));
    }

    /// Fill the mask the lighting reads, once the targets, the map and the copy of the depth
    /// hold the frame: by the step over every tile, or with `traced` by a copy of the mask the
    /// traced rays wrote. How many passes it took and how many groups it bound.
    pub(super) fn record(&self, encoder: &mut wgpu::CommandEncoder, traced: bool) -> (u32, u32) {
        let (target, pipeline) = match traced {
            true => (&self.roots, &self.copies[1]),
            false => (&self.depths, &self.copies[0]),
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("frame-shadow-copy"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.copied, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        // No tile's filter has run wide yet: the lighting rebuilds no share of a mark left by
        // a frame before.
        encoder.clear_buffer(&self.tiles, self.marked, None);
        if traced {
            return (1, 1);
        }
        // A group a tile, in one row.
        let count = [self.count, 1, 1];
        self.steps.cascades.dispatch(encoder, &self.groups, count);
        (2, 1 + self.groups.len() as u32)
    }
}

/// The layout and copy pipelines of [`COPIES`], built once per device on [`FrameTone`].
pub(super) struct ShadowCopyPipelines {
    layout: wgpu::BindGroupLayout,
    pipelines: [wgpu::RenderPipeline; 2],
}

impl ShadowCopyPipelines {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let texture =
            |binding: u32, sample_type: wgpu::TextureSampleType| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frame-shadow-copy"),
            entries: &[
                texture(0, wgpu::TextureSampleType::Depth),
                texture(1, wgpu::TextureSampleType::Float { filterable: false }),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("frame-shadow-copy"),
            source: wgpu::ShaderSource::Wgsl(COPIES.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("frame-shadow-copy"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry: &str, format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("frame-shadow-copy"),
                layout: Some(&pipeline_layout),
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
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipelines = [pipeline("depths", DEPTHS), pipeline("roots", LIT)];
        Self { layout, pipelines }
    }
}

/// The two passes of [`COPIES`], the map's and the traced mask's, and the group both read.
fn copies(
    device: &wgpu::Device,
    built: &ShadowCopyPipelines,
    map: &wgpu::TextureView,
    traced: &wgpu::TextureView,
) -> ([wgpu::RenderPipeline; 2], wgpu::BindGroup) {
    let view = wgpu::BindingResource::TextureView;
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("frame-shadow-copy"),
        layout: &built.layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: view(map),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: view(traced),
            },
        ],
    });
    (built.pipelines.clone(), group)
}

#[cfg(test)]
mod tests {
    use super::super::sun_shadow::to_tile;
    use super::*;

    fn float(bytes: &[u8], at: usize) -> f32 {
        f32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
    }

    fn floats<const N: usize>(bytes: &[u8], at: usize) -> [f32; N] {
        std::array::from_fn(|i| float(bytes, at + 4 * i))
    }

    /// Where the program takes `place` in a cascade of `bytes` for a frame seen from `eye`:
    /// by the three axes, then the cascade's scale and offset.
    fn in_cascade(bytes: &[u8], cascade: usize, place: Vec3, eye: Vec3) -> Vec3 {
        let about = place - eye;
        let axis = |row: usize| Vec3::from(floats::<3>(bytes, 16 * row));
        let turned = about.x * axis(0) + about.y * axis(1) + about.z * axis(2);
        let scale = Vec3::from(floats::<3>(bytes, 0x90 + 16 * cascade));
        turned * scale + Vec3::from(floats::<3>(bytes, 0xD0 + 16 * cascade))
    }

    #[test]
    fn every_cascade_takes_a_place_to_where_the_tile_holds_it_a_row_down_the_map() {
        let bounds = (Vec3::new(-1.0, -2.0, 0.0), Vec3::new(1.0, 2.0, 3.0));
        let towards = Vec3::new(0.3, -0.2, 0.9).normalize();
        let cast = to_tile(towards, bounds);
        let eye = Vec3::new(7.0, -5.0, 2.0);
        let bytes = cascade_block(&Cascades::UNSTATED, Some(cast), eye);
        for place in [Vec3::ZERO, bounds.0, bounds.1, Vec3::new(0.4, 1.5, 2.5)] {
            let clip = cast.project_point3(place);
            // Across as the tile, down where the tile's clip space runs up, the same depth.
            let held = Vec3::new(clip.x * 0.5, -clip.y * 0.5, clip.z);
            for cascade in 0..COUNT {
                let taken = in_cascade(&bytes, cascade, place, eye);
                assert!((taken - held).length() < 1e-4, "{taken:?} {held:?}");
            }
        }
        // A step towards the light is nearer in the map.
        let nearer =
            in_cascade(&bytes, 0, towards, eye).z - in_cascade(&bytes, 0, Vec3::ZERO, eye).z;
        assert!(nearer < 0.0);
        assert_eq!(float(&bytes, 0x3C), COUNT as f32);
        let side = TILE as f32;
        assert_eq!(floats(&bytes, 0x150), [side, side, 1.0 / side, 1.0 / side]);
        assert_eq!((float(&bytes, 0x88), float(&bytes, 0x1C4)), (1.0, 1.0));
    }

    #[test]
    fn the_filter_reaches_as_wide_as_the_sun_s_disc_opens_and_no_wider_than_a_cascade_s_most() {
        let tuned = Cascades::UNSTATED;
        let disc = (0.53f32 * std::f32::consts::PI / 360.0).tan();
        let towards = Vec3::Z;
        // A box of a hundred units: the penumbra thirty units behind a caster is a few texels.
        let wide = (Vec3::splat(-50.0), Vec3::splat(50.0));
        let bytes = cascade_block(&tuned, Some(to_tile(towards, wide)), Vec3::ZERO);
        let scale = float(&bytes, 0x90);
        let reach = disc * 30.0 * TILE as f32 * scale;
        assert!((float(&bytes, 0x60) - reach).abs() < 1e-3 && reach < WIDEST[3]);
        // The tile is as deep as it is wide: its depth in texels is its side.
        assert!((float(&bytes, 0x70) - TILE as f32).abs() < 1e-2);
        // A surface is held clear of itself by what the filter reaches and a texel and a half.
        assert!((float(&bytes, 0x110) - (reach / TILE as f32 + BIAS)).abs() < 1e-7);
        // A box of a unit: no caster is farther than the tile is deep, so the filter reaches
        // what the disc opens over that depth, the same share of the tile whatever its size.
        let small = (Vec3::splat(-0.5), Vec3::splat(0.5));
        let bytes = cascade_block(&tuned, Some(to_tile(towards, small)), Vec3::ZERO);
        let over_the_tile = disc * TILE as f32;
        for reach in floats::<COUNT>(&bytes, 0x60) {
            assert!((reach - over_the_tile).abs() < 1e-3, "{reach}");
        }
        // A sun wide enough stands at each cascade's most.
        let broad = Cascades { sun: 40.0, ..tuned };
        let bytes = cascade_block(&broad, Some(to_tile(towards, small)), Vec3::ZERO);
        assert_eq!(floats(&bytes, 0x60), WIDEST);
        let bytes = cascade_block(&tuned, Some(to_tile(towards, small)), Vec3::ZERO);
        // The softness: the disc, what full cloud adds to it, and the width indoors.
        let softness: [f32; 3] = floats(&bytes, 0x50);
        let covered = (10.0f32 * std::f32::consts::PI / 360.0).tan();
        assert_eq!(softness, [disc, covered - disc, 0.2]);
        // The biases: the editor's constant, the slope's by the install's factor, its cap.
        assert_eq!(float(&bytes, 0x120), 0.25 * SLOPE[0] * 1024.0 / TILE as f32);
        assert_eq!(float(&bytes, 0x130), SLOPE_CAP[0] * 1024.0 / TILE as f32);
        assert_eq!(float(&bytes, 0x2C), 5.0 * 12.0 / TILE as f32);
        // No shadow cast: no cascade, every pixel lit.
        let none = cascade_block(&tuned, None, Vec3::ZERO);
        assert!(none.iter().all(|byte| *byte == 0));
    }

    #[test]
    fn the_march_s_block_states_the_view_and_no_opacity() {
        // A view that looks along +Y with +Z up, twice as wide as it is high.
        let axes = Axes {
            across: Vec3::X * 2.0,
            up: Vec3::Z,
            axis: Vec3::Y,
            near: 0.1,
            far: 100.0,
        };
        let eye = Vec3::new(1.0, 2.0, 3.0);
        let bytes = march_block(&axes, eye);
        assert_eq!(floats(&bytes, 0x00), [1.0, 0.0, 0.0, 2.0]);
        assert_eq!(floats(&bytes, 0x10), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(floats(&bytes, 0x20), [0.0, -1.0, 0.0]);
        assert_eq!(floats(&bytes, 0x30), [1.0, 2.0, 3.0]);
        // The march's lengths, thicknesses and opacities, and what the share is taken towards
        // one by: all nought.
        assert!(bytes[0x40..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn every_tile_of_the_frame_is_listed_once_with_the_clouds_flag_and_no_mark() {
        // Forty pixels by seventeen: three tiles by two.
        let words = tiles((40, 17)).expect("a small frame");
        assert_eq!(words[..4], HEADER);
        let flags = CLOUDS << 16;
        let listed = [0, 1, 2, 1 << 8, 1 | 1 << 8, 2 | 1 << 8].map(|at| at | flags);
        assert_eq!(words[4..10], listed);
        assert_eq!(words.len(), 4 + 3 * 6);
        assert!(words[10..].iter().all(|word| *word == 0));
        // A word numbers a tile across and down in a byte each.
        assert!(tiles((16 * 256, 16)).is_ok());
        assert!(tiles((16 * 256 + 1, 16)).is_err());
    }

    #[test]
    fn the_noise_spreads_over_every_turn_and_the_copies_parse() {
        let bytes = noise();
        assert_eq!(bytes.len() as u32, NOISE_SIDE * NOISE_SIDE);
        let mut bins = [0u32; 8];
        for byte in &bytes {
            bins[usize::from(*byte) >> 5] += 1;
        }
        let even = NOISE_SIDE * NOISE_SIDE / 8;
        assert!(
            bins.iter().all(|bin| bin.abs_diff(even) < even / 5),
            "{bins:?}"
        );
        let module = naga::front::wgsl::parse_str(COPIES).map_err(|e| e.emit_to_string(COPIES));
        assert!(module.is_ok(), "{}", module.err().unwrap_or_default());
    }
}
