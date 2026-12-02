//! The shares of a frame the game's meter is told to leave out, stated so that it takes the
//! frame's surfaces alone.
//!
//! ⚠ The editor's own, and an input of the meter's, not the game's: the game meters a frame
//! that a world and a sky fill. A model stands alone in its frame, and the pixels nothing covers
//! hold no light: they are the darkest there are, so the meter leaves them out first when their
//! share is added to the share of lowlights it is told, and the two shares a cycle states are
//! then taken of the surfaces alone. Left in, a model that fills a fifth of its frame is
//! exposed for the emptiness round it.

/// Counts the pixels neither a deferred surface (depth > 0) nor a forward surface (lit RGB > 0)
/// covered, then writes the two shares into the meter's constants: the brightest's at float 16,
/// the darkest's at float 17.
const SHARES: &str = "
@group(0) @binding(0) var depth: texture_depth_2d;
@group(0) @binding(1) var<storage, read_write> empty: atomic<u32>;
@group(0) @binding(2) var<storage, read_write> meter: array<f32, 60>;
// The shares a cycle states: the brightest's, then the darkest's.
@group(0) @binding(3) var<uniform> stated: vec4<f32>;
@group(0) @binding(4) var lit: texture_2d<f32>;

var<workgroup> local_empty: atomic<u32>;

@compute @workgroup_size(16, 16)
fn counted(
    @builtin(global_invocation_id) at: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    if li == 0u {
        atomicStore(&local_empty, 0u);
    }
    workgroupBarrier();
    let size = textureDimensions(depth);
    if all(at.xy < size) && textureLoad(depth, vec2<i32>(at.xy), 0) <= 0.0 {
        let colour = textureLoad(lit, vec2<i32>(at.xy), 0).rgb;
        if max(colour.r, max(colour.g, colour.b)) <= 0.0 {
            atomicAdd(&local_empty, 1u);
        }
    }
    workgroupBarrier();
    if li == 0u {
        let n = atomicLoad(&local_empty);
        if n > 0u {
            atomicAdd(&empty, n);
        }
    }
}

@compute @workgroup_size(1)
fn written() {
    let size = textureDimensions(depth);
    let none = f32(atomicExchange(&empty, 0u)) / f32(size.x * size.y);
    meter[16] = stated.x * (1.0 - none);
    meter[17] = none + stated.y * (1.0 - none);
}";

/// The layout and compute pipelines shared across scenes on one device.
pub(super) struct CoveredPipelines {
    layout: wgpu::BindGroupLayout,
    counts: wgpu::ComputePipeline,
    shares: wgpu::ComputePipeline,
}

impl CoveredPipelines {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("frame-covered"),
            source: wgpu::ShaderSource::Wgsl(SHARES.into()),
        });
        let buffer = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let written = wgpu::BufferBindingType::Storage { read_only: false };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frame-covered"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                buffer(1, written),
                buffer(2, written),
                buffer(3, wgpu::BufferBindingType::Uniform),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let pipelines = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("frame-covered"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("frame-covered"),
                layout: Some(&pipelines),
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let counts = pipeline("counted");
        let shares = pipeline("written");
        Self {
            layout,
            counts,
            shares,
        }
    }
}

/// The count and the write bound to a scene's depth, lit frame and meter constants.
pub(super) struct Covered {
    counts: wgpu::ComputePipeline,
    shares: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    stated: wgpu::Buffer,
    size: (u32, u32),
}

