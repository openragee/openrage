//! The frame lit by the game's own lighting program: its full-screen vertex program and the
//! program that lights the standard material's pixels from the deferred targets, translated,
//! drawn into the lit frame before the editor's lighting, which then leaves those pixels alone.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::{Mat4, Vec3};
use naga::ShaderStage;

use super::forward::LIT;
use super::forward_frame::{ambient_slices, halves, write_halves};
use super::shared::Made;
use super::{bind, required_in, Feed, FrameFeed, Held, Lighting, MeshletScene, DEPTH, GROUPS};
use crate::game_shaders::bindings::Resource;
use crate::game_shaders::kept_dx12;
use crate::game_shaders::pipeline::{entry_of, position_w_as_direct3d};

/// The two stages of a lighting pass as the binder linked them, the vertex stage's bindings in
/// group 0 and the pixel stage's in group 1, with what fills each binding.
#[derive(Debug, Clone)]
pub struct FrameLightStages {
    pub vertex: Arc<naga::Module>,
    pub fragment: Arc<naga::Module>,
    pub feeds: BTreeMap<(u32, u32), Feed>,
    /// The pass that bakes the falloff table, where one is translated: a vertex stage that
    /// covers the target and gives each texel's place, and the game's program, linked.
    pub falloff: Option<(Arc<naga::Module>, Arc<naga::Module>)>,
}

/// A lighting pass built for a device: the stages as they are drawn, the layout of each group
/// and the pipeline.
pub struct FrameLightPass {
    vertex: naga::Module,
    fragment: naga::Module,
    layouts: Vec<Option<wgpu::BindGroupLayout>>,
    pipeline: wgpu::RenderPipeline,
    feeds: BTreeMap<(u32, u32), Feed>,
    /// The falloff table as the game's own program baked it, where its pass was handed.
    falloff: Option<wgpu::TextureView>,
}

/// The falloff table's texels across and down, and its format: two channels of half floats.
const FALLOFF: (u32, u32) = (127, 128);
const FALLOFF_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;

