//! What the frame hands a lit forward surface's pixel stage of the light it is lit by: the
//! directional light's record and the light from all around, as the game lays them out, made
//! once a scene and written again each time that light moves.

use std::f32::consts::PI;
use std::num::NonZeroU32;

use glam::Vec3;

use super::shared::Made;
use super::{Bound, Cones, Feed, Sky};
use crate::game_shaders::bindings::Resource;

/// A binding of a forward stage the frame fills, each time the light it is lit by moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FrameFeed {
    /// The game's record of the directional light.
    DirectionalLight,
    /// The light from all around, a probe's nine numbers as the game's seven slices hold them.
    AmbientMap,
    /// The game's lighting record of the view ([`ViewLighting`]).
    ViewLighting,
    /// The table of what a surface reflects of an even light, by the cosine to the eye across
    /// and the roughness down.
    EnvironmentFit,
    /// The probes' light, the atlas the view's record lays out ([`probe_light`]).
    ProbeRadiance,
    /// How far each probe sees along every way.
    ProbeVisibility,
    /// One of the targets the surfaces were drawn into, by its location: what the game's
    /// lighting program lights ([`super::frame_light`]).
    Target(u8),
    /// The depth the surfaces were drawn with.
    Depth,
    /// The screen's mask of the directional light.
    SunMask,
    /// The view's own record of a lighting pass: from a pixel to the ray through it.
    ViewRecord,
    /// The table a disc of light's share above a surface's horizon is read from.
    Falloff,
    /// The light from all around on what each pixel shows: the matte light, the gloss, and the
    /// gloss of a surface under a clear coat ([`super::frame_around`]).
    AroundMatte,
    AroundGloss,
    AroundGlossUnder,
    /// The lights by cell of the screen: one cell that holds none.
    NoLights,
    /// A texture, a buffer or a block of constants the frame keeps for the steps beside its
    /// lighting, by the hash of the name the game's programs know it by
    /// ([`super::frame_steps`]).
    Kept(u32),
    /// A texture the frame keeps under that name, as a comparison sampler reads it.
    Compared(u32),
}

