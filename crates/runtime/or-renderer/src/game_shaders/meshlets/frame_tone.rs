//! A GTA VI frame metered, exposed and toned by the game's own programs: three compute programs
//! take the lit frame's least and greatest luminance, two count its luminances into bins
//! between them and take three means of the bins, a pass works out
//! the stops the frame is exposed by, and a pass tones the lit frame. What is here is what they
//! are handed: the constants a cycle and an install's tuning values state, and the textures and
//! buffers one step leaves the next.

use std::sync::{Arc, Mutex, PoisonError};

use wgpu::util::DeviceExt;

use super::forward::LIT;
use super::frame_cones::Cones;
use super::frame_covered::{Covered, CoveredPipelines};
use super::frame_light::{checked, texel};
use super::frame_shadow::{Cascades, ShadowCopyPipelines};
use super::frame_steps::{
    FrameCompute, FrameComputeStages, FrameDraw, FrameDrawStages, StepGroups,
};
use super::shared::Made;
use super::{Feed, FrameFeed, Held, Sky};
use crate::game_shaders::targets::render_target;

/// What a cycle and an install's tuning values state of the metering and the tone curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tone {
    /// How far the directional light's roughness is taken towards one.
    pub roughness_mod: f32,
    /// The tangent of the angle the lighting body's disc is seen half of.
    pub disc: f32,
    /// The shares of the darkest and of the brightest pixels the meter leaves out.
    pub lowlights: f32,
    pub highlights: f32,
    /// Two curves from the metered luminance to an exposure in stops, and how far from the first
    /// to the second: a scale of the luminance's natural logarithm, an offset in stops, what is
    /// added to the luminance first, and a scale of the luminance itself.
    pub curve: [Curve; 2],
    pub blend: f32,
    /// The luminance a metered frame is brought to, where a cycle meters by it and not by the
    /// curves.
    pub key: Option<f32>,
    /// The least and the most stops, and the stops a cycle adds.
    pub least: f32,
    pub most: f32,
    pub added: f32,
    /// The filmic curve of a bright frame and of a dark one, and the exposures the one and the
    /// other stand at.
    pub bright: Filmic,
    pub dark: Filmic,
    pub bright_at: f32,
    pub dark_at: f32,
    /// What the install and the cycle state of the occlusion.
    pub cones: Cones,
    /// What the install states of the sun's shadow.
    pub shadow: Cascades,
}

/// A curve from a luminance to stops.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Curve {
    pub scale: f32,
    pub vertical: f32,
    pub horizontal: f32,
    pub bending: f32,
}

/// The seven numbers of a filmic curve: shoulder, linear strength and angle, toe strength,
/// numerator and denominator, and the white it maps to one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Filmic(pub [f32; 7]);

/// The names the game's programs know what the frame keeps for these steps by, as hashes: the
/// lit frame the meter reads, the texel of its least and greatest luminance (and, after the
/// rest, what the three steps that take it write and read on the way: the thirds down and
/// across, and the texel itself as its writers name it), the meter's
/// constants, the bins, the means as written and as read, the contrast weights, the scale the
/// frame's light is held in, the texel of the stops, the buffer the exposure's program leaves
/// the frame's curve in, the constants of the exposure and the tone, the frame the tone reads,
/// and the constants that place the triangle a pass draws.
pub const METERED: u32 = 0x8CD7_EA24;
pub const LEAST_AND_GREATEST: u32 = 0x40D6_CB7B;
pub const METER_CONSTANTS: u32 = 0x3916_9F08;
pub const BINS: u32 = 0xFD8F_6AF7;
pub const MEANS: u32 = 0x629C_DEC0;
pub const MEANS_READ: u32 = 0x1688_0484;
pub const CONTRAST: u32 = 0x4453_E49C;
pub const FRAME_SCALE: u32 = 0xDAAF_2AC8;
pub const STOPS: u32 = 0xD5B8_A0FD;
pub const CURVE_LEFT: u32 = 0xE9AD_7A01;
pub const TONE_CONSTANTS: u32 = 0x4EE7_C63F;
pub const TONED: u32 = 0xE218_4FED;
pub const PLACED: u32 = 0x6771_6450;
pub const RANGE_DOWN: u32 = 0x0866_6A56;
pub const RANGE_ACROSS: u32 = 0x7250_C6B2;
pub const RANGE: u32 = 0xE012_5631;
pub const RANGE_DOWN_READ: u32 = 0x1315_D709;
pub const RANGE_ACROSS_READ: u32 = 0xF087_ED7A;

