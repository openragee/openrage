//! The pipelines the world is drawn with: one for each bucket in each plain mode.

use crate::game_shaders::deferred::DEPTH_STENCIL_FORMAT;
use crate::viewport::MeshVertex;

use super::shader::WORLD_SHADER;
use super::{Placed, WorldBucket};

/// A [`MeshVertex`] as the world reads it: its position, its normal and its first texture coordinate.
pub(super) const WORLD_VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![
    0 => Float32x3,
    1 => Float32x3,
    2 => Float32x2,
];

/// The pipeline of each bucket a mode draws, by the bucket's place in the order they draw; none where the mode does not draw it.
pub(super) type ByBucket = [Option<wgpu::RenderPipeline>; WorldBucket::COUNT];

/// Into the viewport's own colour and depth, lit as the plain modes light a surface.
pub(super) struct Pipelines {
    /// Each surface with no map.
    pub(super) solid: ByBucket,
    /// Each surface with its colour map.
    pub(super) material: ByBucket,
    /// Each triangle as its three edges; none on a device that draws no triangle as lines.
    pub(super) wire: ByBucket,
    /// What a person picked, in a flat tint over the surface the frame drew of it.
    pub(super) picked: wgpu::RenderPipeline,
}

/// How far a decal is held in front of the surface it lies on: in the least steps of the depth target, and by how steeply it meets the view. The nearer a surface the greater its depth, so it is held nearer by adding.
const DECAL_BIAS: wgpu::DepthBiasState = wgpu::DepthBiasState {
    constant: 16,
    slope_scale: 1.0,
    clamp: 0.0,
};

impl Pipelines {
    /// The pipelines for a viewport whose colour target is of `colour_format`, with the layouts of its camera and of its materials; `tabled` where the materials are bound as a table.
    pub(super) fn new(
        device: &wgpu::Device,
        camera: &wgpu::BindGroupLayout,
        (materials, tabled): (&wgpu::BindGroupLayout, bool),
        colour_format: wgpu::TextureFormat,
    ) -> Self {
        let source = match tabled {
            true => super::shader::tabled(),
            false => WORLD_SHADER.to_string(),
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewport-world-shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewport-world-pipeline-layout"),
            bind_group_layouts: &[Some(camera), Some(materials)],
            immediate_size: 0,
        });
        let buffers = [
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<MeshVertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &WORLD_VERTEX_ATTRIBUTES,
            },
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Placed>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![
                    5 => Float32x4,
                    6 => Float32x4,
                    7 => Float32x4,
                    8 => Float32x4,
                    // The record of its material, which only the program that reads a table takes
                    12 => Uint32,
                ],
            },
        ];
        // The depth of the viewport, where the nearer a surface the greater its depth
        let build = |label: &str,
                     fragment: &str,
                     polygon_mode: wgpu::PolygonMode,
                     blend: Option<wgpu::BlendState>,
                     (write, bias): (bool, wgpu::DepthBiasState)| {
            Some(
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_main"),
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
                        module: &shader,
                        entry_point: Some(fragment),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: colour_format,
                            blend,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    multiview_mask: None,
                    cache: None,
                }),
            )
        };
        let (fill, line) = (wgpu::PolygonMode::Fill, wgpu::PolygonMode::Line);
        let written = (true, wgpu::DepthBiasState::default());
        let over = Some(wgpu::BlendState::ALPHA_BLENDING);

        // In the order of `WorldBucket`: opaque, cutout, decal, blend.
        let material = [
            build(
                "viewport-world-pipeline",
                "fs_material",
                fill,
                None,
                written,
            ),
            build(
                "viewport-world-cutout-pipeline",
                "fs_material_cutout",
                fill,
                None,
                written,
            ),
            build(
                "viewport-world-decal-pipeline",
                "fs_material_blend",
                fill,
                over,
                (false, DECAL_BIAS),
            ),
            build(
                "viewport-world-blend-pipeline",
                "fs_material_blend",
                fill,
                over,
                (false, wgpu::DepthBiasState::default()),
            ),
        ];
        // A decal has no surface of its own to show with no map.
        let solid = || {
            build(
                "viewport-world-solid-pipeline",
                "fs_solid",
                fill,
                None,
                written,
            )
        };
        let solid = [solid(), solid(), None, solid()];
        let lines = (device.features()).contains(wgpu::Features::POLYGON_MODE_LINE);
        let wire = || {
            lines
                .then(|| {
                    build(
                        "viewport-world-wire-pipeline",
                        "fs_wire",
                        line,
                        None,
                        written,
                    )
                })
                .flatten()
        };
        let wire = [wire(), wire(), None, wire()];

        let pick = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewport-world-pick-shader"),
            source: wgpu::ShaderSource::Wgsl(super::shader::pick_shader().into()),
        });
        let seen = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewport-world-pick-pipeline-layout"),
            bind_group_layouts: &[Some(camera)],
            immediate_size: 0,
        });
        // ⚠ Held in front as a decal is: the overlay's stage and the world's place a vertex by the same arithmetic, which two programs are not bound to round alike.
        let picked = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewport-world-pick-pipeline"),
            layout: Some(&seen),
            vertex: wgpu::VertexState {
                module: &pick,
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
                module: &pick,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: colour_format,
                    blend: over,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        Self {
            solid,
            material,
            wire,
            picked,
        }
    }
}