/// The view's lighting record, 2,044 bytes, as a lit forward program reads it, with one probe
/// at the camera holding the light from all around: the pixel lies inside the first of two probe
/// levels for its reflection and outside the second, past which the light from all around is the
/// ambient map's.
// The places a lit program reads, each a field; what it does not read is padding, noughts.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ViewLighting {
    _head: [u32; 59],
    /// The way towards the lit body; the haze's probe is taken along it.
    pub towards: [f32; 3],
    _lux: [u32; 4],
    /// How far the light's roughness is taken towards one in the open, and in a cloud's shadow.
    // In the open at least ten times the disc's half angle, up to 0.03.
    pub roughness_mod: f32,
    pub roughness_mod_cloud_shadow: f32,
    /// The haze's strength, and how far a light the clouds hide is taken towards it.
    pub haze_intensity: f32,
    pub haze_blend_scale: f32,
    /// The tangent and the cosine of the angle the lit body's disc is seen half of.
    pub disc_tangent: f32,
    pub disc_cosine: f32,
    _before_sheen_desat: [u32; 8],
    /// How far a sheen material's colour is desaturated towards its luminance (0 at rest).
    pub sheen_desaturation: f32,
    _before_sheen_roughness: [u32; 26],
    /// Roughness added to a sheen material above water, scaled by the ramp at +0x1C0 (0 at rest).
    pub sheen_roughness_boost: f32,
    _before_sheen_ramp: [u32; 4],
    /// Packed half-float bounds `(lo, hi)` for the sheen roughness boost (`(0.0, 1.0)` at rest so
    /// `hi - lo` is non-zero and never divides by zero).
    pub sheen_roughness_ramp: u32,
    _before_occlusion: [u32; 25],
    /// How much of the occlusion a lighting program takes.
    pub occlusion: f32,
    _before_fog: [u32; 1],
    /// How far blue noise moves the fog's lookup: nought while the game's jitter is off.
    pub fog_jitter: [f32; 2],
    _fog: [u32; 2],
    /// The depth the fog's slices reach, in metres.
    pub fog_reach: f32,
    /// The clouds' share past their map's edge, and what is added to the share through them.
    pub cloud_shadow_base: f32,
    pub cloud_shadow_lift: f32,
    _exponent: u32,
    /// The slices' spacing and their count less one: a slice is `log2(1 + d * count) * scale`.
    pub fog_slice_scale: f32,
    pub fog_slices: f32,
    _before_alpha: [u32; 97],
    /// The two distances a surface of a material that asks fades over.
    pub alpha_fade: [f32; 2],
    _alpha: u32,
    /// How far noise moves the place a probe level is tested at.
    pub probe_jitter: f32,
    _before_depth: [u32; 5],
    /// How a vehicle's blended surface turns depth into its share of the ambient map over the
    /// ambient volumes: `[0] * ln([1] * depth + 1)`, the map's past 0.9.
    // ⚠ The game states a fifth and 31 over the volumes' reach, 256 metres unless a cycle says
    // otherwise, which takes a surface nearer than 735 metres wholly from the volumes. The editor
    // holds no ambient volume, so the scale is one no depth leaves under 0.9: the map, which holds
    // what a volume in the open would.
    pub ambient_by_depth: [f32; 2],
    /// The probe levels' cells across and up, which divide that noise.
    pub probe_grid: [u32; 2],
    /// The first level's middle and its half width across; its half height is `probe_half_z`.
    // A probe of cell `c` stands at `middle + half * ((c + 0.5) / cells * 2 - 1)`: with one cell,
    // at the middle.
    pub probe_middle: [f32; 3],
    pub probe_half: f32,
    _between_middles: [u32; 19],
    pub probe_half_z: f32,
    _before_levels: [u32; 16],
    /// The first level's place, which the scales times the world's place are added to.
    // The pixel is inside the level where each of the three sums lies within one.
    pub level_place: [f32; 3],
    pub level_scale: f32,
    /// The second level's.
    pub outer_place: [f32; 3],
    pub outer_scale: f32,
    _between_levels: [u32; 15],
    pub level_scale_z: f32,
    _between_heights: [u32; 3],
    pub outer_scale_z: f32,
    _before_atlas: [u32; 12],
    /// One over the probes' atlas's width and height in texels.
    pub atlas_texel: [f32; 2],
    _before_texture: [u32; 4],
    /// The heap entry of the probes' light: the frame binds its own whatever the number.
    pub probe_texture: u32,
    _before_tile: [u32; 7],
    /// The texels a side of a probe's tile inside its border of one; tiles lie 128 to a row.
    pub probe_tile: u32,
    /// The cells of a level across and up past which a probe is not taken.
    pub probe_cells: [u32; 2],
    _before_count: [u32; 102],
    /// How many probe levels there are: both loops over them test before a second turn.
    pub levels: u32,
    _before_remap: [u32; 8],
    /// The glass's weight by depth: `saturate(d * [0] + [1]) * [2] + [3]`.
    pub glass_remap: [f32; 4],
    _before_ambient: [u32; 27],
    /// Where the ambient map lies over the world: `[2] * world + [0, 1]`.
    pub ambient_place: [f32; 2],
    pub ambient_scale: f32,
    /// What the pass's own reflection is multiplied by.
    pub reflection_scale: f32,
    _tail: [u32; 8],
}

const _: () = assert!(std::mem::size_of::<ViewLighting>() == 2044);

/// The bytes of the view's lighting record.
const VIEW_BYTES: usize = 2044;
/// The glass remap's four rows when no cycle states them, the cycle table's own: from nought to
/// five metres, a weight of one at both.
const GLASS_REMAP_ROWS: [f32; 4] = [0.0, 5.0, 1.0, 1.0];
/// The reflection's scale, a row of the cycle the editor's reader does not name: the table's own.
const REFLECTION_SCALE: f32 = 0.3;
/// The game's cap on the fog's reach, in metres.
const FOG_REACH: f32 = 10_000.0;
/// The texels a side of the probe's tile, inside its border: the editor's, the game's being a
/// setting.
pub(super) const PROBE_TILE: u32 = 16;
/// The atlas's texels a side: one tile and its border.
const ATLAS: u32 = PROBE_TILE + 2;

