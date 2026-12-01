//! The pipelines the world is drawn with: for the meshes of each vertex layout, one for each bucket in each plain mode, reading a mesh's bytes as its file lays them.

use naga::ScalarKind;
use or_world::model::{Semantic, VertexLayout};
use wgpu::util::DeviceExt;

use crate::game_shaders::deferred::DEPTH_STENCIL_FORMAT;
use crate::game_shaders::store::{matched, Input, Matched};

use super::{Placed, WorldBucket};

/// What the plain program reads of a vertex: its position, its normal and its first texture coordinate.
const INPUTS: [Input; 3] = [
    Input {
        location: 0,
        semantic: Some(Semantic::Position),
        kind: ScalarKind::Float,
        components: 3,
    },
    Input {
        location: NORMAL,
        semantic: Some(Semantic::Normal),
        kind: ScalarKind::Float,
        components: 3,
    },
    Input {
        location: 2,
        semantic: Some(Semantic::TexCoord(0)),
        kind: ScalarKind::Float,
        components: 2,
    },
];

/// The location the plain program reads a normal at.
const NORMAL: u32 = 1;

/// The pipeline of each bucket a mode draws, by the bucket's place in the order they draw; none where the mode does not draw it.
pub(super) type ByBucket = [Option<wgpu::RenderPipeline>; WorldBucket::COUNT];

/// What the pipelines of every vertex layout are made of: into the viewport's own colour and depth, lit as the plain modes light a surface.
pub(super) struct Pipelines {
    shader: wgpu::ShaderModule,
    pick: wgpu::ShaderModule,
    refused: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    seen: wgpu::PipelineLayout,
    colour_format: wgpu::TextureFormat,
    /// Whether the device draws a triangle as its three edges.
    pub(super) lines: bool,
}

/// The pipelines that draw the meshes of one vertex layout.
pub(super) struct Laid {
    /// Each surface with no map.
    pub(super) solid: ByBucket,
    /// Each surface with its colour map.
    pub(super) material: ByBucket,
    /// Each triangle as its three edges; none on a device that draws no triangle as lines.
    pub(super) wire: ByBucket,
    /// What a person picked, in a flat tint over the surface the frame drew of it.
    pub(super) picked: wgpu::RenderPipeline,
    /// What the game's own shader does not draw of a Shaded frame, in another flat tint over what the frame drew of it or where it would stand.
    pub(super) refused: wgpu::RenderPipeline,
    /// What feeds the inputs the layout has no element for, bound after the instances; none where it has them all.
    pub(super) defaults: Option<wgpu::Buffer>,
}

/// How far a decal is held in front of the surface it lies on: in the least steps of the depth target, and by how steeply it meets the view. The nearer a surface the greater its depth, so it is held nearer by adding.
const DECAL_BIAS: wgpu::DepthBiasState = wgpu::DepthBiasState {
    constant: 16,
    slope_scale: 1.0,
    clamp: 0.0,
};

/// How the plain program reads a mesh laid out as `layout`, and whether its normal is stored as fractions of one, which stand for numbers from −1 to 1.
// ⚠ A mesh that states no normal is fed one of nought, which the program takes as none and lights by the way each triangle faces.
pub(super) fn read_as(layout: &VertexLayout) -> (Matched, bool) {
    let mut read = matched(layout, &INPUTS);
    if let Some(fed) = read.defaults.iter().find(|a| a.shader_location == NORMAL) {
        let at = fed.offset as usize;
        read.default_bytes[at..at + 16].fill(0);
    }
    use wgpu::VertexFormat as V;
    let unit = read.attributes.iter().any(|a| {
        let fractions = matches!(
            a.format,
            V::Unorm8x4 | V::Unorm8x2 | V::Unorm16 | V::Unorm16x2
        );
        a.shader_location == NORMAL && fractions
    });
    (read, unit)
}

