//! The game's simple post-processing pass over a lit frame: the exposure, the filmic curve and the colour correction that bring the light to the screen.

use crate::game_shaders::bindings::{Requirement, Resource};
use crate::game_shaders::deferred::{
    lighting_values, over_what_was_drawn, over_what_was_not_drawn, Inputs, Screen,
    DEPTH_STENCIL_FORMAT,
};
use crate::game_shaders::engine::EngineConstants;
use crate::game_shaders::mesh::scene::MATERIAL_CLEAR;
use crate::game_shaders::pack::GamePack;
use crate::game_shaders::pipeline::{DrawState, Target};
use crate::game_shaders::samplers::{linear, point};
use crate::game_shaders::screen::{
    unit_quad, ScreenError, ScreenPass, ScreenPassDesc, Space, Written,
};
use crate::game_shaders::stand_in::Provided;
use crate::game_shaders::tone::Tone;

/// The effect, the technique and the pass that map a frame to the screen with the one exposure and one curve: the simplified post-processing pass.
const EFFECT: &str = "postfx";
const TECHNIQUE: &str = "PostFx";
const SIMPLE: usize = 65;
/// The pass that maps a frame to the screen as the game maps its own: it adds the bloom, darkens the corners, maps by the curve, corrects the colour and raises the result to the screen's gamma, in one program.
const COMPOSITE: usize = 10;

/// The format of the texel the passes read the exposure from.
const ADAPTATION_FORMAT: wgpu::TextureFormat = crate::game_shaders::meter::EXPOSURE_FORMAT;

/// The lit frame mapped to the screen by the game's own pass, where something was drawn.
pub struct ResolvePass {
    screen: ScreenPass,
    /// The same pass over the pixels nothing was drawn at, added to what the target holds there, which is how the bloom shows round the edge of what was drawn.
    halo: ScreenPass,
    /// The same pass over the pixels nothing was drawn at, replacing what the target holds there, which is how the sky is mapped to the screen.
    background: ScreenPass,
    /// The game's composite pass over what was drawn and over what was not; none where the pack has no such pass, or no bloom to hand it.
    composite: Option<[ScreenPass; 2]>,
    /// What stands where the composite pass reads what the lens leaves on the picture and the rays of the sun: nothing.
    black: wgpu::TextureView,
    adaptation: wgpu::Texture,
    adaptation_view: wgpu::TextureView,
    /// The exposure the texel holds.
    exposure: Written<[f32; 2]>,
}