impl ViewLighting {
    /// The record for `sky`, with its one probe at `camera`.
    // A place of exactly one across lies inside the first level for the reflection's test (`<=
    // 1`) and is no level's inside for the test of the light from all around (`< 1`), which goes
    // on to the second level; a place of two lies outside that, and the program takes the
    // ambient map. Only a pixel whose noise is nought (one in 2^24) stops at the first level there.
    pub(super) fn of(sky: &Sky, camera: Vec3) -> Self {
        let towards = sky.towards.try_normalize().unwrap_or(Vec3::Z);
        let (roughness_mod, disc) = sky.tone.map_or((0.0, 0.0), |t| (t.roughness_mod, t.disc));
        let half_angle = disc.atan();
        let clouds = &sky.scene.clouds;
        let [near, far, least, most] = sky.scene.glass_remap.unwrap_or(GLASS_REMAP_ROWS);
        let by_depth = 1.0 / (far - near);
        Self {
            _head: [0; 59],
            towards: towards.to_array(),
            _lux: [0; 4],
            roughness_mod: roughness_mod.max((10.0 * half_angle).min(0.03)),
            roughness_mod_cloud_shadow: clouds.roughness_mod,
            haze_intensity: clouds.haze,
            haze_blend_scale: clouds.haze_blend,
            disc_tangent: disc,
            disc_cosine: half_angle.cos(),
            _before_sheen_desat: [0; 8],
            sheen_desaturation: 0.0,
            _before_sheen_roughness: [0; 26],
            sheen_roughness_boost: 0.0,
            _before_sheen_ramp: [0; 4],
            // Half-float (0.0, 1.0): hi - lo = 1.0 so the ramp's reciprocal is finite and gives 0.
            sheen_roughness_ramp: 0x3C00_0000,
            _before_occlusion: [0; 25],
            occlusion: (sky.tone)
                .map_or(Cones::UNSTATED, |tone| tone.cones)
                .strength,
            _before_fog: [0; 1],
            fog_jitter: [0.0; 2],
            _fog: [0; 2],
            fog_reach: FOG_REACH,
            // Through the map's texel or past its edge the share is the editor's.
            cloud_shadow_base: clouds.open,
            cloud_shadow_lift: clouds.open - 1.0,
            _exponent: 0,
            fog_slice_scale: 0.1,
            fog_slices: 1023.0,
            _before_alpha: [0; 97],
            alpha_fade: [0.2, 0.1],
            _alpha: 0,
            probe_jitter: 0.25,
            _before_depth: [0; 5],
            ambient_by_depth: [1.0e9, 1.0],
            // ⚠ A grid of nought makes the level test's bounds not a number, and the pixel
            // inside every level.
            probe_grid: [1, 1],
            // The probe stands at the camera: every face the camera sees faces it, so it weighs.
            probe_middle: camera.to_array(),
            probe_half: 1.0,
            _between_middles: [0; 19],
            probe_half_z: 1.0,
            _before_levels: [0; 16],
            level_place: [1.0, 0.0, 0.0],
            level_scale: 0.0,
            outer_place: [2.0; 3],
            outer_scale: 0.0,
            _between_levels: [0; 15],
            level_scale_z: 0.0,
            _between_heights: [0; 3],
            outer_scale_z: 0.0,
            _before_atlas: [0; 12],
            atlas_texel: [1.0 / ATLAS as f32; 2],
            _before_texture: [0; 4],
            probe_texture: 0,
            _before_tile: [0; 7],
            probe_tile: PROBE_TILE,
            probe_cells: [1, 1],
            _before_count: [0; 102],
            // ⚠ Nought is no rest: the count less one wraps, and the loops run on past the record.
            levels: 2,
            _before_remap: [0; 8],
            glass_remap: [by_depth, -near * by_depth, most - least, least],
            _before_ambient: [0; 27],
            ambient_place: [0.0; 2],
            ambient_scale: 0.0,
            reflection_scale: REFLECTION_SCALE,
            _tail: [0; 8],
        }
    }

