//! The exposure of a lit frame measured by the game's own passes: the frame taken down to one texel of its average luminance, and the exposure worked out from it and from the last frame's by the pass the game runs for it.
//!
//! ⚠ Host code: it sizes the targets as the game does, orders the passes and fills their registers. The luminance, the curve from it to an exposure and the steps one frame takes towards it are the game's programs'.

use std::collections::BTreeMap;
use std::sync::Mutex;

use crate::game_shaders::bindings::{Requirement, Resource};
use crate::game_shaders::deferred::{Inputs, DEPTH_STENCIL_FORMAT, HDR_FORMAT};
use crate::game_shaders::engine::EngineConstants;
use crate::game_shaders::pack::GamePack;
use crate::game_shaders::pipeline::{DrawState, Target};
use crate::game_shaders::samplers::{linear, point};
use crate::game_shaders::screen::{unit_quad, ScreenError, ScreenPass, ScreenPassDesc, Space};
use crate::game_shaders::stand_in::Provided;
use crate::game_shaders::targets::render_target;
use crate::recorder::Noted as _;

const EFFECT: &str = "postfx";
const TECHNIQUE: &str = "PostFx";
/// The passes of the technique, by what each does: four that turn a target into the mean of blocks of its texels, the first of them taking the luminance of a colour as it does; one that keeps the brightest of four texels; a plain copy; and the two that work an exposure out, from the last frame's and from nothing.
const CONVERSION: usize = 0;
const MEAN_4X3: usize = 1;
const MEAN_5X5: usize = 3;
const MEAN_2X2: usize = 4;
const MEAN_3X3: usize = 5;
const BRIGHTEST: usize = 7;
const COPY: usize = 66;
const EXPOSURE: usize = 104;
const EXPOSURE_ANEW: usize = 105;

/// The label of the passes a frame is measured by.
pub const PASS: &str = "viewport-exposure-pass";

/// The format of a target of the luminance, and of the texel an exposure is kept in: what scales the light, the stops, the stops it is heading for, and the luminance they were worked out from.
const LUMINANCE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
pub const EXPOSURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// The targets the luminance is taken down through for a frame `height` texels high, each with the pass that fills it, the last of one texel: the game holds a chain for each of three heights, and takes the last of them for any other.
pub fn chain(height: u32) -> Vec<((u32, u32), usize)> {
    match height {
        1080 => vec![
            ((120, 90), CONVERSION),
            ((30, 30), MEAN_4X3),
            ((10, 10), MEAN_3X3),
            ((5, 5), MEAN_2X2),
            ((1, 1), MEAN_5X5),
        ],
        900 => vec![
            ((100, 75), CONVERSION),
            ((25, 25), MEAN_4X3),
            ((5, 5), MEAN_5X5),
            ((1, 1), MEAN_5X5),
        ],
        _ => vec![
            ((80, 60), CONVERSION),
            ((20, 20), MEAN_4X3),
            ((10, 10), MEAN_2X2),
            ((5, 5), MEAN_2X2),
            ((1, 1), MEAN_5X5),
        ],
    }
}

/// The targets between a quarter of a frame of `frame` texels and the first of [`chain`], which is `first` texels: each a quarter of the one before on a side, and no smaller than four by three texels of the first for each of its own, until the next would be.
pub fn between(frame: (u32, u32), first: (u32, u32)) -> Vec<(u32, u32)> {
    let (mut width, mut height) = (frame.0 / 4, frame.1 / 4);
    let mut sizes = Vec::new();
    while width / 4 > first.0 || height / 4 > first.1 {
        width /= 4;
        height /= 4;
        sizes.push(((first.0 * 4).max(width), (first.1 * 3).max(height)));
    }
    sizes
}

/// What the game works an exposure out by: the curve from a luminance to the stops that suit it, what the moment adds and holds it between, and how fast one frame follows the last.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metering {
    /// The stops for a luminance are `scale * luminance.powf(power) + offset`.
    pub curve_scale: f32,
    pub curve_power: f32,
    pub curve_offset: f32,
    /// What the moment adds, and the least and the most stops it allows.
    pub tweak: f32,
    pub least: f32,
    pub most: f32,
    /// What the difference from the last frame's stops is multiplied by, the most and the least a step is, and the difference under which none is taken.
    pub step_mult: f32,
    pub max_step: f32,
    pub min_step: f32,
    pub threshold: f32,
}