const METER_BYTES: usize = 240;
const TONE_BYTES: usize = 1392;
const PLACED_BYTES: usize = 96;
/// The luminance the meter holds a darker pixel to.
const FLOOR: f32 = 1e-6;
/// The words a buffer read by address states before its first element: its element size, then
/// dwords of 32 bits read as unsigned numbers.
const HEADER: [u32; 4] = [4, (4 << 8) | 32, 0, 0];
const BIN_COUNT: u64 = 256;

/// The side of the square of texels one group of a range step takes to one texel.
const RANGE_GROUP: u32 = 16;
/// The texels of the last range step's row: the frame's own least, greatest and mean in the
/// first, and what it keeps from frame to frame in the third to the fifth.
const RANGE_TEXELS: u32 = 5;

/// The filmic curve a frame is toned by where no cycle of an install states one.
// ponytail: GTA V's own seven numbers, not read from this game; an install's tuning values
// replace them wherever a GTA VI model is lit by its cycles.
const UNSTATED_CURVE: Filmic = Filmic([0.22, 0.3, 0.1, 0.2, 0.01, 0.3, 4.0]);

fn put(bytes: &mut [u8], at: usize, floats: &[f32]) {
    for (i, float) in floats.iter().enumerate() {
        bytes[at + 4 * i..at + 4 * i + 4].copy_from_slice(&float.to_le_bytes());
    }
}

/// The meter's constants for a frame of `size` toned by `tone`: the whole frame is metered,
/// and the two shares left out are written again each frame for its surfaces alone
/// ([`Covered`]).
// The contrast's rows (+0x54 to +0x74) feed the stage that exposes parts of a frame apart,
// which no step here runs: noughts. So is the amount of the frame without its surfaces'
// colours (+0x78).
fn meter_constants(tone: Option<&Tone>, size: (u32, u32)) -> [u8; METER_BYTES] {
    let mut bytes = [0; METER_BYTES];
    put(&mut bytes, 0x20, &[0.0, 0.0, 1.0, 1.0]);
    put(&mut bytes, 0x38, &[size.0 as f32, size.1 as f32]);
    let (highs, lows) = tone.map_or((0.0, 0.0), |tone| (tone.highlights, tone.lowlights));
    put(&mut bytes, 0x40, &[highs, lows, FLOOR]);
    bytes
}

/// The constants of a range step that reads a level of `size`: the whole of it is taken.
// A viewer keeps no frame before this one: the two rates the last step moves its kept texels
// by (+0xC8, +0xCC) are one, with which it takes the frame's own and reads none before. The
// five numbers after them weigh the frame's thirds into two texels no step here reads: noughts.
fn range_constants(size: (u32, u32)) -> [u8; METER_BYTES] {
    let mut bytes = [0; METER_BYTES];
    put(&mut bytes, 0x20, &[0.0, 0.0, 1.0, 1.0]);
    put(&mut bytes, 0x38, &[size.0 as f32, size.1 as f32]);
    put(&mut bytes, 0xC8, &[1.0, 1.0]);
    bytes
}

/// The sizes of the levels the range steps write for a frame of `size`, each a sixteenth of
/// the one before, down to the first one group takes whole.
fn range_levels(size: (u32, u32)) -> Vec<(u32, u32)> {
    let smaller = |(w, h): (u32, u32)| {
        (
            w.div_ceil(RANGE_GROUP).max(1),
            h.div_ceil(RANGE_GROUP).max(1),
        )
    };
    let mut levels = vec![smaller(size)];
    while levels.last().is_some_and(|(w, h)| *w.max(h) > RANGE_GROUP) {
        levels.push(smaller(levels[levels.len() - 1]));
    }
    levels
}