    pub(super) fn bytes(&self) -> [u8; VIEW_BYTES] {
        use std::mem::offset_of;
        let mut bytes = [0u8; VIEW_BYTES];
        let mut put = |at: usize, words: &[u32]| {
            for (i, word) in words.iter().enumerate() {
                bytes[at + 4 * i..at + 4 * i + 4].copy_from_slice(&word.to_le_bytes());
            }
        };
        let bits = |floats: &[f32]| floats.iter().map(|f| f.to_bits()).collect::<Vec<u32>>();
        put(offset_of!(Self, towards), &bits(&self.towards));
        let direct = [
            self.roughness_mod,
            self.roughness_mod_cloud_shadow,
            self.haze_intensity,
            self.haze_blend_scale,
            self.disc_tangent,
            self.disc_cosine,
        ];
        put(offset_of!(Self, roughness_mod), &bits(&direct));
        put(
            offset_of!(Self, sheen_desaturation),
            &bits(&[self.sheen_desaturation]),
        );
        put(
            offset_of!(Self, sheen_roughness_boost),
            &bits(&[self.sheen_roughness_boost]),
        );
        put(
            offset_of!(Self, sheen_roughness_ramp),
            &[self.sheen_roughness_ramp],
        );
        put(offset_of!(Self, occlusion), &bits(&[self.occlusion]));
        put(offset_of!(Self, fog_jitter), &bits(&self.fog_jitter));
        let fog = [
            self.fog_reach,
            self.cloud_shadow_base,
            self.cloud_shadow_lift,
        ];
        put(offset_of!(Self, fog_reach), &bits(&fog));
        let slices = [self.fog_slice_scale, self.fog_slices];
        put(offset_of!(Self, fog_slice_scale), &bits(&slices));
        put(offset_of!(Self, alpha_fade), &bits(&self.alpha_fade));
        put(offset_of!(Self, probe_jitter), &bits(&[self.probe_jitter]));
        put(
            offset_of!(Self, ambient_by_depth),
            &bits(&self.ambient_by_depth),
        );
        put(offset_of!(Self, probe_grid), &self.probe_grid);
        put(offset_of!(Self, probe_middle), &bits(&self.probe_middle));
        put(offset_of!(Self, probe_half), &bits(&[self.probe_half]));
        put(offset_of!(Self, probe_half_z), &bits(&[self.probe_half_z]));
        put(offset_of!(Self, level_place), &bits(&self.level_place));
        put(offset_of!(Self, level_scale), &bits(&[self.level_scale]));
        put(offset_of!(Self, outer_place), &bits(&self.outer_place));
        put(offset_of!(Self, outer_scale), &bits(&[self.outer_scale]));
        put(
            offset_of!(Self, level_scale_z),
            &bits(&[self.level_scale_z]),
        );
        put(
            offset_of!(Self, outer_scale_z),
            &bits(&[self.outer_scale_z]),
        );
        put(offset_of!(Self, atlas_texel), &bits(&self.atlas_texel));
        put(offset_of!(Self, probe_texture), &[self.probe_texture]);
        put(offset_of!(Self, probe_tile), &[self.probe_tile]);
        put(offset_of!(Self, probe_cells), &self.probe_cells);
        put(offset_of!(Self, levels), &[self.levels]);
        put(offset_of!(Self, glass_remap), &bits(&self.glass_remap));
        let ambient = [
            self.ambient_place[0],
            self.ambient_place[1],
            self.ambient_scale,
            self.reflection_scale,
        ];
        put(offset_of!(Self, ambient_place), &bits(&ambient));
        bytes
    }
}

/// The way a place `(u, v)` of a probe's tile, each from -1 to 1, stands for, as the lit program
/// lays a tile out: equal areas of the sphere, the upper half inside the diamond `|u| + |v| <= 1`,
/// the sign of x by u's and of y by v's. A place past an edge is folded back across it, as a
/// tile's border holds.
fn way_of(u: f32, v: f32) -> Vec3 {
    let fold = |a: f32, b: f32| match a.abs() > 1.0 {
        true => (a.signum() * (2.0 - a.abs()), -b),
        false => (a, b),
    };
    let (u, v) = fold(u, v);
    let (v, u) = fold(v, u);
    let (a, b) = (u.abs(), v.abs());
    let (r, z, along) = match a + b <= 1.0 {
        true => (a + b, 1.0 - (a + b) * (a + b), b),
        false => {
            let r = 2.0 - a - b;
            (r, r * r - 1.0, 1.0 - a)
        }
    };
    // The share of a quarter turn from +x towards +y.
    let turn = if r > 0.0 { along / r } else { 0.0 } * std::f32::consts::FRAC_PI_2;
    let across = (1.0 - z * z).max(0.0).sqrt();
    Vec3::new(
        across * turn.cos() * if u < 0.0 { -1.0 } else { 1.0 },
        across * turn.sin() * if v < 0.0 { -1.0 } else { 1.0 },
        z,
    )
}

/// The light that comes along `way` of what `sky` holds of the surroundings: the probe's nine
/// numbers where it has them, else the resolve's sky over its ground.
fn light_along(sky: &Sky, way: Vec3) -> Vec3 {
    let Some(nine) = &sky.scene.around else {
        return sky.ground.lerp(sky.sky, way.z * 0.5 + 0.5);
    };
    let Vec3 { x, y, z } = way;
    let weights = [
        0.282_095,
        0.488_603 * y,
        0.488_603 * z,
        0.488_603 * x,
        1.092_548 * x * y,
        1.092_548 * y * z,
        0.315_392 * (3.0 * z * z - 1.0),
        1.092_548 * x * z,
        0.546_274 * (x * x - y * y),
    ];
    let held = (nine.iter().zip(weights)).fold(Vec3::ZERO, |sum, (n, w)| sum + *n * w);
    held.max(Vec3::ZERO)
}

/// The probe's tile in its atlas, row by row from the top: each texel the light along the way its
/// middle stands for, the border's the ways past the edges.
pub(super) fn probe_light(sky: &Sky) -> Vec<Vec3> {
    let tile = PROBE_TILE as f32;
    let place = |texel: u32| ((texel as f32 - 0.5) / tile) * 2.0 - 1.0;
    (0..ATLAS * ATLAS)
        .map(|i| light_along(sky, way_of(place(i % ATLAS), place(i / ATLAS))))
        .collect()
}