impl Default for Metering {
    /// What the game holds where neither the visual settings nor a moment say anything.
    fn default() -> Self {
        Self {
            curve_scale: -106.689_07,
            curve_power: 4.189_701_5e-3,
            curve_offset: 104.603_64,
            tweak: 0.0,
            least: -2.3,
            most: 2.0,
            step_mult: 9.0,
            max_step: 15.0,
            min_step: 0.15,
            threshold: 0.0,
        }
    }
}

impl Metering {
    /// The four registers the exposure pass reads, for a frame `step` seconds after the last.
    // ⚠ The game hands the pass the mean of the last thirty frames' steps; this is the one frame's.
    pub fn registers(&self, step: f32) -> [(&'static str, Vec<f32>); 4] {
        let curve = vec![
            self.curve_scale,
            self.curve_power,
            self.curve_offset,
            self.tweak,
        ];
        [
            ("ExposureParams0", curve),
            // No camera pushes the exposure.
            ("ExposureParams1", vec![self.least, self.most, 0.0, step]),
            ("ExposureParams2", vec![0.0, 0.0, step, self.step_mult]),
            (
                "ExposureParams3",
                vec![self.max_step, self.threshold, self.min_step, 0.0],
            ),
        ]
    }

    /// The stops the curve gives a frame of the average luminance `luminance`: what a frame settles at.
    pub fn target(&self, luminance: f32) -> f32 {
        let stated = self.curve_scale * luminance.powf(self.curve_power) + self.curve_offset;
        (stated + self.tweak).clamp(self.least, self.most)
    }
}

/// A target of the chain: the lit frame, a half and a quarter of it, one of the targets between, one of the luminance, the exposure being worked out, and the one kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Frame,
    Half,
    Quarter,
    Between(usize),
    Luminance(usize),
    Scratch,
}

struct Step {
    pass: usize,
    from: Slot,
    to: Slot,
    screen: ScreenPass,
}

struct Targets {
    frame: (u32, u32),
    half: wgpu::TextureView,
    quarter: wgpu::TextureView,
    between: Vec<wgpu::TextureView>,
    luminance: Vec<wgpu::TextureView>,
}

impl Targets {
    fn new(device: &wgpu::Device, frame: (u32, u32)) -> Self {
        let none = wgpu::TextureUsages::empty();
        let hdr = |size| render_target(device, "exposure-frame", size, HDR_FORMAT, none);
        let first = chain(frame.1)[0].0;
        Self {
            frame,
            half: hdr((frame.0 / 2, frame.1 / 2)),
            quarter: hdr((frame.0 / 4, frame.1 / 4)),
            between: between(frame, first).into_iter().map(hdr).collect(),
            luminance: (chain(frame.1).into_iter())
                .map(|(size, _)| {
                    render_target(device, "exposure-luminance", size, LUMINANCE_FORMAT, none)
                })
                .collect(),
        }
    }

    fn size(&self, slot: Slot) -> (u32, u32) {
        let of = |view: &wgpu::TextureView| (view.texture().width(), view.texture().height());
        match slot {
            Slot::Frame => self.frame,
            Slot::Half => of(&self.half),
            Slot::Quarter => of(&self.quarter),
            Slot::Between(at) => of(&self.between[at]),
            Slot::Luminance(at) => of(&self.luminance[at]),
            Slot::Scratch => (1, 1),
        }
    }
}

/// The steps from the lit frame of `frame` texels to the texel of its luminance: a copy at half its size, the brightest of each four of that, the same again through each target between, and the means down the chain.
fn plan(frame: (u32, u32)) -> Vec<(usize, Slot, Slot)> {
    let mut steps = vec![
        (COPY, Slot::Frame, Slot::Half),
        (BRIGHTEST, Slot::Half, Slot::Quarter),
    ];
    let mut from = Slot::Quarter;
    let down = chain(frame.1);
    for at in 0..between(frame, down[0].0).len() {
        steps.push((BRIGHTEST, from, Slot::Between(at)));
        from = Slot::Between(at);
    }
    for (at, (_, pass)) in down.into_iter().enumerate() {
        steps.push((pass, from, Slot::Luminance(at)));
        from = Slot::Luminance(at);
    }
    steps
}

