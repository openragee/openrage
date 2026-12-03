//! GTA VI ped strand hair (scalp hair, beards, eyebrows, eyelashes) drawn as camera-facing
//! ribbons directly into the deferred G-buffer targets after the model's meshlet surfaces, so
//! the game's own deferred lighting, ambient occlusion, exposure, and tone passes light it.

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use super::{Lighting, DEPTH};

/// One vertex of a camera-facing hair strand ribbon triangle.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct HairVertex {
    /// Strand point position in model space (`xyz`) and signed half-width in metres (`w`).
    pub pos_width: [f32; 4],
    /// Unit strand tangent from root toward tip (`xyz`) and root-to-tip parameter `[0..1]` (`w`).
    pub tangent_along: [f32; 4],
    /// Linear RGB hair albedo (`rgb`) and across-strand coordinate `[-1..1]` (`w`).
    pub color_across: [f32; 4],
}

const HAIR: &str = r#"
struct HairUniform {
    project: mat4x4<f32>,
    camera: vec4<f32>,
}
@group(0) @binding(0) var<uniform> hair: HairUniform;

struct VertIn {
    @location(0) pos_width: vec4<f32>,
    @location(1) tangent_along: vec4<f32>,
    @location(2) color_across: vec4<f32>,
}

struct VertOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color_across: vec4<f32>,
    @location(1) side_along: vec4<f32>,
    @location(2) to_cam: vec3<f32>,
}

struct Laid {
    @location(0) colour: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) specular: vec4<f32>,
    @location(3) ambient: vec4<f32>,
}

fn pack_normal(n_in: vec3<f32>) -> vec3<f32> {
    let n = normalize(n_in);
    let l1 = abs(n.x) + abs(n.y) + abs(n.z);
    var e = n.xy / max(l1, 1e-6);
    if n.z < 0.0 {
        let sign_xy = vec2<f32>(select(-1.0, 1.0, e.x >= 0.0), select(-1.0, 1.0, e.y >= 0.0));
        e = (1.0 - abs(e.yx)) * sign_xy;
    }
    let q = vec2<u32>(clamp(round((e * 0.5 + 0.5) * 4095.0), vec2<f32>(0.0), vec2<f32>(4095.0)));
    let packed = (q.x & 0xFFFu) | ((q.y & 0xFFFu) << 12u);
    return vec3<f32>(
        f32(packed & 0xFFu),
        f32((packed >> 8u) & 0xFFu),
        f32((packed >> 16u) & 0xFFu),
    ) / 255.0;
}

@vertex fn vs_main(v: VertIn) -> VertOut {
    let pos = v.pos_width.xyz;
    let delta = hair.camera.xyz - pos;
    let to_cam = select(vec3<f32>(0.0, -1.0, 0.0), normalize(delta), dot(delta, delta) > 1e-8);
    let t_raw = v.tangent_along.xyz;
    let t = select(vec3<f32>(0.0, 0.0, -1.0), normalize(t_raw), dot(t_raw, t_raw) > 1e-8);
    var s_raw = cross(t, to_cam);
    if dot(s_raw, s_raw) <= 1e-8 {
        s_raw = cross(t, vec3<f32>(1.0, 0.0, 0.0));
    }
    if dot(s_raw, s_raw) <= 1e-8 {
        s_raw = vec3<f32>(1.0, 0.0, 0.0);
    }
    let side = normalize(s_raw);
    let world = pos + side * v.pos_width.w;
    var out: VertOut;
    out.clip = hair.project * vec4<f32>(world, 1.0);
    out.color_across = v.color_across;
    out.side_along = vec4<f32>(side, v.tangent_along.w);
    out.to_cam = to_cam;
    return out;
}

@fragment fn fs_main(in: VertOut) -> Laid {
    let a = clamp(in.color_across.w, -1.0, 1.0);
    let along = clamp(in.side_along.w, 0.0, 1.0);
    let side = normalize(in.side_along.xyz);
    let view = normalize(in.to_cam);
    let n = normalize(side * (a * 0.35) + view * sqrt(max(1.0 - 0.1225 * a * a, 0.01)));
    let root_ao = mix(0.62, 1.0, smoothstep(0.0, 0.35, along));
    let albedo = in.color_across.rgb * root_ao;
    let smoothness = mix(0.30, 0.50, along);
    let term = sqrt(1.0 - sqrt(1.0 - 0.046));
    return Laid(
        vec4<f32>(albedo, 0.0),
        vec4<f32>(smoothness, pack_normal(n)),
        vec4<f32>(vec3<f32>(term), 0.0),
        vec4<f32>(0.0),
    );
}
"#;

const UNIFORM_BYTES: usize = 80;

/// Pipeline and vertex buffer for rendering strand hair ribbons into the deferred G-buffer.
pub(super) struct Hair {
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    vertices: Option<wgpu::Buffer>,
    vertex_count: u32,
}