/// How far the probe sees along every way, in metres: the farthest a half holds, so that nothing
/// stands between it and any place it lights.
const SEES: f32 = 65_504.0;

/// The bytes of the directional light's record.
const RECORD_BYTES: usize = 340;
// Where the way the light travels, its light, its strength and an interior's tint lie in it.
const TRAVELS: usize = 0x110;
const LIGHT: usize = 0x12C;
const STRENGTH: usize = 0x138;
const TINT: usize = 0x148;
/// The slices of the ambient map, four halves each.
const SLICES: u32 = 7;

/// The directional light's record for `sky`.
// The lit program shades by the opposite of the way at +0x110 and multiplies the light at +0x12C
// by the ambient cube's scalar and by the air's row, which the binder states as one: the editor's
// whole sun is stated here. The strength at +0x138 is loaded and not read; an interior's tint is
// taken towards by the interior's share, and one leaves the light as it is whatever that share.
pub(super) fn directional_light(sky: &Sky) -> [u8; RECORD_BYTES] {
    let towards = sky.towards.try_normalize().unwrap_or(Vec3::Z);
    let mut bytes = [0u8; RECORD_BYTES];
    let mut put = |at: usize, floats: &[f32]| {
        for (i, float) in floats.iter().enumerate() {
            bytes[at + 4 * i..at + 4 * i + 4].copy_from_slice(&float.to_le_bytes());
        }
    };
    put(TRAVELS, &(-towards).to_array());
    put(LIGHT, &sky.sun.to_array());
    put(STRENGTH, &[1.0]);
    put(TINT, &[1.0; 3]);
    bytes
}

/// The nine numbers that give back the sky over the ground as the resolve takes two colours: on
/// a surface that faces `n`, pi times the ground mixed with the sky by `n.z * 0.5 + 0.5`.
fn two_colours(sky: Vec3, ground: Vec3) -> [Vec3; 9] {
    let mut nine = [Vec3::ZERO; 9];
    nine[0] = (sky + ground) * (PI / 2.0 / 0.886_227);
    nine[2] = (sky - ground) * (PI / 2.0 / 1.023_328);
    nine
}

/// The seven slices of the ambient map for `sky`: each colour of each of the probe's nine numbers
/// at the channel of the slice the lit program reads it from.
// Numbers by [`super::nine_of`]'s order: the even one, y, z, x, xy, yz, 3z²-1, xz, x²-y².
pub(super) fn ambient_slices(sky: &Sky) -> [[f32; 4]; SLICES as usize] {
    let nine = (sky.scene.around).unwrap_or_else(|| two_colours(sky.sky, sky.ground));
    let slice = |rgb: Vec3, fourth: f32| [rgb.x, rgb.y, rgb.z, fourth];
    [
        slice(nine[0], nine[3].x),
        slice(nine[1], nine[3].y),
        slice(nine[2], nine[3].z),
        slice(nine[7], nine[8].x),
        slice(nine[5], nine[8].y),
        slice(nine[4], nine[8].z),
        slice(nine[6], 0.0),
    ]
}

/// The buffers and the texture a scene made of the frame's light.
#[derive(Default)]
pub(super) struct FrameHeld {
    /// Each made as large as the first stage that bound it asked.
    lights: Vec<wgpu::Buffer>,
    ambient: Option<wgpu::Texture>,
    /// The view's lighting record, each as large as the first stage that bound it asked.
    views: Vec<wgpu::Buffer>,
    fit: Option<wgpu::Texture>,
    probe: Option<wgpu::Texture>,
    sees: Option<wgpu::Texture>,
}

/// A half-float texture of four channels, `side` texels a side.
fn halves(device: &wgpu::Device, label: &str, side: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Write `texels`, four halves each, into the square `texture`; their bytes.
fn write_halves(queue: &wgpu::Queue, texture: &wgpu::Texture, texels: &[[f32; 4]]) -> u64 {
    let side = texture.width();
    let bytes: Vec<u8> = (texels.iter().flatten())
        .flat_map(|value| or_io::half::f32_to_half(*value).to_le_bytes())
        .collect();
    queue.write_texture(
        texture.as_image_copy(),
        &bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(8 * side),
            rows_per_image: Some(side),
        },
        wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
    );
    bytes.len() as u64
}

/// A buffer of at least `size` bytes, and of `least`, from `held` or made into it.
fn record(
    device: &wgpu::Device,
    held: &mut Vec<wgpu::Buffer>,
    size: u64,
    least: usize,
) -> wgpu::Buffer {
    let size = size.max(least as u64).next_multiple_of(16);
    if let Some(buffer) = held.iter().find(|buffer| buffer.size() >= size) {
        return buffer.clone();
    }
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("meshlet-frame-record"),
        size,
        usage: wgpu::BufferUsages::UNIFORM
            | wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    held.push(buffer.clone());
    buffer
}