/// The falloff table: the two `stages` of its pass drawn once over a target of its size.
fn baked(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    stages: &(Arc<naga::Module>, Arc<naga::Module>),
) -> Result<wgpu::TextureView, String> {
    let (mut vertex, mut fragment) = ((*stages.0).clone(), (*stages.1).clone());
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
        layouts.push(super::layout_of(device, module, group, visibility)?);
    }
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("frame-light-falloff"),
        bind_group_layouts: &layouts.iter().map(Option::as_ref).collect::<Vec<_>>(),
        immediate_size: 0,
    });
    let shader = |module: &naga::Module| kept_dx12::shader(device, module, (&vertex, &fragment));
    let vertex_entry = entry_of(&vertex, ShaderStage::Vertex).map_err(|e| e.to_string())?;
    let fragment_entry = entry_of(&fragment, ShaderStage::Fragment).map_err(|e| e.to_string())?;
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("frame-light-falloff"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader(&vertex),
            entry_point: Some(&vertex_entry.name),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader(&fragment),
            entry_point: Some(&fragment_entry.name),
            compilation_options: Default::default(),
            targets: &[Some(FALLOFF_FORMAT.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let mut made = Made::default();
    let mut groups = Vec::new();
    for (group, layout) in (0..).zip(&layouts) {
        let Some(layout) = layout else {
            continue;
        };
        let module = match group % 2 {
            0 => &vertex,
            _ => &fragment,
        };
        let noughts = BTreeMap::new();
        let bound = bind(device, queue, module, group, layout, &noughts, &mut made)?;
        groups.push((group, bound.group));
    }
    let table = crate::game_shaders::targets::render_target(
        device,
        "frame-light-falloff",
        FALLOFF,
        FALLOFF_FORMAT,
        wgpu::TextureUsages::COPY_SRC,
    );
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("frame-light-falloff"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &table,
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
        pass.set_pipeline(&pipeline);
        for (group, bound) in &groups {
            pass.set_bind_group(*group, bound, &[]);
        }
        pass.draw(0..3, 0..1);
    }
    queue.submit([encoder.finish()]);
    let read = crate::game_shaders::frame::read_back(
        device,
        queue,
        table.texture(),
        FALLOFF_FORMAT,
        FALLOFF.0,
    );
    // Its first channel on the last row read back, a small disc's: nought where the light stands
    // behind the surface, at the left, and near one where the surface faces it, at the right.
    let front = |x: u32| {
        let at = (((FALLOFF.0 - 1) * FALLOFF.0 + x) * 4) as usize;
        or_io::half::half_to_f32(u16::from_le_bytes([read.bytes[at], read.bytes[at + 1]]))
    };
    match front(0) == 0.0 && front(FALLOFF.0 - 1) > 0.9 {
        true => Ok(table),
        false => Err("the falloff table the game's program baked holds no falloff".to_string()),
    }
}

/// The bytes of the view's record a lighting program reads.
const VIEW_RECORD: usize = 288;
// Where it holds the three rows that take `(x, y, 1)` of a pixel, each from -1 to 1 and y up,
// to the ray through it, the near and the far plane, and the frame's size and one over it.
const RAY_ROWS: usize = 0x10;
const PLANES: usize = 0x34;
const FRAME_SIZE: usize = 0x44;
/// The far plane stated for a view that has none: a depth of nought is then as good as endless.
const ENDLESS: f32 = 1.0e9;
/// The word of a cell that holds no light, which keeps the program from every local light.
const NO_LIGHT: u32 = u32::MAX;

/// The view's record for a frame of `size` drawn by `view_proj` from `eye`: a pixel's place is
/// its distance along the view's axis times its ray, about the eye, along the world's axes.
// ⚠ The program takes a depth `d` to the distance `n f / ((f - n) |d| + n)`: the nearest is
// one, as the targets' depth has it.
fn view_record(view_proj: Mat4, eye: Vec3, size: (u32, u32)) -> [u8; VIEW_RECORD] {
    let back = view_proj.inverse();
    let at = |x: f32, y: f32, depth: f32| back.project_point3(Vec3::new(x, y, depth));
    let (near, middle) = (at(0.0, 0.0, 1.0), at(0.0, 0.0, 0.5));
    let axis = (middle - near).try_normalize().unwrap_or(Vec3::NEG_Z);
    let along = |place: Vec3| (place - eye).dot(axis);
    let (n, half) = (along(near), along(middle));
    // The farthest plane is where a depth of nought lies; a view with none has it nowhere.
    let far = along(at(0.0, 0.0, 0.0));
    let f = match far.is_finite() && far > n {
        true => far.min(ENDLESS),
        false => ENDLESS,
    };
    let across = (at(1.0, 0.0, 0.5) - middle) / half;
    let up = (at(0.0, 1.0, 0.5) - middle) / half;
    let mut bytes = [0u8; VIEW_RECORD];
    let mut put = |at: usize, floats: &[f32]| {
        for (i, float) in floats.iter().enumerate() {
            bytes[at + 4 * i..at + 4 * i + 4].copy_from_slice(&float.to_le_bytes());
        }
    };
    for row in 0..3 {
        put(RAY_ROWS + 12 * row, &[across[row], up[row], axis[row]]);
    }
    put(PLANES, &[n, f]);
    let (width, height) = (size.0.max(1) as f32, size.1.max(1) as f32);
    put(FRAME_SIZE, &[width, height, 1.0 / width, 1.0 / height]);
    bytes
}

/// The layout of the group `module` reads as `group`, as [`super::layout_of`] makes it, but for
/// the depth and the mask, which no sampler filters: they are loaded a texel at a time.
fn layout_of(
    device: &wgpu::Device,
    module: &naga::Module,
    group: u32,
    visibility: wgpu::ShaderStages,
    feeds: &BTreeMap<(u32, u32), Feed>,
) -> Result<Option<wgpu::BindGroupLayout>, String> {
    let required = required_in(device, module, group)?;
    if required.is_empty() {
        return Ok(None);
    }
    let unfiltered = |binding: u32| {
        matches!(
            feeds.get(&(group, binding)),
            Some(Feed::Frame(FrameFeed::Depth | FrameFeed::SunMask))
        )
    };
    let entries: Vec<wgpu::BindGroupLayoutEntry> = (required.iter())
        .map(|(requirement, count)| {
            let mut entry = (requirement.resource).layout_entry(requirement.binding, visibility);
            entry.count = *count;
            if let (wgpu::BindingType::Texture { sample_type, .. }, true) =
                (&mut entry.ty, unfiltered(requirement.binding))
            {
                *sample_type = wgpu::TextureSampleType::Float { filterable: false };
            }
            entry
        })
        .collect();
    Ok(Some(device.create_bind_group_layout(
        &wgpu::BindGroupLayoutDescriptor {
            label: Some("frame-light"),
            entries: &entries,
        },
    )))
}

/// Why `device` binds too few sampled textures a stage for `fragment`; `None` where it has room.
fn too_many_textures(device: &wgpu::Device, fragment: &naga::Module) -> Option<String> {
    let required = crate::game_shaders::bindings::arrayed(fragment).ok()?;
    let textures = (required.iter())
        .filter(|(requirement, _)| matches!(requirement.resource, Resource::Texture { .. }))
        .count() as u32;
    let most = device.limits().max_sampled_textures_per_shader_stage;
    (textures > most).then(|| {
        format!(
            "the lighting program samples {textures} textures and the device binds {most} a stage"
        )
    })
}

impl FrameLightPass {
    /// The pass of `stages` built for `device`; `Err` says why it has none, the device's own
    /// refusal among them.
    // A scope is its thread's: nothing a frame draws meanwhile is taken for the pass's.
    pub fn build(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        stages: &FrameLightStages,
    ) -> Result<Self, String> {
        let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let started = std::time::Instant::now();
        let built = Self::made(device, queue, stages);
        let refused = pollster::block_on(validation.pop()).or(pollster::block_on(internal.pop()));
        tracing::info!(elapsed = ?started.elapsed(), refused = refused.is_some(), "GTA VI's lighting pass was built for the device");
        if kept_dx12::forget_handed(refused.is_some()) {
            return kept_dx12::without(|| Self::build(device, queue, stages));
        }
        match refused {
            Some(error) => Err(error.to_string()),
            None => built,
        }
    }

    fn made(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        stages: &FrameLightStages,
    ) -> Result<Self, String> {
        let backend = device.adapter_info().backend;
        let (mut vertex, mut fragment) = ((*stages.vertex).clone(), (*stages.fragment).clone());
        if let Some(file) = &super::aids().light {
            fragment = super::stage_of(file)?;
        }
        if let Some(why) = too_many_textures(device, &fragment) {
            return Err(why);
        }
        position_w_as_direct3d(&mut fragment, backend);
        if backend == wgpu::Backend::Dx12 {
            kept_dx12::typed_literals(&mut vertex);
            kept_dx12::typed_literals(&mut fragment);
        }
        let mut layouts = Vec::new();
        for group in 0..GROUPS {
            let (module, visibility) = match group % 2 {
                0 => (&vertex, wgpu::ShaderStages::VERTEX),
                _ => (&fragment, wgpu::ShaderStages::FRAGMENT),
            };
            layouts.push(layout_of(device, module, group, visibility, &stages.feeds)?);
        }
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("frame-light"),
            bind_group_layouts: &layouts.iter().map(Option::as_ref).collect::<Vec<_>>(),
            immediate_size: 0,
        });
        let shader =
            |module: &naga::Module| kept_dx12::shader(device, module, (&vertex, &fragment));
        let vertex_entry = entry_of(&vertex, ShaderStage::Vertex).map_err(|e| e.to_string())?;
        let fragment_entry =
            entry_of(&fragment, ShaderStage::Fragment).map_err(|e| e.to_string())?;
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("frame-light"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader(&vertex),
                entry_point: Some(&vertex_entry.name),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            // The game's triangle lies at the farthest depth with the draw's dwords at nought:
            // it passes where a surface was drawn in front of it, and nowhere else.
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            // The program's second target, which carries the matte light to the pass that blurs
            // skin, is drawn to nothing.
            fragment: Some(wgpu::FragmentState {
                module: &shader(&fragment),
                entry_point: Some(&fragment_entry.name),
                compilation_options: Default::default(),
                targets: &[Some(LIT.into())],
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
            falloff: (stages.falloff.as_ref())
                .map(|stages| baked(device, queue, stages))
                .transpose()?,
        })
    }
}

/// A lighting pass bound to a scene's targets, with what it holds of its own.
pub(super) struct Lit {
    pass: Arc<FrameLightPass>,
    groups: Vec<(u32, wgpu::BindGroup)>,
    /// The records and textures of the frame's light, written each time it moves.
    made: Made,
    view_record: wgpu::Buffer,
    mean_around: wgpu::Texture,
    size: (u32, u32),
}

/// A texture of one texel of `format` holding `bytes`, seen as `dimension`.
fn texel(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    format: wgpu::TextureFormat,
    dimension: wgpu::TextureDimension,
    bytes: &[u8],
) -> wgpu::TextureView {
    use wgpu::util::DeviceExt;
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("frame-light-texel"),
            size: wgpu::Extent3d::default(),
            mip_level_count: 1,
            sample_count: 1,
            dimension,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::default(),
        bytes,
    );
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

impl Lit {
    /// `pass` bound to what `scene` holds: its targets, its depth and its mask.
    fn bind(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pass: Arc<FrameLightPass>,
        scene: &MeshletScene,
    ) -> Result<Self, String> {
        let view_record = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame-light-view"),
            size: VIEW_RECORD as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mean_around = halves(device, "frame-light-around", 1);
        let view = |view: &wgpu::TextureView| Feed::Held(Held::View(view.clone()));
        let mut feeds = pass.feeds.clone();
        for feed in feeds.values_mut() {
            let Feed::Frame(frame) = feed else {
                continue;
            };
            *feed = match frame {
                FrameFeed::Target(at) => match scene.targets.get(usize::from(*at)) {
                    Some(Some(target)) => view(target),
                    _ => return Err(format!("the scene holds no target {at} to light")),
                },
                FrameFeed::Depth => view(&scene.depth),
                FrameFeed::SunMask => view(&scene.mask.roots),
                FrameFeed::ViewRecord => Feed::Held(Held::Buffer(view_record.clone())),
                FrameFeed::MeanAround => view(&mean_around.create_view(&Default::default())),
                // ponytail: with no table baked, one white texel, which lights a surface the
                // light stands behind as one that faces it.
                FrameFeed::Falloff => match &pass.falloff {
                    Some(table) => view(table),
                    None => Feed::Textures(vec![None]),
                },
                FrameFeed::NoLights => view(&texel(
                    device,
                    queue,
                    wgpu::TextureFormat::R32Uint,
                    wgpu::TextureDimension::D3,
                    &NO_LIGHT.to_le_bytes(),
                )),
                _ => continue,
            };
        }
        let mut made = Made::clamped(device);
        let mut groups = Vec::new();
        for (group, layout) in (0..).zip(&pass.layouts) {
            let Some(layout) = layout else {
                continue;
            };
            let module = match group % 2 {
                0 => &pass.vertex,
                _ => &pass.fragment,
            };
            let bound = bind(device, queue, module, group, layout, &feeds, &mut made)?;
            groups.push((group, bound.group));
        }
        let size = scene.depth.texture().size();
        Ok(Self {
            pass,
            groups,
            made,
            view_record,
            mean_around,
            size: (size.width, size.height),
        })
    }

    /// Write what `lighting` lights by into what the pass reads of it.
    pub(super) fn write(&self, queue: &wgpu::Queue, lighting: &Lighting) {
        let record = view_record(lighting.view_proj, lighting.camera, self.size);
        queue.write_buffer(&self.view_record, 0, &record);
        // The probe's first number times its weight: the mean over every way.
        let [mean, ..] = ambient_slices(&lighting.sky);
        let mean = [mean[0], mean[1], mean[2]].map(|c| 0.282_095 * c);
        write_halves(
            queue,
            &self.mean_around,
            &[[mean[0], mean[1], mean[2], 1.0]],
        );
        // The eye is the origin of the places the view's record gives.
        self.made.frame.write(queue, &lighting.sky, Vec3::ZERO);
    }
}

impl MeshletScene {
    /// Light the pixels of the standard material by `pass`, the game's own lighting program,
    /// or with `None` by the editor's again. `Err` says why the pass does not bind to the scene.
    pub fn light_with(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pass: Option<Arc<FrameLightPass>>,
    ) -> Result<(), String> {
        let lit = match (pass, &self.over) {
            (Some(pass), Some(_)) => Some(Lit::bind(device, queue, pass, self)?),
            (Some(_), None) => return Err("the scene keeps no lit frame of its own".to_string()),
            (None, _) => None,
        };
        *self.frame_light.borrow_mut() = lit;
        // The light's bytes say who lights, and the pass's own records hold nothing yet.
        self.forget();
        Ok(())
    }

    /// Whether the game's own lighting program lights the pixels of the standard material.
    pub fn lit_by_game(&self) -> bool {
        self.frame_light.borrow().is_some()
    }

    /// Draw the game's lighting into `pass`, the lit frame's, where one is set: how many groups
    /// it bound.
    pub(super) fn record_frame_light(&self, pass: &mut wgpu::RenderPass<'_>) -> u32 {
        let lit = self.frame_light.borrow();
        let Some(lit) = lit.as_ref() else {
            return 0;
        };
        pass.set_pipeline(&lit.pass.pipeline);
        for (group, bound) in &lit.groups {
            pass.set_bind_group(*group, bound, &[]);
        }
        pass.draw(0..3, 0..1);
        self.count(|calls| calls.draws += 1);
        lit.groups.len() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn float(bytes: &[u8], at: usize) -> f32 {
        f32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
    }

    /// The place about the eye the lighting program finds for the pixel `(x, y)` at `depth`,
    /// by the arithmetic it does on the view's record.
    fn place_of(record: &[u8], (x, y): (f32, f32), depth: f32) -> Vec3 {
        let ndc_x = 2.0 * (x + 0.5) * float(record, FRAME_SIZE + 8) - 1.0;
        let ndc_y = 1.0 - 2.0 * (y + 0.5) * float(record, FRAME_SIZE + 12);
        let (n, f) = (float(record, PLANES), float(record, PLANES + 4));
        let distance = n * f / ((f - n) * depth.abs() + n);
        let row = |row: usize| {
            let at = RAY_ROWS + 12 * row;
            float(record, at) * ndc_x + float(record, at + 4) * ndc_y + float(record, at + 8)
        };
        distance * Vec3::new(row(0), row(1), row(2))
    }

    #[test]
    fn the_view_s_record_takes_a_pixel_and_its_depth_to_the_place_the_view_drew_there() {
        let eye = Vec3::new(3.0, -7.0, 2.5);
        let view = Mat4::look_at_rh(eye, Vec3::new(0.5, 0.0, 0.5), Vec3::Z);
        let size = (384u32, 256u32);
        let aspect = size.0 as f32 / size.1 as f32;
        // Both a view with a far plane and one with none, the nearest at a depth of one.
        let near = 0.1;
        let endless = Mat4::perspective_infinite_reverse_rh(0.6, aspect, near);
        let ended = Mat4::perspective_rh(0.6, aspect, 500.0, near);
        for projection in [endless, ended] {
            let view_proj = projection * view;
            let record = view_record(view_proj, eye, size);
            for (x, y, depth) in [(0.0, 0.0, 0.9), (383.0, 255.0, 0.02), (100.0, 31.0, 0.3)] {
                let clip = Vec3::new(
                    2.0 * (x + 0.5) / size.0 as f32 - 1.0,
                    1.0 - 2.0 * (y + 0.5) / size.1 as f32,
                    depth,
                );
                let drawn = view_proj.inverse().project_point3(clip) - eye;
                let found = place_of(&record, (x, y), depth);
                assert!(
                    (drawn - found).length() <= 1e-3 * drawn.length(),
                    "{found} for {drawn} at {x}, {y}, {depth}"
                );
            }
        }
        // The planes are the view's own.
        let record = view_record(ended * view, eye, size);
        assert!((float(&record, PLANES) - near).abs() < 1e-4);
        assert!((float(&record, PLANES + 4) - 500.0).abs() < 0.5);
    }
}
