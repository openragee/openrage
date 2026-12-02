//! The ground laid under a model, written into the targets as a surface of the standard kind
//! after the model's own, so that whatever lights the targets lights it and the sun's mask
//! shades it.
//!
//! An input of the editor's: a square of one matte colour that faces up and reflects what a
//! surface that is no metal does, in the form the pixel programs write a surface in.

use glam::Mat4;

use super::{Lighting, DEPTH};

/// A square from the plane's middle by half its side, seen from above, written as the targets
/// hold a surface: the colour with kind nought; no smoothness and the way up as the packed
/// normal; the specular term of a reflectance of 0.04; and noughts for the fourth target.
// The normal's two halves are 2048 of 4095 each, the middle, in the three bytes after the
// smoothness. The specular target holds `sqrt(1 - sqrt(1 - f))` of the reflectance `f`.
const GROUND: &str = r#"
struct Ground {
    project: mat4x4<f32>,
    // The middle of the square, how high it lies and half its side.
    plane: vec4<f32>,
    colour: vec4<f32>,
}
@group(0) @binding(0) var<uniform> ground: Ground;

struct Laid {
    @location(0) colour: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) specular: vec4<f32>,
    @location(3) ambient: vec4<f32>,
}

fn placed(i: u32) -> vec4<f32> {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let place = ground.plane.xy + corners[i] * ground.plane.w;
    return ground.project * vec4<f32>(place, ground.plane.z, 1.0);
}

@vertex fn at(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return placed(i);
}

// The same square at the farthest depth: it passes only where no surface was drawn.
@vertex fn at_farthest(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let at = placed(i);
    return vec4<f32>(at.xy, 0.0, at.w);
}

@fragment fn laid() -> Laid {
    let up = vec3<f32>(0.0, 8.0, 128.0) / 255.0;
    let term = sqrt(1.0 - sqrt(1.0 - 0.04));
    return Laid(
        vec4<f32>(ground.colour.rgb, 0.0),
        vec4<f32>(0.0, up),
        vec4<f32>(vec3<f32>(term), 0.0),
        vec4<f32>(0.0),
    );
}
"#;

/// The bytes of the pass's uniform: a matrix and two rows.
const BYTES: usize = 96;

/// The two draws that lay the ground into the targets, and what they read.
// ⚠ The model is never hidden by its ground, though a wheel may dip under it: the colours are
// written only where no surface was drawn, by a square at the farthest depth, and the depth by
// a second draw of the square where it lies. Where the model dips under the ground its pixels
// keep their colours and take the ground's depth, a hair nearer.
pub(super) struct Ground {
    colours: wgpu::RenderPipeline,
    depth: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    buffer: wgpu::Buffer,
    /// Whether a ground is laid by the light last written.
    laid: std::cell::Cell<bool>,
    /// The colour and the plane last written.
    stated: std::cell::Cell<[f32; 8]>,
}

/// The layout and pipelines shared by [`Ground`] across scenes on one [`super::MeshletPipelines`].
pub(super) struct GroundPipelines {
    formats: Vec<Option<wgpu::TextureFormat>>,
    bound: wgpu::BindGroupLayout,
    colours: wgpu::RenderPipeline,
    depth: wgpu::RenderPipeline,
}

impl GroundPipelines {
    pub(super) fn get_or_build<'a>(
        slot: &'a mut Option<Self>,
        device: &wgpu::Device,
        formats: &[Option<wgpu::TextureFormat>],
    ) -> &'a Self {
        let matches = slot.as_ref().is_some_and(|held| held.formats == formats);
        if !matches {
            *slot = Some(Self::build(device, formats));
        }
        slot.as_ref().expect("populated above")
    }

    fn build(device: &wgpu::Device, formats: &[Option<wgpu::TextureFormat>]) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("meshlet-ground"),
            source: wgpu::ShaderSource::Wgsl(GROUND.into()),
        });
        // The first four are the surface; a target past them is left as the model wrote it.
        let targets: Vec<Option<wgpu::ColorTargetState>> = (formats.iter().enumerate())
            .map(|(at, format)| {
                format.map(|format| wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: match at < 4 {
                        true => wgpu::ColorWrites::ALL,
                        false => wgpu::ColorWrites::empty(),
                    },
                })
            })
            .collect();
        let unwritten: Vec<Option<wgpu::ColorTargetState>> = (targets.iter().cloned())
            .map(|target| {
                target.map(|target| wgpu::ColorTargetState {
                    write_mask: wgpu::ColorWrites::empty(),
                    ..target
                })
            })
            .collect();
        let entries = [wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }];
        let bound = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("meshlet-ground"),
            entries: &entries,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("meshlet-ground"),
            bind_group_layouts: &[Some(&bound)],
            immediate_size: 0,
        });
        let pipeline = |entry: &str, targets: &[Option<wgpu::ColorTargetState>], writes: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("meshlet-ground"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(writes),
                    depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("laid"),
                    compilation_options: Default::default(),
                    targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let colours = pipeline("at_farthest", &targets, false);
        let depth = pipeline("at", &unwritten, true);
        Self {
            formats: formats.to_vec(),
            bound,
            colours,
            depth,
        }
    }
}

