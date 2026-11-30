//! The light from all around as the game's lighting programs read it: three targets the size
//! of the frame, written by the editor from its own surroundings.
//!
//! ⚠ A stand-in for an input, not the game's: the game gathers these by rays through screen
//! probes, probe caches and a traced reflection, over many frames. Only the incoming light is
//! the editor's here; what a surface makes of it is the game's lighting program's.

use super::forward::LIT;
use super::resolve::RESOLVE;
use crate::game_shaders::targets::render_target;

/// Writes the three targets from what the resolve's group holds.
// The matte light is what falls on the way the pixel faces, over pi. The gloss is what comes
// along the way the surface mirrors the eye, spread by its roughness: under a clear coat the
// first is the coat's and the second the surface's own, which is how the lighting program takes
// them where the coat is whole.
// ponytail: where a coat is thin the game picks pixel by pixel which of the two its traced
// reflection was for, by a noise of the frame; here the first is always the coat's.
const AROUND: &str = r#"
struct Around {
    @location(0) matte: vec4<f32>,
    @location(1) gloss: vec4<f32>,
    @location(2) under: vec4<f32>,
}

// What the editor's surroundings send along `way` to a surface of `roughness`.
fn comes_along(way: vec3<f32>, roughness: f32) -> vec3<f32> {
    if light.around[0].w > 0.0 || light.ground.w > 0.0 {
        return mirrored(way, roughness);
    }
    return surroundings(way);
}

@fragment fn around_light(corner: Corner) -> Around {
    let texel = vec2<i32>(corner.at.xy);
    let far = textureLoad(depth, texel, 0);
    if far <= 0.0 {
        discard;
    }
    let packed_normal = textureLoad(normal, texel, 0);
    let n = normal_of(packed_normal);
    let world = light.unproject * vec4<f32>(corner.clip, far, 1.0);
    let v = normalize(light.camera.xyz - world.xyz / world.w);
    let roughness = clamp(1.0 - packed_normal.x, 0.08, 1.0);
    let matte = select(surroundings(n), falls_on(n) / PI, light.around[0].w > 0.0);
    let own = comes_along(reflect(-v, n), roughness);
    var first = own;
    let coat = textureLoad(coat_terms, texel, 0);
    if kind_of(textureLoad(colour, texel, 0).a) == CLEARCOAT && any(coat != vec4<f32>(0.0)) {
        first = comes_along(reflect(-v, normal_of(coat)), coat.x);
    }
    return Around(vec4<f32>(matte, 1.0), vec4<f32>(first, 1.0), vec4<f32>(own, 1.0));
}
"#;

/// The three targets and the pass that writes them.
pub(super) struct Around {
    pipeline: wgpu::RenderPipeline,
    /// The matte light, the gloss, and the gloss of a surface under a clear coat.
    pub(super) targets: [wgpu::TextureView; 3],
}

impl Around {
    /// The targets for a frame of `size`, written from a group of the layout `resolve`.
    pub(super) fn new(
        device: &wgpu::Device,
        resolve: &wgpu::BindGroupLayout,
        size: (u32, u32),
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("frame-around"),
            source: wgpu::ShaderSource::Wgsl(format!("{RESOLVE}{AROUND}").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("frame-around"),
            bind_group_layouts: &[Some(resolve)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("frame-around"),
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
                entry_point: Some("around_light"),
                compilation_options: Default::default(),
                targets: &[Some(LIT.into()), Some(LIT.into()), Some(LIT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let target = || {
            render_target(
                device,
                "frame-around",
                size,
                LIT,
                wgpu::TextureUsages::empty(),
            )
        };
        Self {
            pipeline,
            targets: [target(), target(), target()],
        }
    }

    /// Write the targets from what `resolve`, the scene's group, holds, in a pass of their own.
    pub(super) fn record(&self, encoder: &mut wgpu::CommandEncoder, resolve: &wgpu::BindGroup) {
        let attachments = self.targets.each_ref().map(|view| {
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
            label: Some("frame-around"),
            color_attachments: &attachments,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, resolve, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stand_in_parses_with_the_resolve_and_weighs_nothing() {
        let source = format!("{RESOLVE}{AROUND}");
        let module = naga::front::wgsl::parse_str(&source).map_err(|e| e.emit_to_string(&source));
        assert!(module.is_ok(), "{}", module.err().unwrap_or_default());
        // Only the incoming light: no fit, no reflectance and no occlusion of the port's.
        for weighing in ["fit_at", "open_around", "f0", "shade("] {
            assert!(!AROUND.contains(weighing), "{weighing}");
        }
    }
}