/// The layout and pipeline shared by [`Hair`] across scenes on one [`super::MeshletPipelines`].
pub(super) struct HairPipelines {
    formats: Vec<Option<wgpu::TextureFormat>>,
    bound: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

impl HairPipelines {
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
            label: Some("meshlet-hair"),
            source: wgpu::ShaderSource::Wgsl(HAIR.into()),
        });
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
        let entries = [wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }];
        let bound = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("meshlet-hair"),
            entries: &entries,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("meshlet-hair"),
            bind_group_layouts: &[Some(&bound)],
            immediate_size: 0,
        });
        let attrs = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 16,
                shader_location: 1,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 32,
                shader_location: 2,
            },
        ];
        let vbuf_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<HairVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &attrs,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("meshlet-hair"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[vbuf_layout],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            formats: formats.to_vec(),
            bound,
            pipeline,
        }
    }
}

impl Hair {
    pub(super) fn new(device: &wgpu::Device, pipelines: &HairPipelines) -> Self {
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("meshlet-hair-uniform"),
            size: UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("meshlet-hair"),
            layout: &pipelines.bound,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        Self {
            pipeline: pipelines.pipeline.clone(),
            group,
            uniform,
            vertices: None,
            vertex_count: 0,
        }
    }

    pub(super) fn set_vertices(&mut self, device: &wgpu::Device, vertices: &[HairVertex]) {
        if vertices.is_empty() {
            self.vertices = None;
            self.vertex_count = 0;
            return;
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("meshlet-hair-vertices"),
            contents: bytemuck::cast_slice(vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        self.vertices = Some(buffer);
        self.vertex_count = vertices.len() as u32;
    }

    pub(super) fn write(&self, queue: &wgpu::Queue, lighting: &Lighting) -> usize {
        if self.vertex_count == 0 {
            return 0;
        }
        let bytes = uniform_bytes(lighting.view_proj, lighting.camera);
        queue.write_buffer(&self.uniform, 0, &bytes);
        bytes.len()
    }

    pub(super) fn record(&self, pass: &mut wgpu::RenderPass<'_>) -> bool {
        let Some(vertices) = &self.vertices else {
            return false;
        };
        if self.vertex_count == 0 {
            return false;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.draw(0..self.vertex_count, 0..1);
        true
    }
}

fn uniform_bytes(view_proj: Mat4, camera: Vec3) -> [u8; UNIFORM_BYTES] {
    let mut words = [0f32; UNIFORM_BYTES / 4];
    words[..16].copy_from_slice(&view_proj.to_cols_array());
    words[16..20].copy_from_slice(&[camera.x, camera.y, camera.z, 1.0]);
    bytemuck::cast(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hair_shader_parses_and_packs_normals_consistently_with_resolve() {
        let module = naga::front::wgsl::parse_str(HAIR).map_err(|e| e.emit_to_string(HAIR));
        assert!(module.is_ok(), "{}", module.err().unwrap_or_default());
        assert_eq!(std::mem::size_of::<HairVertex>(), 48);

        // Verify octahedral normal pack/unpack round-trip across all octants.
        for n_in in [
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(0.6, -0.5, 0.6245).normalize(),
            Vec3::new(-0.4, 0.7, -0.5916).normalize(),
            Vec3::new(-0.7, -0.6, -0.3873).normalize(),
        ] {
            let l1 = n_in.x.abs() + n_in.y.abs() + n_in.z.abs();
            let (mut ex, mut ey) = (n_in.x / l1, n_in.y / l1);
            if n_in.z < 0.0 {
                let (nx, ny) = (
                    (1.0 - ey.abs()) * if ex >= 0.0 { 1.0 } else { -1.0 },
                    (1.0 - ex.abs()) * if ey >= 0.0 { 1.0 } else { -1.0 },
                );
                ex = nx;
                ey = ny;
            }
            let qx = ((ex * 0.5 + 0.5) * 4095.0).round().clamp(0.0, 4095.0) as u32;
            let qy = ((ey * 0.5 + 0.5) * 4095.0).round().clamp(0.0, 4095.0) as u32;
            let packed = (qx & 0xFFF) | ((qy & 0xFFF) << 12);
            let ux = (packed & 0xFFF) as f32 / 2047.5 - 1.0;
            let uy = (packed >> 12) as f32 / 2047.5 - 1.0;
            let uz = 1.0 - ux.abs() - uy.abs();
            let fold = (-uz).max(0.0);
            let rx = ux + if ux >= 0.0 { -fold } else { fold };
            let ry = uy + if uy >= 0.0 { -fold } else { fold };
            let unpacked = Vec3::new(rx, ry, uz).normalize();
            assert!(
                n_in.dot(unpacked) > 0.9999,
                "normal round-trip drifted: in={n_in:?}, out={unpacked:?}"
            );
        }
    }
}
