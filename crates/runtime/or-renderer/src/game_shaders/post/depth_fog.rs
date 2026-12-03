//! The game's fog over depth: one pass of its post effect that reads how far each pixel of the lit frame lies and lays the day's fog over it, from where the fog begins.
//!
//! ⚠ The rays of the sun through the fog are a pass of their own that is not run: the pass is told their strength is nought, which is what the game tells it where a day has none.

use crate::game_shaders::bindings::{Requirement, Resource};
use crate::game_shaders::deferred::{
    lighting_values, Inputs, Screen, DEPTH_STENCIL_FORMAT, HDR_FORMAT,
};
use crate::game_shaders::engine::EngineConstants;
use crate::game_shaders::mesh::scene::{MATERIAL_CLEAR, MATERIAL_TYPE_MASK};
use crate::game_shaders::pack::GamePack;
use crate::game_shaders::pipeline::{DrawState, Target};
use crate::game_shaders::samplers::point;
use crate::game_shaders::screen::{ScreenError, ScreenPass, ScreenPassDesc, Space};
use crate::game_shaders::stand_in::Provided;

pub const EFFECT: &str = "postfx";
pub const TECHNIQUE: &str = "PostFx";
/// The pass of the technique that lays the fog over depth, the first of the four that read the fog's registers.
pub const DEPTH_FX: usize = 61;

/// The game's fog pass over the lit frame.
pub struct DepthFogPass {
    screen: ScreenPass,
}

/// How the pass is drawn: its quad stands where the fog begins and is drawn where it is nearer than the frame, over every pixel a surface was drawn at, blended by the alpha it writes, and leaving the frame's alpha, depth and stencil be.
fn drawn_as() -> (Target, DrawState) {
    let face = wgpu::StencilFaceState {
        compare: wgpu::CompareFunction::NotEqual,
        fail_op: wgpu::StencilOperation::Keep,
        depth_fail_op: wgpu::StencilOperation::Keep,
        pass_op: wgpu::StencilOperation::Keep,
    };
    (
        Target {
            colour: HDR_FORMAT,
            depth: DEPTH_STENCIL_FORMAT,
            depth_compare: wgpu::CompareFunction::Greater,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            colour_attachments: Some(1),
        },
        DrawState {
            write_mask: Some(wgpu::ColorWrites::COLOR),
            depth_write: Some(false),
            depth_attachment: true,
            depth_tested: true,
            stencil: wgpu::StencilState {
                front: face,
                back: face,
                read_mask: MATERIAL_TYPE_MASK,
                write_mask: 0,
            },
            // The depth of the frame is a depth texture, which only an unfiltered binding takes
            unfiltered: true,
            ..DrawState::default()
        },
    )
}

impl DepthFogPass {
    /// The pass, drawn over the lit frame, reading the depth `inputs` hold.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pack: &GamePack,
        inputs: &Inputs<'_>,
    ) -> Result<Self, ScreenError> {
        let (target, draw) = drawn_as();
        let screen = ScreenPass::new(
            device,
            queue,
            pack,
            &ScreenPassDesc {
                effect: EFFECT,
                technique: TECHNIQUE,
                pass: DEPTH_FX,
                target,
                draw,
                space: Space::Clip,
            },
            &mut |name, requirement| provide(device, inputs, name, requirement),
        )?;
        Ok(Self { screen })
    }

    /// Read `inputs` anew, for targets of another size.
    pub fn bind(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, inputs: &Inputs<'_>) {
        self.screen.bind(device, queue, &mut |name, requirement| {
            provide(device, inputs, name, requirement)
        });
    }

    /// Write the constants of this frame: the day's fog as the engine's values hold it, and how a pixel of the picture is a ray from the camera and its depth a distance.
    pub fn write(&self, queue: &wgpu::Queue, engine: &EngineConstants, screen: &Screen) {
        let mut values = engine.values();
        let of_the_screen = lighting_values(engine, screen);
        let projection = of_the_screen.get("deferredProjectionParams").cloned();
        values.extend(of_the_screen);
        values.extend(projection.map(|projection| ("dofProj", projection)));
        values.insert("dofShear", vec![0.0; 4]);
        values.insert("globalFogRayParam", vec![0.0; 4]);
        self.screen.write(queue, &values);
    }

    /// Lay the fog into `pass`: the lit frame, with the frame's depth and stencil read and not written.
    pub fn record(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_stencil_reference(MATERIAL_CLEAR);
        self.screen.record(pass);
    }
}

/// What the pass binds under `name`: the depth of the frame by a point sampler, and white where it would read the rays of the sun, which is what the game clears their target to where none is drawn.
fn provide(
    device: &wgpu::Device,
    inputs: &Inputs<'_>,
    name: &str,
    requirement: &Requirement,
) -> Option<Provided> {
    match (&requirement.resource, name) {
        (Resource::Texture { .. }, "GBufferTextureSamplerDepth") => {
            Some(Provided::View(inputs.depth.depth.clone()))
        }
        (Resource::Texture { .. }, _) => Some(Provided::Texture2d {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
            srgb: false,
        }),
        (Resource::Sampler { comparison: false }, _) => Some(Provided::Sampler(point(device))),
        _ => None,
    }
}
