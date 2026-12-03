//! The steps a GTA VI frame takes beside its lighting by the game's own programs, each
//! translated: a compute program dispatched over the textures and buffers the frame keeps for
//! it, or a pass of two stages drawn over the whole of a target.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use naga::ShaderStage;

use super::frame_light::checked;
use super::shared::Made;
use super::{bind, layout_of, Feed, FrameFeed, MeshletError, GROUPS};
use crate::game_shaders::kept_dx12;
use crate::game_shaders::pipeline::entry_of;

/// A compute program as the binder fed it: its bindings in group 0 and its arrays in group 2,
/// with what fills each binding.
#[derive(Debug, Clone)]
pub struct FrameComputeStages {
    pub module: Arc<naga::Module>,
    pub feeds: BTreeMap<(u32, u32), Feed>,
}

/// A compute program built for a device: the stage as it runs, the layout of each group and
/// the pipeline.
pub struct FrameCompute {
    module: naga::Module,
    layouts: Vec<Option<wgpu::BindGroupLayout>>,
    pipeline: wgpu::ComputePipeline,
    feeds: BTreeMap<(u32, u32), Feed>,
}

/// The groups a step is bound to a frame by.
pub(super) type StepGroups = Vec<(u32, wgpu::BindGroup)>;

impl FrameCompute {
    /// The program of `stages` built for `device`; `Err` says why it has none, the device's
    /// own refusal among them.
    pub fn build(device: &wgpu::Device, stages: &FrameComputeStages) -> Result<Self, MeshletError> {
        checked(device, &|| Self::made(device, stages))
    }

    fn made(device: &wgpu::Device, stages: &FrameComputeStages) -> Result<Self, MeshletError> {
        let mut module = (*stages.module).clone();
        if device.adapter_info().backend == wgpu::Backend::Dx12 {
            kept_dx12::typed_literals(&mut module);
        }
        // A compute stage's groups are those of a pass's first stage: its own, then its arrays.
        let mut layouts = Vec::new();
        for group in 0..GROUPS {
            layouts.push(match group % 2 {
                0 => layout_of(device, &module, group, wgpu::ShaderStages::COMPUTE)?,
                _ => None,
            });
        }
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("frame-compute"),
            bind_group_layouts: &layouts.iter().map(Option::as_ref).collect::<Vec<_>>(),
            immediate_size: 0,
        });
        let entry = entry_of(&module, ShaderStage::Compute)?;
        // ponytail: wgpu compiles the stage on every backend; Direct3D 12 keeps none of it
        // between sessions as it keeps a drawn pass's. Keep it when a compute stage is slow to
        // compile there.
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("frame-compute"),
            source: wgpu::ShaderSource::Naga(Cow::Owned(module.clone())),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("frame-compute"),
            layout: Some(&layout),
            module: &shader,
            entry_point: Some(&entry.name),
            compilation_options: Default::default(),
            cache: None,
        });
        Ok(Self {
            module,
            layouts,
            pipeline,
            feeds: stages.feeds.clone(),
        })
    }

    /// The groups the program runs with: each binding filled by its feed, and by what `held`
    /// gives where the frame keeps what the feed names. A texture the program writes must be
    /// one `held` gives.
    pub(super) fn bind(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        held: &dyn Fn(FrameFeed) -> Option<Feed>,
        made: &mut Made,
    ) -> Result<StepGroups, MeshletError> {
        let feeds = handed(&self.feeds, held);
        let mut groups = Vec::new();
        for (group, layout) in (0..).zip(&self.layouts) {
            let Some(layout) = layout else {
                continue;
            };
            let bound = bind(device, queue, &self.module, group, layout, &feeds, made)?;
            groups.push((group, bound.group));
        }
        Ok(groups)
    }

    /// Run the program with `groups` over `count` groups of threads along each axis, in a pass
    /// of its own.
    pub(super) fn dispatch(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        groups: &StepGroups,
        count: [u32; 3],
    ) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("frame-compute"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        for (group, bound) in groups {
            pass.set_bind_group(*group, bound, &[]);
        }
        pass.dispatch_workgroups(count[0], count[1], count[2]);
    }
}

/// `feeds` with each one the frame fills given what `held` hands for it, where it hands any.
fn handed(
    feeds: &BTreeMap<(u32, u32), Feed>,
    held: &dyn Fn(FrameFeed) -> Option<Feed>,
) -> BTreeMap<(u32, u32), Feed> {
    let mut feeds = feeds.clone();
    for feed in feeds.values_mut() {
        if let Feed::Frame(frame) = feed {
            if let Some(held) = held(*frame) {
                *feed = held;
            }
        }
    }
    feeds
}