impl FrameHeld {
    /// A buffer of at least `size` bytes the directional light's record is written into.
    fn light(&mut self, device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        record(device, &mut self.lights, size, RECORD_BYTES)
    }

    /// A buffer of at least `size` bytes the view's lighting record is written into.
    fn view(&mut self, device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        record(device, &mut self.views, size, VIEW_BYTES)
    }

    /// The environment fit's table: noughts until a scene's lighting passes hand it the one the
    /// game's own program baked ([`super::frame_light`]).
    fn fit(&mut self, device: &wgpu::Device) -> wgpu::TextureView {
        let (width, height) = super::frame_light::FIT;
        let texture = self.fit.get_or_insert_with(|| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("meshlet-environment-fit"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: super::frame_light::FIT_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        });
        texture.create_view(&wgpu::TextureViewDescriptor::default())
    }

    /// The texture of [`Self::fit`], where a surface reads it.
    pub(super) fn fit_texture(&self) -> Option<&wgpu::Texture> {
        self.fit.as_ref()
    }

    /// The probes' light, one tile and its border.
    fn probe(&mut self, device: &wgpu::Device) -> wgpu::TextureView {
        let texture =
            (self.probe).get_or_insert_with(|| halves(device, "meshlet-probe-light", ATLAS));
        texture.create_view(&wgpu::TextureViewDescriptor::default())
    }

    /// How far the probe sees, one texel for every way.
    fn sees(&mut self, device: &wgpu::Device) -> wgpu::TextureView {
        let texture = (self.sees).get_or_insert_with(|| halves(device, "meshlet-probe-sees", 1));
        texture.create_view(&wgpu::TextureViewDescriptor::default())
    }

    /// The ambient map as an array of slices.
    fn ambient(&mut self, device: &wgpu::Device) -> wgpu::TextureView {
        let texture = self.ambient.get_or_insert_with(|| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("meshlet-ambient-map"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: SLICES,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        });
        texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        })
    }

    /// Write what `sky` lights by, seen from `camera`, into each of them made: how many writes,
    /// and their bytes.
    pub(super) fn write(&self, queue: &wgpu::Queue, sky: &Sky, camera: Vec3) -> (u32, u64) {
        let (mut writes, mut bytes) = (0, 0);
        if !self.lights.is_empty() {
            let record = directional_light(sky);
            for buffer in &self.lights {
                queue.write_buffer(buffer, 0, &record);
                writes += 1;
                bytes += record.len() as u64;
            }
        }
        if let Some(texture) = &self.ambient {
            let texels: Vec<u8> = (ambient_slices(sky).iter().flatten())
                .flat_map(|value| or_io::half::f32_to_half(*value).to_le_bytes())
                .collect();
            queue.write_texture(
                texture.as_image_copy(),
                &texels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(8),
                    rows_per_image: Some(1),
                },
                wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: SLICES,
                },
            );
            writes += 1;
            bytes += texels.len() as u64;
        }
        if !self.views.is_empty() {
            let record = ViewLighting::of(sky, camera).bytes();
            for buffer in &self.views {
                queue.write_buffer(buffer, 0, &record);
                writes += 1;
                bytes += record.len() as u64;
            }
        }
        if let Some(texture) = &self.probe {
            let texels: Vec<[f32; 4]> = (probe_light(sky).iter())
                .map(|light| light.extend(1.0).to_array())
                .collect();
            bytes += write_halves(queue, texture, &texels);
            writes += 1;
        }
        if let Some(texture) = &self.sees {
            bytes += write_halves(queue, texture, &[[SEES; 4]]);
            writes += 1;
        }
        (writes, bytes)
    }
}