/// The exposure of a frame, measured by the game's passes.
pub struct Meter {
    /// Each pass of the chain built once, which a step binds anew for the targets it reads and writes.
    bases: Vec<(usize, ScreenPass)>,
    steps: Vec<Step>,
    /// The pass that works the exposure out from the last frame's, and the one that takes it from the luminance alone.
    following: ScreenPass,
    anew: ScreenPass,
    targets: Targets,
    scratch: wgpu::TextureView,
    kept: wgpu::Texture,
    kept_view: wgpu::TextureView,
    /// The clock of the last frame measured; none before the first, and after the targets were made again.
    last: Mutex<Option<f32>>,
}

impl Meter {
    /// The passes, over the lit frame `inputs` hold.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pack: &GamePack,
        inputs: &Inputs<'_>,
    ) -> Result<Self, ScreenError> {
        let targets = Targets::new(device, inputs.gbuffer.size());
        let copied = wgpu::TextureUsages::COPY_SRC;
        let scratch = render_target(device, "exposure-scratch", (1, 1), EXPOSURE_FORMAT, copied);
        let kept = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("exposure-kept"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: EXPOSURE_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let kept_view = kept.create_view(&Default::default());
        let build = |pass: usize, format| {
            let target = Target {
                colour: format,
                depth: DEPTH_STENCIL_FORMAT,
                depth_compare: wgpu::CompareFunction::Always,
                blend: None,
                colour_attachments: Some(1),
            };
            let unbound = &mut |_: &str, _: &Requirement| None;
            ScreenPass::new(
                device,
                queue,
                pack,
                &ScreenPassDesc {
                    effect: EFFECT,
                    technique: TECHNIQUE,
                    pass,
                    target,
                    draw: DrawState::default(),
                    space: Space::Unit,
                },
                unbound,
            )
        };
        let mut bases = Vec::new();
        for pass in [COPY, BRIGHTEST] {
            bases.push((pass, build(pass, HDR_FORMAT)?));
        }
        for pass in [CONVERSION, MEAN_4X3, MEAN_5X5, MEAN_2X2, MEAN_3X3] {
            bases.push((pass, build(pass, LUMINANCE_FORMAT)?));
        }
        let mut meter = Self {
            following: build(EXPOSURE, EXPOSURE_FORMAT)?,
            anew: build(EXPOSURE_ANEW, EXPOSURE_FORMAT)?,
            bases,
            steps: Vec::new(),
            targets,
            scratch,
            kept,
            kept_view,
            last: Mutex::new(None),
        };
        meter.lay(device, queue, inputs);
        Ok(meter)
    }

    /// Bind each step of the chain to the targets it reads, for the frame `inputs` hold.
    fn lay(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, inputs: &Inputs<'_>) {
        let (targets, scratch, kept) = (&self.targets, &self.scratch, &self.kept_view);
        let mut steps = Vec::new();
        for (pass, from, to) in plan(targets.frame) {
            let Some((_, base)) = self.bases.iter().find(|(built, _)| *built == pass) else {
                continue;
            };
            let source = view_of(targets, scratch, from, inputs.hdr);
            let screen = base.forked(device, queue, &mut |name, requirement| {
                provide(device, source, kept, name, requirement)
            });
            steps.push(Step {
                pass,
                from,
                to,
                screen,
            });
        }
        self.steps = steps;
        let measured = targets.luminance.last().unwrap_or(scratch);
        for last in [&mut self.following, &mut self.anew] {
            last.bind(device, queue, &mut |name, requirement| {
                provide(device, measured, kept, name, requirement)
            });
        }
    }

    /// Read `inputs` anew, for targets of another size: the chain is the one the game holds for the new height, and the next frame's exposure is worked out anew.
    pub fn bind(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, inputs: &Inputs<'_>) {
        self.targets = Targets::new(device, inputs.gbuffer.size());
        *self.last.lock().unwrap_or_else(|held| held.into_inner()) = None;
        self.lay(device, queue, inputs);
    }

    /// The texel the exposure of the last frame measured is kept in.
    pub fn kept(&self) -> &wgpu::Texture {
        &self.kept
    }

    /// The textures the chain keeps, for the bytes they hold.
    pub fn textures(&self) -> impl Iterator<Item = &wgpu::Texture> {
        let targets = &self.targets;
        let views = [&targets.half, &targets.quarter].into_iter();
        let views = views.chain(&targets.between).chain(&targets.luminance);
        views.map(wgpu::TextureView::texture)
    }

    /// Write the constants of this frame, drawn at `seconds` of the game's clock; whether the exposure follows the last frame's, which it does where the clock moved on since that frame was measured.
    pub fn write(
        &self,
        queue: &wgpu::Queue,
        engine: &EngineConstants,
        metering: &Metering,
        seconds: f32,
    ) -> bool {
        let mut values: BTreeMap<&'static str, Vec<f32>> = engine.values();
        values.extend(unit_quad());
        for step in &self.steps {
            let (from, to) = (self.targets.size(step.from), self.targets.size(step.to));
            let mut values = values.clone();
            values.extend(sizes_of(from, to));
            step.screen.write(queue, &values);
        }
        let mut last = self.last.lock().unwrap_or_else(|held| held.into_inner());
        let step = last.map(|then| seconds - then).filter(|step| *step > 0.0);
        *last = Some(seconds);
        values.extend(metering.registers(step.unwrap_or(0.0)));
        self.following.write(queue, &values);
        self.anew.write(queue, &values);
        step.is_some()
    }

    /// Measure the lit frame `hdr`: take it down to the texel of its luminance and work the exposure out, following the last frame's where `following` says so, then keep it and copy it into each of `to`, the texels the passes after read it from.
    pub fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        hdr: &wgpu::TextureView,
        following: bool,
        to: &[&wgpu::Texture],
    ) {
        let last = match following {
            true => &self.following,
            false => &self.anew,
        };
        let steps = self.steps.iter().map(|step| (&step.screen, step.to));
        for (screen, to) in steps.chain([(last, Slot::Scratch)]) {
            let mut pass = encoder.noted_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(PASS),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: view_of(&self.targets, &self.scratch, to, hdr),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            screen.record(&mut pass);
        }
        let texel = wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        };
        for kept in [&self.kept].into_iter().chain(to.iter().copied()) {
            let from = self.scratch.texture().as_image_copy();
            encoder.copy_texture_to_texture(from, kept.as_image_copy(), texel);
        }
    }

    /// How many passes a frame is measured by.
    pub fn passes(&self) -> usize {
        self.steps.len() + 1
    }

    /// The passes of the chain, in order, for a record of what a frame ran.
    pub fn plan(&self) -> Vec<usize> {
        self.steps.iter().map(|step| step.pass).collect()
    }
}