/// The constants of the exposure's and the tone's programs for a frame toned by `tone`.
// A viewer keeps no frame before this one: the step a frame's stops move by is stated nought
// and its threshold one, with which the program takes the frame's own stops at once. A frame
// metered by a key luminance is compensated by a fixed nought and not by the cycle's curve,
// which is not read here.
fn tone_constants(tone: Option<&Tone>) -> [u8; TONE_BYTES] {
    let mut bytes = [0; TONE_BYTES];
    // Where no cycle states a tone, the frame is exposed by no stop: metered by a key, then
    // held to nought.
    let (curves, blend, key, stops) = match tone {
        Some(tone) => (
            tone.curve,
            tone.blend,
            tone.key,
            [tone.least, tone.most, tone.added],
        ),
        None => (
            [Curve {
                scale: 0.0,
                vertical: 0.0,
                horizontal: 0.0,
                bending: 0.0,
            }; 2],
            0.0,
            Some(1.0),
            [0.0; 3],
        ),
    };
    let [first, second] = curves;
    let rows = [
        [first.scale, second.scale, first.vertical, second.vertical],
        [
            first.horizontal,
            second.horizontal,
            first.bending,
            second.bending,
        ],
    ];
    put(&mut bytes, 0x360, &rows[0]);
    put(&mut bytes, 0x370, &rows[1]);
    put(&mut bytes, 0x380, &[blend]);
    // The time a frame takes as a scale, the least and the most step, the step's scale and
    // the threshold under which a frame takes its stops at once.
    put(&mut bytes, 0x3A4, &[1.0, 0.0, 0.0, 1.0, 1.0]);
    put(&mut bytes, 0x400, &[key.unwrap_or(0.0)]);
    let flags = [u32::from(key.is_some()), 1];
    bytes[0x410..0x414].copy_from_slice(&flags[0].to_le_bytes());
    bytes[0x40C..0x410].copy_from_slice(&flags[1].to_le_bytes());
    put(&mut bytes, 0x420, &stops);
    let (bright, dark) = tone.map_or((UNSTATED_CURVE, UNSTATED_CURVE), |t| (t.bright, t.dark));
    put(&mut bytes, 0x4A0, &bright.0);
    put(&mut bytes, 0x4C0, &dark.0);
    // How far from the bright curve to the dark one an exposure stands: a scale and an offset.
    let (bright_at, dark_at) = tone.map_or((0.0, 0.0), |tone| (tone.bright_at, tone.dark_at));
    let apart = match dark_at - bright_at {
        0.0 => 1.0,
        apart => apart,
    };
    put(&mut bytes, 0x4E0, &[1.0 / apart, -bright_at / apart]);
    bytes
}

/// The constants that place a pass's triangle: the corners as they are given, and each
/// corner's place in the frame from nought to one, down from the top.
fn placed_constants() -> [u8; PLACED_BYTES] {
    let mut bytes = [0; PLACED_BYTES];
    put(&mut bytes, 0x00, &[1.0, 1.0, 0.0, 0.0]);
    put(&mut bytes, 0x10, &[0.5, -0.5, 0.5, 0.5]);
    put(&mut bytes, 0x20, &[1.0, 1.0]);
    bytes
}

/// The corners of a triangle that covers the frame, in the clip space.
const CORNERS: [f32; 6] = [-1.0, -1.0, 3.0, -1.0, -1.0, 3.0];

/// The steps as the binder fed them: the three compute programs of the range (the first reads
/// the lit frame, the second a level, the last a level one group takes whole), the two of the
/// meter, and the passes that expose and tone; and the compute programs that take each
/// pixel's occlusion and resolve the sun's shadow into its mask, which run before the frame
/// is lit.
#[derive(Debug, Clone)]
pub struct FrameToneStages {
    pub cones: FrameComputeStages,
    pub cascades: FrameComputeStages,
    pub range: [FrameComputeStages; 3],
    pub bins: FrameComputeStages,
    pub means: FrameComputeStages,
    pub exposure: FrameDrawStages,
    pub tone: FrameDrawStages,
}

/// The steps built for a device.
pub struct FrameTone {
    pub(super) cones: FrameCompute,
    pub(super) cascades: FrameCompute,
    range: [FrameCompute; 3],
    bins: FrameCompute,
    means: FrameCompute,
    exposure: FrameDraw,
    tone: FrameDraw,
    covered: CoveredPipelines,
    pub(super) shadow_copies: ShadowCopyPipelines,
    around: Mutex<Option<(wgpu::BindGroupLayout, wgpu::RenderPipeline)>>,
    cones_copies: Mutex<Option<(wgpu::BindGroupLayout, wgpu::RenderPipeline)>>,
}