impl Pipelines {
    /// What the pipelines for a viewport whose colour target is of `colour_format` are made of, with the layouts of its camera and of its materials; `tabled` where the materials are bound as a table.
    pub(super) fn new(
        device: &wgpu::Device,
        camera: &wgpu::BindGroupLayout,
        (materials, tabled): (&wgpu::BindGroupLayout, bool),
        colour_format: wgpu::TextureFormat,
    ) -> Self {
        let shader = crate::plain::module(device, tabled);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewport-world-pipeline-layout"),
            bind_group_layouts: &[Some(camera), Some(materials)],
            immediate_size: 0,
        });
        let pick = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewport-world-pick-shader"),
            source: wgpu::ShaderSource::Wgsl(super::shader::pick_shader().into()),
        });
        let refused = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewport-world-refused-shader"),
            source: wgpu::ShaderSource::Wgsl(super::shader::refused_shader().into()),
        });
        let seen = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewport-world-pick-pipeline-layout"),
            bind_group_layouts: &[Some(camera)],
            immediate_size: 0,
        });
        Self {
            shader,
            pick,
            refused,
            layout,
            seen,
            colour_format,
            lines: (device.features()).contains(wgpu::Features::POLYGON_MODE_LINE),
        }
    }

    /// The pipelines that draw meshes laid out as `layout`.
    pub(super) fn laid(&self, device: &wgpu::Device, layout: &VertexLayout) -> Laid {
        let (read, unit) = read_as(layout);
        let vertex = match unit {
            true => "vs_world_unit",
            false => "vs_world",
        };
        // The mesh's own buffer, then the frame's instances, then what feeds the inputs the mesh lacks.
        let placed = wgpu::vertex_attr_array![
            5 => Float32x4,
            6 => Float32x4,
            7 => Float32x4,
            8 => Float32x4,
            // The record of its material, which only the program that reads a table takes
            12 => Uint32,
        ];
        let mut buffers = read.buffers();
        buffers.insert(
            1,
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Placed>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &placed,
            },
        );
        // The depth of the viewport, where the nearer a surface the greater its depth
        let build = |label: &str,
                     fragment: &str,
                     polygon_mode: wgpu::PolygonMode,
                     blend: Option<wgpu::BlendState>,
                     (write, bias): (bool, wgpu::DepthBiasState)| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&self.layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &buffers,
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    polygon_mode,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_STENCIL_FORMAT,
                    depth_write_enabled: Some(write),
                    depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                    stencil: wgpu::StencilState::default(),
                    bias,
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: self.colour_format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let (fill, line) = (wgpu::PolygonMode::Fill, wgpu::PolygonMode::Line);
        let written = (true, wgpu::DepthBiasState::default());
        let over = Some(wgpu::BlendState::ALPHA_BLENDING);

        // In the order of `WorldBucket`: opaque, cutout, decal, blend.
        let material = [
            Some(build(
                "viewport-world-pipeline",
                "fs_world_material",
                fill,
                None,
                written,
            )),
            Some(build(
                "viewport-world-cutout-pipeline",
                "fs_world_cutout",
                fill,
                None,
                written,
            )),
            Some(build(
                "viewport-world-decal-pipeline",
                "fs_world_blend",
                fill,
                over,
                (false, DECAL_BIAS),
            )),
            Some(build(
                "viewport-world-blend-pipeline",
                "fs_world_blend",
                fill,
                over,
                (false, wgpu::DepthBiasState::default()),
            )),
        ];
        // A decal has no surface of its own to show with no map; the other buckets are drawn alike.
        let solid = Some(build(
            "viewport-world-solid-pipeline",
            "fs_world_solid",
            fill,
            None,
            written,
        ));
        let solid = [solid.clone(), solid.clone(), None, solid];
        let wire = (self.lines).then(|| {
            build(
                "viewport-world-wire-pipeline",
                "fs_world_wire",
                line,
                None,
                written,
            )
        });
        let wire = [wire.clone(), wire.clone(), None, wire];

        // ⚠ Held in front as a decal is: the overlay's stage and the world's place a vertex by the same arithmetic, which two programs are not bound to round alike.
        let mark = |label: &str, module: &wgpu::ShaderModule| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&self.seen),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &buffers,
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_STENCIL_FORMAT,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: DECAL_BIAS,
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: self.colour_format,
                        blend: over,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let picked = mark("viewport-world-pick-pipeline", &self.pick);
        let refused = mark("viewport-world-refused-pipeline", &self.refused);
        let defaults = (!read.default_bytes.is_empty()).then(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("viewport-world-defaults"),
                contents: &read.default_bytes,
                usage: wgpu::BufferUsages::VERTEX,
            })
        });
        Laid {
            solid,
            material,
            wire,
            picked,
            refused,
            defaults,
        }
    }
}