/// The two stages of a pass as the binder linked them, the vertex stage's bindings in group 0
/// and the pixel stage's in group 1, with what fills each binding. The vertex stage takes the
/// corners of a triangle that covers the target, two floats a corner, at location nought.
#[derive(Debug, Clone)]
pub struct FrameDrawStages {
    pub vertex: Arc<naga::Module>,
    pub fragment: Arc<naga::Module>,
    pub feeds: BTreeMap<(u32, u32), Feed>,
}

/// A pass built for a device: the stages as they are drawn, the layout of each group and the
/// pipeline, which writes one target and tests no depth.
pub struct FrameDraw {
    vertex: naga::Module,
    fragment: naga::Module,
    layouts: Vec<Option<wgpu::BindGroupLayout>>,
    pipeline: wgpu::RenderPipeline,
    feeds: BTreeMap<(u32, u32), Feed>,
}

impl FrameDraw {
    /// The pass of `stages` built for `device` to write a target of `format`; `Err` says why
    /// it has none, the device's own refusal among them.
    pub fn build(
        device: &wgpu::Device,
        stages: &FrameDrawStages,
        format: wgpu::TextureFormat,
    ) -> Result<Self, MeshletError> {
        checked(device, &|| Self::made(device, stages, format))
    }

    fn made(
        device: &wgpu::Device,
        stages: &FrameDrawStages,
        format: wgpu::TextureFormat,
    ) -> Result<Self, MeshletError> {
        let (mut vertex, mut fragment) = ((*stages.vertex).clone(), (*stages.fragment).clone());
        if device.adapter_info().backend == wgpu::Backend::Dx12 {
            kept_dx12::typed_literals(&mut vertex);
            kept_dx12::typed_literals(&mut fragment);
        }
        let mut layouts = Vec::new();
        for group in 0..GROUPS {
            let (module, visibility) = match group % 2 {
                0 => (&vertex, wgpu::ShaderStages::VERTEX),
                _ => (&fragment, wgpu::ShaderStages::FRAGMENT),
            };
            layouts.push(layout_of(device, module, group, visibility)?);
        }
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("frame-draw"),
            bind_group_layouts: &layouts.iter().map(Option::as_ref).collect::<Vec<_>>(),
            immediate_size: 0,
        });
        let shader =
            |module: &naga::Module| kept_dx12::shader(device, module, (&vertex, &fragment));
        let vertex_entry = entry_of(&vertex, ShaderStage::Vertex)?;
        let fragment_entry = entry_of(&fragment, ShaderStage::Fragment)?;
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("frame-draw"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader(&vertex),
                entry_point: Some(&vertex_entry.name),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2],
                }],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader(&fragment),
                entry_point: Some(&fragment_entry.name),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        Ok(Self {
            vertex,
            fragment,
            layouts,
            pipeline,
            feeds: stages.feeds.clone(),
        })
    }

    /// The groups the pass draws with, as [`FrameCompute::bind`] makes a compute program's.
    pub(super) fn bind(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        held: &dyn Fn(FrameFeed) -> Option<Feed>,
        made: &mut Made,
    ) -> Result<StepGroups, MeshletError> {
        let feeds = handed(&self.feeds, held);
        let mut groups = Vec::new();
        for (group, layout) in (0..).zip(&self.layouts) {
            let Some(layout) = layout else {
                continue;
            };
            let module = match group % 2 {
                0 => &self.vertex,
                _ => &self.fragment,
            };
            let bound = bind(device, queue, module, group, layout, &feeds, made)?;
            groups.push((group, bound.group));
        }
        Ok(groups)
    }

    /// Draw the pass with `groups` over the whole of `target`, by the three `corners`, in a
    /// pass of its own.
    pub(super) fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        groups: &StepGroups,
        target: &wgpu::TextureView,
        corners: &wgpu::Buffer,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("frame-draw"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        for (group, bound) in groups {
            pass.set_bind_group(*group, bound, &[]);
        }
        pass.set_vertex_buffer(0, corners.slice(..));
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::super::Held;
    use super::*;
    use crate::game_shaders::frame::read_back;
    use crate::game_shaders::targets::render_target;

    /// A compute stage of the shape a translated one has: constants, a texture it loads, a
    /// buffer its threads add to and a texture it writes, each thread at its own texel.
    const STAGE: &str = "
@group(0) @binding(0) var<uniform> cb0_: array<vec4<u32>, 1>;
@group(0) @binding(1) var tex0_: texture_2d<f32>;
@group(0) @binding(2) var<storage, read_write> buf0_: array<atomic<u32>>;
@group(0) @binding(3) var target0_: texture_storage_2d<rgba16float, write>;
@compute @workgroup_size(4, 4, 1)
fn main(@builtin(local_invocation_id) thread: vec3<u32>, @builtin(workgroup_id) group: vec3<u32>) {
    let at = vec2<i32>(group.xy * 4u + thread.xy);
    let read = textureLoad(tex0_, at, 0);
    atomicAdd(&buf0_[group.x], cb0_[0].y);
    textureStore(target0_, at, read * bitcast<f32>(cb0_[0].x));
}";
    const SIZE: u32 = 8;
    const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

    /// The bytes `buffer` holds on the device.
    fn words_of(device: &wgpu::Device, queue: &wgpu::Queue, buffer: &wgpu::Buffer) -> Vec<u8> {
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: buffer.size(),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(buffer, 0, &read, 0, buffer.size());
        queue.submit([encoder.finish()]);
        let slice = read.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        slice.get_mapped_range().to_vec()
    }

    fn stages(feeds: BTreeMap<(u32, u32), Feed>) -> FrameComputeStages {
        FrameComputeStages {
            module: Arc::new(naga::front::wgsl::parse_str(STAGE).expect("the WGSL parses")),
            feeds,
        }
    }

    #[cfg_attr(
        not(feature = "gpu-tests"),
        ignore = "needs a GPU adapter: acquisition can hang, not just fail"
    )]
    #[test]
    fn a_compute_stage_writes_the_texture_and_the_buffer_the_frame_keeps_for_it() {
        let Some((device, queue)) = super::super::tests::gpu("a_compute_stage_writes") else {
            return;
        };
        let copied = wgpu::TextureUsages::COPY_DST;
        let read = render_target(&device, "read", (SIZE, SIZE), FORMAT, copied);
        let half = or_io::half::f32_to_half(0.5).to_le_bytes();
        let texels: Vec<u8> = (0..SIZE * SIZE * 4).flat_map(|_| half).collect();
        queue.write_texture(
            read.texture().as_image_copy(),
            &texels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SIZE * 8),
                rows_per_image: None,
            },
            read.texture().size(),
        );
        let usage = wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC;
        let written = render_target(&device, "written", (SIZE, SIZE), FORMAT, usage);
        let counts = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("counts"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        // The constants: a scale of three, and seven a thread.
        let mut constants = 3.0f32.to_le_bytes().to_vec();
        constants.extend(7u32.to_le_bytes());
        let feeds = BTreeMap::from([
            ((0, 0), Feed::Bytes(constants)),
            ((0, 1), Feed::Held(Held::View(read))),
            ((0, 2), Feed::Frame(FrameFeed::Kept(1))),
            ((0, 3), Feed::Frame(FrameFeed::Kept(2))),
        ]);
        let step = FrameCompute::build(&device, &stages(feeds)).expect("the stage builds");
        let held = |frame: FrameFeed| match frame {
            FrameFeed::Kept(1) => Some(Feed::Held(Held::Buffer(counts.clone()))),
            FrameFeed::Kept(2) => Some(Feed::Held(Held::View(written.clone()))),
            _ => None,
        };
        let mut made = Made::default();
        let groups = (step.bind(&device, &queue, &held, &mut made)).expect("the stage binds");
        let mut encoder = device.create_command_encoder(&Default::default());
        step.dispatch(&mut encoder, &groups, [2, 2, 1]);
        queue.submit([encoder.finish()]);
        // Every texel holds what it read times the scale.
        let shown = read_back(&device, &queue, written.texture(), FORMAT, SIZE);
        let (halves, _) = shown.bytes.as_chunks::<2>();
        assert_eq!(halves.len(), (SIZE * SIZE * 4) as usize);
        for half in halves {
            assert_eq!(or_io::half::half_to_f32(u16::from_le_bytes(*half)), 1.5);
        }
        // Each column of groups counted its two groups of sixteen threads, seven a thread.
        let counted = words_of(&device, &queue, &counts);
        let (words, _) = counted.as_chunks::<4>();
        let words: Vec<u32> = words.iter().map(|w| u32::from_le_bytes(*w)).collect();
        assert_eq!(words, [2 * 16 * 7, 2 * 16 * 7, 0, 0]);
    }

    #[cfg_attr(
        not(feature = "gpu-tests"),
        ignore = "needs a GPU adapter: acquisition can hang, not just fail"
    )]
    #[test]
    fn a_texture_a_stage_writes_that_the_frame_keeps_none_for_is_refused() {
        let Some((device, queue)) = super::super::tests::gpu("a_texture_a_stage_writes") else {
            return;
        };
        let step = FrameCompute::build(&device, &stages(BTreeMap::new())).expect("it builds");
        let bound = step.bind(&device, &queue, &|_| None, &mut Made::default());
        assert_eq!(
            bound.err().map(|e| e.to_string()).as_deref(),
            Some(super::super::NOTHING_KEPT)
        );
    }
}