impl FrameTone {
    /// The steps of `stages` built for `device`; `Err` says why one is not, the device's own
    /// refusal among them.
    pub fn build(
        device: &wgpu::Device,
        stages: &FrameToneStages,
    ) -> Result<Self, super::MeshletError> {
        checked(device, &|| {
            let [first, down, last] = &stages.range;
            Ok(Self {
                cones: FrameCompute::build(device, &stages.cones)?,
                cascades: FrameCompute::build(device, &stages.cascades)?,
                range: [
                    FrameCompute::build(device, first)?,
                    FrameCompute::build(device, down)?,
                    FrameCompute::build(device, last)?,
                ],
                bins: FrameCompute::build(device, &stages.bins)?,
                means: FrameCompute::build(device, &stages.means)?,
                exposure: FrameDraw::build(device, &stages.exposure, LIT)?,
                tone: FrameDraw::build(device, &stages.tone, LIT)?,
                covered: CoveredPipelines::new(device),
                shadow_copies: ShadowCopyPipelines::new(device),
                around: Mutex::new(None),
                cones_copies: Mutex::new(None),
            })
        })
    }

    pub(super) fn around_pipeline(
        &self,
        device: &wgpu::Device,
        resolve: &wgpu::BindGroupLayout,
    ) -> wgpu::RenderPipeline {
        let mut guard = self.around.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((held, pipeline)) = guard.as_ref() {
            if held == resolve {
                return pipeline.clone();
            }
        }
        let pipeline = super::frame_around::build_pipeline(device, resolve);
        *guard = Some((resolve.clone(), pipeline.clone()));
        pipeline
    }

    pub(super) fn cones_copies_pipeline(
        &self,
        device: &wgpu::Device,
        resolve: &wgpu::BindGroupLayout,
    ) -> wgpu::RenderPipeline {
        let mut guard = self
            .cones_copies
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some((held, pipeline)) = guard.as_ref() {
            if held == resolve {
                return pipeline.clone();
            }
        }
        let pipeline = super::frame_cones::build_copies(device, resolve);
        *guard = Some((resolve.clone(), pipeline.clone()));
        pipeline
    }
}

/// The steps bound to a scene's lit frame, with what the frame keeps for them.
pub(super) struct Toned {
    steps: Arc<FrameTone>,
    /// The range's steps in turn: which of the three programs, its groups, and the groups of
    /// threads it runs over.
    range: Vec<(usize, StepGroups, (u32, u32))>,
    /// The groups of the bins', the means', the exposure's and the tone's step.
    groups: [StepGroups; 4],
    bins: wgpu::Buffer,
    /// The texel the frame's stops are written to, and the frame toned.
    stops: wgpu::TextureView,
    toned: wgpu::TextureView,
    corners: wgpu::Buffer,
    meter_constants: wgpu::Buffer,
    tone_constants: wgpu::Buffer,
    /// The scale the tone's program multiplies the frame's light by: the editor's exposure.
    scale: wgpu::Buffer,
    /// States the shares the meter leaves out so that it takes the frame's surfaces alone.
    covered: Covered,
    size: (u32, u32),
    _made: Made,
}