/// The two registers a step from a target of `from` texels to one of `to` reads: one over the size of what it reads, and that with one over the size of what it writes.
fn sizes_of(from: (u32, u32), to: (u32, u32)) -> [(&'static str, Vec<f32>); 2] {
    let one_over = |(width, height): (u32, u32)| [1.0 / width as f32, 1.0 / height as f32];
    let ([across, down], [to_across, to_down]) = (one_over(from), one_over(to));
    [
        ("TexelSize", vec![across, down, 0.0, 0.0]),
        (
            "LuminanceDownsampleOOSrcDstSize",
            vec![across, down, to_across, to_down],
        ),
    ]
}

fn view_of<'a>(
    targets: &'a Targets,
    scratch: &'a wgpu::TextureView,
    slot: Slot,
    frame: &'a wgpu::TextureView,
) -> &'a wgpu::TextureView {
    match slot {
        Slot::Frame => frame,
        Slot::Half => &targets.half,
        Slot::Quarter => &targets.quarter,
        Slot::Between(at) => &targets.between[at],
        Slot::Luminance(at) => &targets.luminance[at],
        Slot::Scratch => scratch,
    }
}

/// What a pass of the chain binds under `name`: the target it reads, the exposure kept of the last frame, and the samplers the effect states for each.
fn provide(
    device: &wgpu::Device,
    from: &wgpu::TextureView,
    kept: &wgpu::TextureView,
    name: &str,
    requirement: &Requirement,
) -> Option<Provided> {
    match (&requirement.resource, name) {
        (Resource::Texture { .. }, "HDRSampler" | "CurLumSampler") => {
            Some(Provided::View(from.clone()))
        }
        (Resource::Sampler { .. }, "HDRSampler") => Some(Provided::Sampler(linear(device))),
        // The effect reads a luminance and an exposure texel by texel.
        (Resource::Sampler { .. }, "CurLumSampler" | "AdapLumSampler") => {
            Some(Provided::Sampler(point(device)))
        }
        (Resource::Texture { .. }, "AdapLumSampler") => Some(Provided::View(kept.clone())),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