impl Covered {
    /// For the `depth` and `lit` frame of `size`, writing into `meter`, the meter's constants,
    /// which is bound here as a buffer a stage writes.
    pub(super) fn new_with(
        device: &wgpu::Device,
        pipelines: &CoveredPipelines,
        depth: &wgpu::TextureView,
        lit: &wgpu::TextureView,
        meter: &wgpu::Buffer,
        size: (u32, u32),
    ) -> Self {
        let held = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("frame-covered"),
                size: 16,
                usage,
                mapped_at_creation: false,
            })
        };
        let empty = held(wgpu::BufferUsages::STORAGE);
        let stated = held(wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        fn entry(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry {
                binding,
                resource: buffer.as_entire_binding(),
            }
        }
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame-covered"),
            layout: &pipelines.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                entry(1, &empty),
                entry(2, meter),
                entry(3, &stated),
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(lit),
                },
            ],
        });
        Self {
            counts: pipelines.counts.clone(),
            shares: pipelines.shares.clone(),
            group,
            stated,
            size,
        }
    }

    #[cfg(test)]
    pub(super) fn new(
        device: &wgpu::Device,
        depth: &wgpu::TextureView,
        lit: &wgpu::TextureView,
        meter: &wgpu::Buffer,
        size: (u32, u32),
    ) -> Self {
        let pipelines = CoveredPipelines::new(device);
        Self::new_with(device, &pipelines, depth, lit, meter, size)
    }

    /// State the shares of the brightest and of the darkest pixels a cycle has the meter leave out.
    pub(super) fn write(&self, queue: &wgpu::Queue, highlights: f32, lowlights: f32) {
        let stated = [highlights, lowlights, 0.0, 0.0];
        queue.write_buffer(&self.stated, 0, bytemuck::bytes_of(&stated));
    }

    /// Count the frame's empty pixels and write the shares, in one pass, before the meter runs.
    pub(super) fn record(&self, encoder: &mut wgpu::CommandEncoder) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("frame-covered"),
            timestamp_writes: None,
        });
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_pipeline(&self.counts);
        pass.dispatch_workgroups(self.size.0.div_ceil(16), self.size.1.div_ceil(16), 1);
        pass.set_pipeline(&self.shares);
        pass.dispatch_workgroups(1, 1, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_parses_and_adds_the_empty_share_to_the_darkest_alone() {
        let module = naga::front::wgsl::parse_str(SHARES).map_err(|e| e.emit_to_string(SHARES));
        assert!(module.is_ok(), "{}", module.err().unwrap_or_default());
        assert!(SHARES.contains("meter[17] = none + stated.y * (1.0 - none)"));
        assert!(SHARES.contains("meter[16] = stated.x * (1.0 - none)"));
    }

    /// The two shares written for a frame of 40 by 24 whose every pixel holds the depth `far` and
    /// lit colour `lit_colour`.
    fn shares_at(far: f32, lit_colour: wgpu::Color) -> Option<[f32; 2]> {
        let (device, queue) = super::super::tests::gpu("the_shares_the_meter_leaves_out")?;
        let size = (40u32, 24u32);
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: super::super::DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth = depth.create_view(&Default::default());
        let lit = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: super::super::forward::LIT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let lit = lit.create_view(&Default::default());
        let meter = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 240,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let covered = Covered::new(&device, &depth, &lit, &meter, size);
        covered.write(&queue, 0.2, 0.3);
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &lit,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(lit_colour),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(far),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        covered.record(&mut encoder);
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 8,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_buffer_to_buffer(&meter, 64, &read, 0, 8);
        queue.submit([encoder.finish()]);
        let slice = read.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let floats: [f32; 2] = bytemuck::pod_read_unaligned(&slice.get_mapped_range());
        Some(floats)
    }

    #[cfg_attr(
        not(feature = "gpu-tests"),
        ignore = "needs a GPU adapter: acquisition can hang, not just fail"
    )]
    #[test]
    fn a_frame_surfaces_fill_keeps_the_stated_shares_and_an_empty_one_is_left_out_whole() {
        // Every pixel a surface's: the cycle's own shares, the brightest's first.
        let Some(filled) = shares_at(0.5, wgpu::Color::TRANSPARENT) else {
            return;
        };
        // A device rounds the last bit of a share its own way: Metal gives -1e-8 where another gives nought.
        let near = |got: [f32; 2], want: [f32; 2]| {
            assert!(
                (got[0] - want[0]).abs() < 1e-6 && (got[1] - want[1]).abs() < 1e-6,
                "{got:?} is not {want:?}"
            );
        };
        near(filled, [0.2, 0.3]);
        // Forward-only lit pixel with empty depth is counted as covered too.
        let forward_only = shares_at(0.0, wgpu::Color::WHITE).expect("the device was there");
        near(forward_only, [0.2, 0.3]);
        // No pixel a surface's: every one is left out as the darkest.
        let empty = shares_at(0.0, wgpu::Color::TRANSPARENT).expect("the device was there");
        near(empty, [0.0, 1.0]);
    }
}