impl Toned {
    /// `steps` bound to read `lit`, a frame of `size` drawn with `depth`, and to write `toned`.
    pub(super) fn bind(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        steps: &Arc<FrameTone>,
        (lit, toned, depth): (&wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView),
        size: (u32, u32),
    ) -> Result<Self, super::MeshletError> {
        let written = wgpu::BufferUsages::COPY_DST;
        let constants = |label, bytes: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytes,
                usage: wgpu::BufferUsages::UNIFORM | written,
            })
        };
        // A buffer a step writes: its header, then `elements` dwords of noughts.
        let stored = |label, elements: u64| {
            let mut words = HEADER.to_vec();
            words.resize(HEADER.len() + elements as usize, 0);
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::cast_slice(&words),
                usage: wgpu::BufferUsages::STORAGE | written,
            })
        };
        let halves = |floats: [f32; 4]| -> Vec<u8> {
            let half = |float: f32| or_io::half::f32_to_half(float).to_le_bytes();
            floats.into_iter().flat_map(half).collect()
        };
        let one = |bytes: &[u8]| texel(device, queue, LIT, wgpu::TextureDimension::D2, bytes);
        let before = one(&halves([0.0; 4]));
        let means = render_target(
            device,
            "frame-tone-means",
            (1, 1),
            LIT,
            wgpu::TextureUsages::STORAGE_BINDING,
        );
        let stops = render_target(
            device,
            "frame-tone-stops",
            (1, 1),
            LIT,
            wgpu::TextureUsages::empty(),
        );
        // The editor's count writes two of the meter's constants on the device.
        let meter_constants = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame-tone-meter"),
            size: METER_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::STORAGE | written,
            mapped_at_creation: false,
        });
        let covered = Covered::new_with(device, &steps.covered, depth, lit, &meter_constants, size);
        let tone_constants = constants("frame-tone", &[0; TONE_BYTES]);
        let placed = constants("frame-tone-placed", &placed_constants());
        let unscaled = constants("frame-tone-unscaled", bytemuck::bytes_of(&[1.0f32; 4]));
        let scale = constants("frame-tone-scale", bytemuck::bytes_of(&[1.0f32; 4]));
        let (bins, contrast, curve) = (
            stored("frame-tone-bins", BIN_COUNT),
            stored("frame-tone-contrast", 16),
            stored("frame-tone-curve", 60),
        );
        let view = |view: &wgpu::TextureView| Some(Feed::Held(Held::View(view.clone())));
        let buffer = |buffer: &wgpu::Buffer| Some(Feed::Held(Held::Buffer(buffer.clone())));
        let mut made = Made::clamped(device);
        // The range: the first step takes the lit frame to a level, a step each further level,
        // and the last the level one group takes whole to the row the meter reads the first
        // texel of. A level is three textures: the thirds down, the thirds across, and the
        // least, the greatest and the mean.
        let level = |label, size| {
            render_target(
                device,
                label,
                size,
                LIT,
                wgpu::TextureUsages::STORAGE_BINDING,
            )
        };
        let levels: Vec<((u32, u32), [wgpu::TextureView; 3])> = (range_levels(size).into_iter())
            .map(|size| {
                let of = |label| level(label, size);
                let textures = [
                    of("frame-range-down"),
                    of("frame-range-across"),
                    of("frame-range"),
                ];
                (size, textures)
            })
            .collect();
        let range = level("frame-range-row", (RANGE_TEXELS, 1));
        let mut ranged = Vec::new();
        for step in 0..=levels.len() {
            // What the step reads, with its size, and what it writes.
            let read = step.checked_sub(1).map(|at| &levels[at]);
            let written = levels.get(step);
            let constants = match read {
                None => meter_constants.clone(),
                Some((size, _)) => constants("frame-range", &range_constants(*size)),
            };
            let kept = |frame: FrameFeed| match (frame, read, written) {
                (FrameFeed::Kept(METER_CONSTANTS), ..) => buffer(&constants),
                (FrameFeed::Kept(FRAME_SCALE), ..) => buffer(&unscaled),
                (FrameFeed::Kept(METERED), None, _) => view(lit),
                (FrameFeed::Kept(METERED), Some((_, [_, _, least])), _) => view(least),
                (FrameFeed::Kept(RANGE_DOWN_READ), Some((_, [down, _, _])), _) => view(down),
                (FrameFeed::Kept(RANGE_ACROSS_READ), Some((_, [_, across, _])), _) => view(across),
                (FrameFeed::Kept(RANGE_DOWN), _, Some((_, [down, _, _]))) => view(down),
                (FrameFeed::Kept(RANGE_ACROSS), _, Some((_, [_, across, _]))) => view(across),
                (FrameFeed::Kept(RANGE), _, Some((_, [_, _, least]))) => view(least),
                (FrameFeed::Kept(RANGE), _, None) => view(&range),
                _ => None,
            };
            let (program, count) = match (read, written) {
                (None, Some((size, _))) => (0, *size),
                (Some(_), Some((size, _))) => (1, *size),
                (_, None) => (2, (1, 1)),
            };
            let groups = steps.range[program].bind(device, queue, &kept, &mut made)?;
            ranged.push((program, groups, count));
        }
        // What the frame keeps under a name; the texel of the stops is the frame before's to
        // the step that writes this frame's, and the scale is the editor's to the tone alone.
        let kept = |frame: FrameFeed, tones: bool| match frame {
            FrameFeed::Kept(METERED | TONED) => view(lit),
            FrameFeed::Kept(LEAST_AND_GREATEST) => view(&range),
            FrameFeed::Kept(MEANS | MEANS_READ) => view(&means),
            FrameFeed::Kept(STOPS) if tones => view(&stops),
            FrameFeed::Kept(STOPS) => view(&before),
            FrameFeed::Kept(METER_CONSTANTS) => buffer(&meter_constants),
            FrameFeed::Kept(TONE_CONSTANTS) => buffer(&tone_constants),
            FrameFeed::Kept(PLACED) => buffer(&placed),
            FrameFeed::Kept(FRAME_SCALE) if tones => buffer(&scale),
            FrameFeed::Kept(FRAME_SCALE) => buffer(&unscaled),
            FrameFeed::Kept(BINS) => buffer(&bins),
            FrameFeed::Kept(CONTRAST) => buffer(&contrast),
            FrameFeed::Kept(CURVE_LEFT) => buffer(&curve),
            _ => None,
        };
        let (before_tone, at_tone) = (|f| kept(f, false), |f| kept(f, true));
        let groups = [
            steps.bins.bind(device, queue, &before_tone, &mut made)?,
            steps.means.bind(device, queue, &before_tone, &mut made)?,
            (steps.exposure).bind(device, queue, &before_tone, &mut made)?,
            steps.tone.bind(device, queue, &at_tone, &mut made)?,
        ];
        let corners = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("frame-tone-corners"),
            contents: bytemuck::cast_slice(&CORNERS),
            usage: wgpu::BufferUsages::VERTEX,
        });
        Ok(Self {
            steps: Arc::clone(steps),
            range: ranged,
            groups,
            bins,
            stops,
            toned: toned.clone(),
            corners,
            meter_constants,
            tone_constants,
            scale,
            covered,
            size,
            _made: made,
        })
    }

    /// Write what `sky` states of the metering and the tone into the steps' constants.
    pub(super) fn write(&self, queue: &wgpu::Queue, sky: &Sky) {
        let tone = sky.tone.as_ref();
        queue.write_buffer(&self.meter_constants, 0, &meter_constants(tone, self.size));
        queue.write_buffer(&self.tone_constants, 0, &tone_constants(tone));
        queue.write_buffer(&self.scale, 0, bytemuck::bytes_of(&[sky.exposure; 4]));
        let (highs, lows) = tone.map_or((0.0, 0.0), |tone| (tone.highlights, tone.lowlights));
        self.covered.write(queue, highs, lows);
    }

    /// Meter, expose and tone the lit frame, a pass a step: how many passes that is, and how
    /// many groups were bound.
    pub(super) fn record(&self, encoder: &mut wgpu::CommandEncoder) -> (u32, u32) {
        self.covered.record(encoder);
        for (program, groups, (across, down)) in &self.range {
            self.steps.range[*program].dispatch(encoder, groups, [*across, *down, 1]);
        }
        // The bins count from nought each frame; their header stays.
        encoder.clear_buffer(&self.bins, std::mem::size_of_val(&HEADER) as u64, None);
        let [bins, means, exposure, tone] = &self.groups;
        // A group of the bins' program takes sixteen columns of the frame, top to bottom.
        let columns = self.size.0.div_ceil(16);
        self.steps.bins.dispatch(encoder, bins, [columns, 1, 1]);
        self.steps.means.dispatch(encoder, means, [1, 1, 1]);
        (self.steps.exposure).draw(encoder, exposure, &self.stops, &self.corners);
        (self.steps.tone).draw(encoder, tone, &self.toned, &self.corners);
        // The count's one group, then the steps'.
        let range = self.range.iter().map(|(_, groups, _)| groups.len() as u32);
        let rest = self.groups.iter().map(|groups| groups.len() as u32);
        let passes = 5 + self.range.len() as u32;
        (passes, 1 + range.sum::<u32>() + rest.sum::<u32>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn float(bytes: &[u8], at: usize) -> f32 {
        f32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
    }

    fn tone() -> Tone {
        let curve = |from: f32| Curve {
            scale: from,
            vertical: from + 1.0,
            horizontal: from + 2.0,
            bending: from + 3.0,
        };
        Tone {
            roughness_mod: 0.0,
            disc: 0.0,
            lowlights: 0.3,
            highlights: 0.2,
            curve: [curve(10.0), curve(20.0)],
            blend: 0.25,
            key: None,
            least: -11.0,
            most: 32.0,
            added: 0.5,
            bright: Filmic([1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]),
            dark: Filmic([11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0]),
            bright_at: -5.0,
            dark_at: -2.5,
            cones: Cones::UNSTATED,
            shadow: Cascades::UNSTATED,
        }
    }

    #[test]
    fn the_meter_s_constants_state_the_whole_frame_its_size_and_the_shares_left_out() {
        let bytes = meter_constants(Some(&tone()), (384, 256));
        let rectangle: Vec<f32> = (0..4).map(|i| float(&bytes, 0x20 + 4 * i)).collect();
        assert_eq!(rectangle, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!((float(&bytes, 0x38), float(&bytes, 0x3C)), (384.0, 256.0));
        // The brightest's share comes first, then the darkest's and the floor.
        assert_eq!((float(&bytes, 0x40), float(&bytes, 0x44)), (0.2, 0.3));
        assert_eq!(float(&bytes, 0x48), FLOOR);
        assert_eq!(float(&bytes, 0x78), 0.0);
    }

    #[test]
    fn the_tone_s_constants_hold_each_number_where_the_programs_read_it() {
        let bytes = tone_constants(Some(&tone()));
        // The two curves, a number of each side by side.
        let curves: Vec<f32> = (0..8).map(|i| float(&bytes, 0x360 + 4 * i)).collect();
        assert_eq!(curves, [10.0, 20.0, 11.0, 21.0, 12.0, 22.0, 13.0, 23.0]);
        assert_eq!(float(&bytes, 0x380), 0.25);
        // By the curves, with a fixed compensation should a key ever meter.
        assert_eq!(bytes[0x410..0x414], [0; 4]);
        assert_eq!(bytes[0x40C..0x410], 1u32.to_le_bytes());
        let stops: Vec<f32> = (0..3).map(|i| float(&bytes, 0x420 + 4 * i)).collect();
        assert_eq!(stops, [-11.0, 32.0, 0.5]);
        assert_eq!(float(&bytes, 0x4A0), 1.0);
        assert_eq!(float(&bytes, 0x4B8), 7.0);
        assert_eq!(float(&bytes, 0x4C0), 11.0);
        assert_eq!(float(&bytes, 0x4D8), 17.0);
        // One over the two exposures' distance, and the bright one's place by it.
        assert_eq!((float(&bytes, 0x4E0), float(&bytes, 0x4E4)), (0.4, 2.0));
        // No step: a frame takes its own stops, whatever the frame before held.
        assert_eq!((float(&bytes, 0x3A8), float(&bytes, 0x3AC)), (0.0, 0.0));
        assert_eq!(float(&bytes, 0x3B4), 1.0);
    }

    #[test]
    fn a_frame_no_cycle_tones_is_metered_by_a_key_and_held_to_no_stop() {
        let bytes = tone_constants(None);
        assert_eq!(bytes[0x410..0x414], 1u32.to_le_bytes());
        assert_eq!(float(&bytes, 0x400), 1.0);
        assert_eq!((float(&bytes, 0x420), float(&bytes, 0x424)), (0.0, 0.0));
        assert_eq!(float(&bytes, 0x4A0), UNSTATED_CURVE.0[0]);
        assert_eq!(float(&bytes, 0x4C0), UNSTATED_CURVE.0[0]);
        assert_eq!(float(&bytes, 0x4E0), 1.0);
    }

    #[test]
    fn a_buffer_a_step_writes_is_headed_by_its_element_size() {
        assert_eq!(HEADER[0], 4);
        assert_eq!(std::mem::size_of_val(&HEADER), 16);
    }

    #[test]
    fn a_frame_s_range_is_taken_by_levels_down_to_one_a_group_takes_whole() {
        // A sixteenth each time, rounded up, until neither side is past a group's.
        assert_eq!(range_levels((1536, 1536)), [(96, 96), (6, 6)]);
        assert_eq!(range_levels((256, 100)), [(16, 7)]);
        assert_eq!(range_levels((1, 1)), [(1, 1)]);
        assert_eq!(range_levels((4097, 16)), [(257, 1), (17, 1), (2, 1)]);
        // A level's step takes the whole of what it reads, and keeps nothing of a frame before.
        let bytes = range_constants((96, 6));
        let rectangle: Vec<f32> = (0..4).map(|i| float(&bytes, 0x20 + 4 * i)).collect();
        assert_eq!(rectangle, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!((float(&bytes, 0x38), float(&bytes, 0x3C)), (96.0, 6.0));
        assert_eq!((float(&bytes, 0xC8), float(&bytes, 0xCC)), (1.0, 1.0));
    }
}