impl ResolvePass {
    /// The pass, drawn into colour targets of `display`, over the lit frame `inputs` hold.
    ///
    /// The pass leaves the luminance of each pixel in its alpha, for the anti-aliasing to read; where `to_screen` says the target is the screen, it writes colour only, so that the screen stays as opaque as it was cleared.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pack: &GamePack,
        display: wgpu::TextureFormat,
        to_screen: bool,
        inputs: &Inputs<'_>,
        bloom: Option<&wgpu::TextureView>,
    ) -> Result<Self, ScreenError> {
        let adaptation = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("exposure"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ADAPTATION_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let adaptation_view = adaptation.create_view(&Default::default());
        let target = Target {
            colour: display,
            depth: DEPTH_STENCIL_FORMAT,
            depth_compare: wgpu::CompareFunction::Always,
            blend: None,
            colour_attachments: Some(1),
        };
        let screen = ScreenPass::new(
            device,
            queue,
            pack,
            &ScreenPassDesc {
                effect: EFFECT,
                technique: TECHNIQUE,
                pass: SIMPLE,
                target,
                draw: DrawState {
                    write_mask: to_screen.then_some(wgpu::ColorWrites::COLOR),
                    ..over_what_was_drawn()
                },
                space: Space::Unit,
            },
            &mut |name, requirement| provide(device, inputs, &adaptation_view, name, requirement),
        )?;
        let halo = ScreenPass::new(
            device,
            queue,
            pack,
            &ScreenPassDesc {
                effect: EFFECT,
                technique: TECHNIQUE,
                pass: SIMPLE,
                target: Target {
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent::REPLACE,
                    }),
                    ..target
                },
                draw: DrawState {
                    write_mask: Some(wgpu::ColorWrites::COLOR),
                    ..over_what_was_not_drawn()
                },
                space: Space::Unit,
            },
            &mut |name, requirement| provide(device, inputs, &adaptation_view, name, requirement),
        )?;
        let background = ScreenPass::new(
            device,
            queue,
            pack,
            &ScreenPassDesc {
                effect: EFFECT,
                technique: TECHNIQUE,
                pass: SIMPLE,
                target,
                draw: DrawState {
                    write_mask: to_screen.then_some(wgpu::ColorWrites::COLOR),
                    ..over_what_was_not_drawn()
                },
                space: Space::Unit,
            },
            &mut |name, requirement| provide(device, inputs, &adaptation_view, name, requirement),
        )?;
        let black = crate::game_shaders::stand_in::uploaded_view(
            device,
            queue,
            1,
            1,
            &[0, 0, 0, 255],
            false,
        );
        let composite = bloom.and_then(|bloom| {
            let built = |draw: DrawState| {
                let of = Composited {
                    inputs,
                    adaptation: &adaptation_view,
                    bloom,
                    black: &black,
                };
                ScreenPass::new(
                    device,
                    queue,
                    pack,
                    &ScreenPassDesc {
                        effect: EFFECT,
                        technique: TECHNIQUE,
                        pass: COMPOSITE,
                        target,
                        draw: DrawState {
                            write_mask: to_screen.then_some(wgpu::ColorWrites::COLOR),
                            ..draw
                        },
                        space: Space::Unit,
                    },
                    &mut |name, requirement| provide_composite(device, &of, name, requirement),
                )
            };
            let both = built(over_what_was_drawn()).and_then(|drawn| {
                built(over_what_was_not_drawn()).map(|not_drawn| [drawn, not_drawn])
            });
            both.map_err(|error| tracing::warn!(%error, "the game's composite pass is not drawn"))
                .ok()
        });
        Ok(Self {
            screen,
            halo,
            background,
            composite,
            black,
            adaptation,
            adaptation_view,
            exposure: Written::default(),
        })
    }

    /// Read `inputs` anew, for targets of another size, and the blurred light of the bloom as `bloom` holds it now.
    pub fn bind(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        inputs: &Inputs<'_>,
        bloom: Option<&wgpu::TextureView>,
    ) {
        let view = &self.adaptation_view;
        for pass in [&mut self.screen, &mut self.halo, &mut self.background] {
            pass.bind(device, queue, &mut |name, requirement| {
                provide(device, inputs, view, name, requirement)
            });
        }
        let (Some(composite), Some(bloom)) = (&mut self.composite, bloom) else {
            self.composite = None;
            return;
        };
        let of = Composited {
            inputs,
            adaptation: view,
            bloom,
            black: &self.black,
        };
        for pass in composite {
            pass.bind(device, queue, &mut |name, requirement| {
                provide_composite(device, &of, name, requirement)
            });
        }
    }

    /// Whether the game's composite pass maps a frame to the screen where it is asked to.
    pub fn composites(&self) -> bool {
        self.composite.is_some()
    }

    /// The texel the passes read the exposure from, which a frame whose exposure is measured copies its own into.
    pub fn exposure_texel(&self) -> &wgpu::Texture {
        &self.adaptation
    }

    /// Write the constants of this frame, and the exposure `tone` gives unless the frame's is `measured`.
    pub fn write(
        &self,
        queue: &wgpu::Queue,
        engine: &EngineConstants,
        screen: &Screen,
        tone: &Tone,
        measured: bool,
    ) {
        let mut values = engine.values();
        values.extend(lighting_values(engine, screen));
        values.extend(tone.values());
        values.extend(unit_quad());
        self.screen.write(queue, &values);
        self.halo.write(queue, &values);
        self.background.write(queue, &values);
        if let Some(composite) = &self.composite {
            values.extend(tone.composite_values());
            for pass in composite {
                pass.write(queue, &values);
            }
        }
        if measured {
            // The texel holds what was measured: the next frame that is not writes its own again.
            self.exposure.reset();
            return;
        }
        if !self.exposure.changed(tone.adaptation()) {
            return;
        }
        let texel = tone.adaptation_texel();
        queue.write_texture(
            self.adaptation.as_image_copy(),
            &texel,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Draw the pass into `pass`: the display target it was built for, and the depth and stencil of the frame, which it only reads. With `composited` it is the game's composite pass where the pack has it, which adds the bloom itself.
    pub fn record(&self, pass: &mut wgpu::RenderPass<'_>, composited: bool) {
        pass.set_stencil_reference(MATERIAL_CLEAR);
        match self.composite.as_ref().filter(|_| composited) {
            Some([drawn, _]) => drawn.record(pass),
            None => self.screen.record(pass),
        }
    }

    /// Draw the frame where nothing was drawn, replacing what the target holds there, in the same pass as [`Self::record`].
    pub fn record_background(&self, pass: &mut wgpu::RenderPass<'_>, composited: bool) {
        pass.set_stencil_reference(MATERIAL_CLEAR);
        match self.composite.as_ref().filter(|_| composited) {
            Some([_, not_drawn]) => not_drawn.record(pass),
            None => self.background.record(pass),
        }
    }

    /// Draw the light that lies where nothing was drawn, over what the target holds there, in the same pass as [`Self::record`].
    pub fn record_halo(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_stencil_reference(MATERIAL_CLEAR);
        self.halo.record(pass);
    }
}

/// What the pass binds under `name`: the lit frame and the exposure with the samplers that read them, or nothing.
fn provide(
    device: &wgpu::Device,
    inputs: &Inputs<'_>,
    adaptation: &wgpu::TextureView,
    name: &str,
    requirement: &Requirement,
) -> Option<Provided> {
    match (&requirement.resource, name) {
        (Resource::Texture { .. }, "HDRSampler") => Some(Provided::View(inputs.hdr.clone())),
        (Resource::Sampler { .. }, "HDRSampler") => Some(Provided::Sampler(linear(device))),
        (Resource::Texture { .. }, "AdapLumSampler") => Some(Provided::View(adaptation.clone())),
        (Resource::Sampler { .. }, "AdapLumSampler") => Some(Provided::Sampler(point(device))),
        _ => None,
    }
}

/// What the composite pass reads beside the lit frame and the exposure.
struct Composited<'a> {
    inputs: &'a Inputs<'a>,
    adaptation: &'a wgpu::TextureView,
    bloom: &'a wgpu::TextureView,
    black: &'a wgpu::TextureView,
}