/// What a binding of `resource` fed `feed` is bound to where the frame fills it, made into
/// `buffers` or `textures`; `None` where the frame does not, or not for that kind of binding.
pub(super) fn bound(
    device: &wgpu::Device,
    feed: Option<&Feed>,
    resource: &Resource,
    count: Option<NonZeroU32>,
    made: &mut Made,
    buffers: &mut Vec<wgpu::Buffer>,
    textures: &mut Vec<wgpu::TextureView>,
) -> Option<Bound> {
    let Some(Feed::Frame(frame)) = feed else {
        return None;
    };
    match (frame, resource) {
        (
            FrameFeed::DirectionalLight,
            Resource::Uniform { size } | Resource::Storage { size, .. },
        ) => {
            buffers.push(made.frame.light(device, *size));
            Some(match count {
                Some(entries) => Bound::Buffers(buffers.len() - 1, entries.get() as usize),
                None => Bound::Buffer(buffers.len() - 1),
            })
        }
        // Sampled as the game samples it: filtered, slice by slice.
        (
            FrameFeed::AmbientMap,
            Resource::Texture {
                dimension: wgpu::TextureViewDimension::D2Array,
                sample: wgpu::TextureSampleType::Float { .. },
                multisampled: false,
            },
        ) if count.is_none() => {
            textures.push(made.frame.ambient(device));
            Some(Bound::View(textures.len() - 1))
        }
        (FrameFeed::ViewLighting, Resource::Uniform { size } | Resource::Storage { size, .. }) => {
            buffers.push(made.frame.view(device, *size));
            Some(match count {
                Some(entries) => Bound::Buffers(buffers.len() - 1, entries.get() as usize),
                None => Bound::Buffer(buffers.len() - 1),
            })
        }
        // Sampled filtered, as the game samples its own.
        (
            FrameFeed::EnvironmentFit,
            Resource::Texture {
                dimension: wgpu::TextureViewDimension::D2,
                sample: wgpu::TextureSampleType::Float { .. },
                multisampled: false,
            },
        ) if count.is_none() => {
            textures.push(made.frame.fit(device));
            Some(Bound::View(textures.len() - 1))
        }
        // Sampled filtered at its first level, and gathered.
        (
            FrameFeed::ProbeRadiance | FrameFeed::ProbeVisibility,
            Resource::Texture {
                dimension: wgpu::TextureViewDimension::D2,
                sample: wgpu::TextureSampleType::Float { .. },
                multisampled: false,
            },
        ) if count.is_none() => {
            textures.push(match frame {
                FrameFeed::ProbeRadiance => made.frame.probe(device),
                _ => made.frame.sees(device),
            });
            Some(Bound::View(textures.len() - 1))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{falls_on, Scene};
    use super::*;

    fn float(bytes: &[u8], at: usize) -> f32 {
        f32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
    }

    #[test]
    fn the_view_s_lighting_record_holds_each_field_at_the_byte_the_lit_program_reads() {
        use std::mem::offset_of;
        let at = [
            (offset_of!(ViewLighting, towards), 0xEC),
            (offset_of!(ViewLighting, roughness_mod), 0x108),
            (offset_of!(ViewLighting, roughness_mod_cloud_shadow), 0x10C),
            (offset_of!(ViewLighting, haze_intensity), 0x110),
            (offset_of!(ViewLighting, haze_blend_scale), 0x114),
            (offset_of!(ViewLighting, disc_tangent), 0x118),
            (offset_of!(ViewLighting, disc_cosine), 0x11C),
            (offset_of!(ViewLighting, sheen_desaturation), 0x140),
            (offset_of!(ViewLighting, sheen_roughness_boost), 0x1AC),
            (offset_of!(ViewLighting, sheen_roughness_ramp), 0x1C0),
            (offset_of!(ViewLighting, occlusion), 0x228),
            (offset_of!(ViewLighting, fog_jitter), 0x230),
            (offset_of!(ViewLighting, fog_reach), 0x240),
            (offset_of!(ViewLighting, cloud_shadow_base), 0x244),
            (offset_of!(ViewLighting, cloud_shadow_lift), 0x248),
            (offset_of!(ViewLighting, fog_slice_scale), 0x250),
            (offset_of!(ViewLighting, fog_slices), 0x254),
            (offset_of!(ViewLighting, alpha_fade), 0x3DC),
            (offset_of!(ViewLighting, probe_jitter), 0x3E8),
            (offset_of!(ViewLighting, ambient_by_depth), 0x400),
            (offset_of!(ViewLighting, probe_grid), 0x408),
            (offset_of!(ViewLighting, probe_middle), 0x410),
            (offset_of!(ViewLighting, probe_half), 0x41C),
            (offset_of!(ViewLighting, probe_half_z), 0x46C),
            (offset_of!(ViewLighting, level_place), 0x4B0),
            (offset_of!(ViewLighting, level_scale), 0x4BC),
            (offset_of!(ViewLighting, outer_place), 0x4C0),
            (offset_of!(ViewLighting, outer_scale), 0x4CC),
            (offset_of!(ViewLighting, level_scale_z), 0x50C),
            (offset_of!(ViewLighting, outer_scale_z), 0x51C),
            (offset_of!(ViewLighting, atlas_texel), 0x550),
            (offset_of!(ViewLighting, probe_texture), 0x568),
            (offset_of!(ViewLighting, probe_tile), 0x588),
            (offset_of!(ViewLighting, probe_cells), 0x58C),
            (offset_of!(ViewLighting, levels), 0x72C),
            (offset_of!(ViewLighting, glass_remap), 0x750),
            (offset_of!(ViewLighting, ambient_place), 0x7CC),
            (offset_of!(ViewLighting, ambient_scale), 0x7D4),
            (offset_of!(ViewLighting, reflection_scale), 0x7D8),
        ];
        for (field, byte) in at {
            assert_eq!(field, byte, "0x{byte:X}");
        }
        // The bytes put each field where the struct lays it.
        let record = ViewLighting::of(&Sky::default(), Vec3::new(3.0, -4.0, 5.0));
        let bytes = record.bytes();
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four"));
        assert_eq!(word(0x72C), record.levels);
        assert_eq!(float(&bytes, 0x7D8), record.reflection_scale);
        assert_eq!(float(&bytes, 0x4B8), record.level_place[2]);
        assert_eq!(float(&bytes, 0x4C8), record.outer_place[2]);
        assert_eq!(float(&bytes, 0x414), -4.0, "the probe's middle");
        assert_eq!(float(&bytes, 0x46C), record.probe_half_z);
        assert_eq!(float(&bytes, 0x554), record.atlas_texel[1]);
        assert_eq!([word(0x588), word(0x58C), word(0x590)], [16, 1, 1]);
        assert!(
            bytes[..0xEC].iter().all(|b| *b == 0),
            "nothing before the light's way"
        );
    }

    #[test]
    fn the_frame_s_records_are_written_again_when_the_camera_moves() {
        use super::super::{light_bytes, Kept, Lighting};
        let lit = |camera: Vec3| Lighting {
            view_proj: glam::Mat4::IDENTITY,
            sky: Sky::default(),
            camera,
        };
        let mut kept = Kept::default();
        let mut take = |lighting: &Lighting| {
            let light = light_bytes(lighting, false);
            kept.take([0; 64], None, &light).light
        };
        assert!(take(&lit(Vec3::Z)), "the first frame");
        assert!(!take(&lit(Vec3::Z)), "at rest");
        assert!(take(&lit(Vec3::new(4.0, 0.0, 1.0))), "the camera moved");
    }

    /// What the lit program takes of the slices along `d`, in the order and with the constants
    /// of its instructions: the even number, the three that lean, the three products, then the
    /// two that bend.
    fn as_the_program_reads(slices: &[[f32; 4]; 7], d: Vec3) -> Vec3 {
        let rgb = |s: usize| Vec3::new(slices[s][0], slices[s][1], slices[s][2]);
        let fourth =
            |a: usize, b: usize, c: usize| Vec3::new(slices[a][3], slices[b][3], slices[c][3]);
        let Vec3 { x, y, z } = d;
        0.886_227 * rgb(0)
            + 1.023_328 * z * rgb(2)
            + 1.023_328 * y * rgb(1)
            + 1.023_328 * x * fourth(0, 1, 2)
            + 0.858_086 * y * z * rgb(4)
            + 0.858_086 * x * z * rgb(3)
            + 0.858_086 * x * y * rgb(5)
            + (0.743_125 * z * z - 0.247_708) * rgb(6)
            + 0.429_043 * (x * x - y * y) * fourth(3, 4, 5)
    }

    #[test]
    fn the_ambient_map_s_slices_give_back_what_the_probe_s_nine_numbers_give() {
        // Every number its own, the even one large enough that nothing falls under nought.
        let nine: [Vec3; 9] = std::array::from_fn(|i| match i {
            0 => Vec3::new(5.0, 6.0, 7.0),
            _ => Vec3::new(0.1, 0.05, -0.02) * i as f32,
        });
        let sky = Sky {
            scene: Scene {
                around: Some(nine),
                ..Scene::default()
            },
            ..Sky::default()
        };
        let slices = ambient_slices(&sky);
        for way in [
            Vec3::Z,
            Vec3::new(0.48, 0.6, 0.64),
            Vec3::new(-0.8, 0.0, -0.6),
        ] {
            let (read, given) = (as_the_program_reads(&slices, way), falls_on(&nine, way));
            assert!(
                (read - given).abs().max_element() < 1e-3,
                "{way}: {read} {given}"
            );
        }
        // Where the sky and the ground are two colours: what the resolve gives a surface of them.
        let two = Sky::default();
        let slices = ambient_slices(&two);
        for way in [Vec3::Z, -Vec3::Z, Vec3::X, Vec3::new(0.0, 0.6, 0.8)] {
            let wanted = two.ground.lerp(two.sky, way.z * 0.5 + 0.5) * PI;
            let read = as_the_program_reads(&slices, way);
            assert!(
                (read - wanted).abs().max_element() < 1e-4,
                "{way}: {read} {wanted}"
            );
        }
        assert_ne!(ambient_slices(&Sky::at(19.0, 0.5)), slices, "the sky moved");
    }
}