impl Ground {
    /// The pass for targets of `pipelines`'s formats, the first four of which it writes.
    pub(super) fn new(device: &wgpu::Device, pipelines: &GroundPipelines) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("meshlet-ground"),
            size: BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("meshlet-ground"),
            layout: &pipelines.bound,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        Self {
            colours: pipelines.colours.clone(),
            depth: pipelines.depth.clone(),
            group,
            buffer,
            laid: Default::default(),
            stated: Default::default(),
        }
    }

    /// Take in the ground `lighting` lays and the view it is seen by: the bytes written, and
    /// whether the ground itself moved, which the targets then lack.
    pub(super) fn write(&self, queue: &wgpu::Queue, lighting: &Lighting) -> (usize, bool) {
        let laid = lighting.sky.scene.words();
        let bytes = bytes_of(lighting.view_proj, &laid[4..12]);
        let now: [f32; 8] = std::array::from_fn(|at| laid[4 + at]);
        let moved = self.stated.replace(now) != now;
        self.laid.set(laid[7] > 0.0);
        queue.write_buffer(&self.buffer, 0, &bytes);
        (bytes.len(), moved)
    }

    /// Lay the ground into `pass`, the targets', after the model's surfaces: whether one is laid.
    pub(super) fn record(&self, pass: &mut wgpu::RenderPass<'_>) -> bool {
        if !self.laid.get() {
            return false;
        }
        pass.set_bind_group(0, &self.group, &[]);
        for pipeline in [&self.colours, &self.depth] {
            pass.set_pipeline(pipeline);
            pass.draw(0..6, 0..1);
        }
        true
    }
}

/// The uniform: `view_proj`, then the plane and the colour of `laid`, the scene's eight words
/// of the ground (the colour and whether one is laid, then the plane).
fn bytes_of(view_proj: Mat4, laid: &[f32]) -> [u8; BYTES] {
    let mut words = [0f32; BYTES / 4];
    words[..16].copy_from_slice(&view_proj.to_cols_array());
    words[16..20].copy_from_slice(&laid[4..8]);
    words[20..24].copy_from_slice(&laid[..4]);
    bytemuck::cast(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ground_s_program_parses_and_its_uniform_holds_the_plane_before_the_colour() {
        let module = naga::front::wgsl::parse_str(GROUND).map_err(|e| e.emit_to_string(GROUND));
        assert!(module.is_ok(), "{}", module.err().unwrap_or_default());
        let laid = [0.25, 0.5, 0.75, 1.0, 10.0, 20.0, 3.0, 4.0];
        let bytes = bytes_of(Mat4::IDENTITY, &laid);
        let word = |at: usize| f32::from_le_bytes(bytes[4 * at..4 * at + 4].try_into().unwrap());
        assert_eq!(
            [word(16), word(17), word(18), word(19)],
            [10.0, 20.0, 3.0, 4.0]
        );
        assert_eq!([word(20), word(21), word(22)], [0.25, 0.5, 0.75]);
    }

    #[test]
    fn the_ground_s_normal_and_specular_term_read_back_as_the_way_up_and_a_non_metal() {
        // As the resolve unpacks a normal: twelve bits a half, the middle is the way up.
        let bytes = [0u32, 8, 128];
        let packed = bytes[0] | (bytes[1] << 8) | (bytes[2] << 16);
        let half = |bits: u32| bits as f32 / 2047.5 - 1.0;
        let (x, y) = (half(packed & 0xFFF), half(packed >> 12));
        assert!(x.abs() < 1e-3 && y.abs() < 1e-3, "{x} {y}");
        // And a specular term: `1 - (1 - t^2)^2` is the reflectance.
        let term = (1.0f32 - (1.0f32 - 0.04).sqrt()).sqrt();
        let kept = 1.0 - term * term;
        assert!((1.0 - kept * kept - 0.04).abs() < 1e-6);
    }
}