/// What the composite pass binds under `name`: the lit frame, the exposure, the blurred light of the bloom, the frame's depth, and nothing where it reads what no pass draws.
fn provide_composite(
    device: &wgpu::Device,
    of: &Composited<'_>,
    name: &str,
    requirement: &Requirement,
) -> Option<Provided> {
    match (&requirement.resource, name) {
        (Resource::Texture { .. }, "BloomSampler") => Some(Provided::View(of.bloom.clone())),
        // ⚠ The blurred frame the pass mixes in by distance is the frame itself: the strength it is mixed by is nought.
        (Resource::Texture { .. }, "MotionBlurSampler") => {
            Some(Provided::View(of.inputs.hdr.clone()))
        }
        (Resource::Texture { .. }, "HeatHazeSampler" | "SSLRSampler") => {
            Some(Provided::View(of.black.clone()))
        }
        (
            Resource::Sampler { .. },
            "BloomSampler" | "MotionBlurSampler" | "HeatHazeSampler" | "SSLRSampler",
        ) => Some(Provided::Sampler(linear(device))),
        _ => provide(device, of.inputs, of.adaptation, name, requirement).or_else(|| {
            crate::game_shaders::deferred::provide(device, of.inputs, name, requirement)
        }),
    }
}

#[cfg(test)]
mod tests;
