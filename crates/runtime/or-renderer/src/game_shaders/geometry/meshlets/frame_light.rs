//! The frame lit by the game's own lighting programs: its full-screen vertex program and, for
//! each kind of material that has one, the program that lights that kind's pixels from the
//! deferred targets, translated, drawn into the lit frame.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::{Mat4, Vec3};
use naga::ShaderStage;

use super::forward::LIT;
use super::frame_around::Around;
use super::frame_cones::{Cones, Open};
use super::frame_shadow::{Cascades, Cast};
use super::frame_tone::{FrameTone, Toned};
use super::shared::Made;
use super::{bind, required_in, Feed, FrameFeed, Held, Lighting, MeshletScene, DEPTH, GROUPS};
use crate::game_shaders::bindings::Resource;
use crate::game_shaders::kept_dx12;
use crate::game_shaders::pipeline::{entry_of, position_w_as_direct3d};

/// The kinds of material that have a lighting program of their own here, the standard one
/// first: a pixel of any other kind is the standard program's.
pub const LIT_KINDS: [u32; 9] = [0, 1, 2, 4, 5, 7, 13, 19, 29];

/// The two stages of one kind's lighting pass as the binder linked and guarded them, the vertex
/// stage's bindings in group 0 and the pixel stage's in group 1, with what fills each binding.
#[derive(Debug, Clone)]
pub struct FrameLightStages {
    /// The kind of material whose pixels the pass lights; nought is the standard program.
    pub kind: u32,
    pub vertex: Arc<naga::Module>,
    pub fragment: Arc<naga::Module>,
    pub feeds: BTreeMap<(u32, u32), Feed>,
}

/// The two stages of a pass that bakes a table: a vertex stage that covers the target and gives
/// each texel's place, and the game's program, linked.
pub type TableStages = (Arc<naga::Module>, Arc<naga::Module>);

/// The passes that bake the tables the lighting programs read, where each is translated.
#[derive(Debug, Clone, Default)]
pub struct FrameTableStages {
    pub falloff: Option<TableStages>,
    pub fit: Option<TableStages>,
}

/// The tables as the game's own programs baked them, once a device.
#[derive(Default)]
pub struct FrameLightTables {
    falloff: Option<wgpu::TextureView>,
    fit: Option<wgpu::TextureView>,
}

/// One kind's lighting pass built for a device: the stages as they are drawn, the layout of
/// each group and the pipeline.
pub struct FrameLightPass {
    kind: u32,
    vertex: naga::Module,
    fragment: naga::Module,
    layouts: Vec<Option<wgpu::BindGroupLayout>>,
    pipeline: wgpu::RenderPipeline,
    feeds: BTreeMap<(u32, u32), Feed>,
}

/// `build` with what the device refuses of it as the reason.
// A scope is its thread's: nothing a frame draws meanwhile is taken for the build's.
pub(super) fn checked<T>(
    device: &wgpu::Device,
    build: &dyn Fn() -> Result<T, super::MeshletError>,
) -> Result<T, super::MeshletError> {
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let built = build();
    let refused = pollster::block_on(validation.pop()).or(pollster::block_on(internal.pop()));
    if kept_dx12::forget_handed(refused.is_some()) {
        return kept_dx12::without(|| checked(device, build));
    }
    match refused {
        Some(error) => Err(super::MeshletError::DeviceValidation(error.to_string())),
        None => built,
    }
}

/// The falloff table's texels across and down, and its format: two channels of half floats.
const FALLOFF: (u32, u32) = (127, 128);
const FALLOFF_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
/// The environment fit's texels a side, and its format.
pub(super) const FIT: (u32, u32) = (256, 256);
pub(super) const FIT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// A table: the two `stages` of its pass drawn once over a target of `size` texels of `format`.
fn baked(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    stages: &TableStages,
    size: (u32, u32),
    format: wgpu::TextureFormat,
) -> Result<wgpu::TextureView, super::MeshletError> {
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
        label: Some("frame-light-table"),
        bind_group_layouts: &layouts.iter().map(Option::as_ref).collect::<Vec<_>>(),
        immediate_size: 0,
    });
    let shader = |module: &naga::Module| kept_dx12::shader(device, module, (&vertex, &fragment));
    let vertex_entry = entry_of(&vertex, ShaderStage::Vertex)?;
    let fragment_entry = entry_of(&fragment, ShaderStage::Fragment)?;
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("frame-light-table"),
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
            targets: &[Some(format.into())],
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
        "frame-light-table",
        size,
        format,
        wgpu::TextureUsages::COPY_SRC,
    );
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("frame-light-table"),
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
    Ok(table)
}

/// Whether the falloff `table` holds a falloff: its first channel on the last row read back, a
/// small disc's, is nought where the light stands behind the surface, at the left, and near one
/// where the surface faces it, at the right.
fn falls_off(device: &wgpu::Device, queue: &wgpu::Queue, table: &wgpu::TextureView) -> bool {
    let read = crate::game_shaders::frame::read_back(
        device,
        queue,
        table.texture(),
        FALLOFF_FORMAT,
        FALLOFF.0,
    );
    let front = |x: u32| {
        let at = (((FALLOFF.0 - 1) * FALLOFF.0 + x) * 4) as usize;
        or_io::half::half_to_f32(u16::from_le_bytes([read.bytes[at], read.bytes[at + 1]]))
    };
    front(0) == 0.0 && front(FALLOFF.0 - 1) > 0.9
}

impl FrameLightTables {
    /// The tables of `stages` baked on `device`; `Err` says why one is not, the device's own
    /// refusal among them.
    pub fn bake(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        stages: &FrameTableStages,
    ) -> Result<Self, super::MeshletError> {
        checked(device, &|| {
            let falloff = (stages.falloff.as_ref())
                .map(|stages| baked(device, queue, stages, FALLOFF, FALLOFF_FORMAT))
                .transpose()?;
            if falloff
                .as_ref()
                .is_some_and(|table| !falls_off(device, queue, table))
            {
                return Err(super::MeshletError::Other(
                    "the falloff table the game's program baked holds no falloff".into(),
                ));
            }
            let fit = (stages.fit.as_ref())
                .map(|stages| baked(device, queue, stages, FIT, FIT_FORMAT))
                .transpose()?;
            Ok(Self { falloff, fit })
        })
    }
}

/// The bytes of the view's record a lighting program reads.
const VIEW_RECORD: usize = 288;
// Where it holds the three rows that take `(x, y, 1)` of a pixel, each from -1 to 1 and y up,
// to the ray through it, the near and the far plane, and the frame's size and one over it.
const RAY_ROWS: usize = 0x10;
const PLANES: usize = 0x34;
const DEPTH_TERMS: usize = 0x08;
const FRAME_SIZE: usize = 0x44;
/// The far plane stated for a view that has none: a depth of nought is then as good as endless.
const ENDLESS: f32 = 1.0e9;
/// The word of a cell that holds no light, which keeps the program from every local light.
const NO_LIGHT: u32 = u32::MAX;

/// A view's axes about the eye: what a step across the whole frame's half width and half
/// height is at a distance of one along the axis it looks down, that axis, and the distances
/// of its nearest and farthest planes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Axes {
    pub across: Vec3,
    pub up: Vec3,
    pub axis: Vec3,
    pub near: f32,
    pub far: f32,
}

impl Axes {
    /// The axes of the view `view_proj` draws from `eye`.
    pub(super) fn of(view_proj: Mat4, eye: Vec3) -> Self {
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
        Self {
            across: (at(1.0, 0.0, 0.5) - middle) / half,
            up: (at(0.0, 1.0, 0.5) - middle) / half,
            axis,
            near: n,
            far: f,
        }
    }
}

/// The view's record for a frame of `size` drawn by `view_proj` from `eye`: a pixel's place is
/// its distance along the view's axis times its ray, about the eye, along the world's axes.
// ⚠ The program takes a depth `d` to the distance `n f / ((f - n) |d| + n)`: the nearest is
// one, as the targets' depth has it.
fn view_record(view_proj: Mat4, eye: Vec3, size: (u32, u32)) -> [u8; VIEW_RECORD] {
    let Axes {
        across,
        up,
        axis,
        near: n,
        far: f,
    } = Axes::of(view_proj, eye);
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
    // The same planes as a compute step takes a depth by: `[0] / ([1] + 1 - |d|)`.
    put(DEPTH_TERMS, &[n * f / (n - f), f / (n - f)]);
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
) -> Result<Option<wgpu::BindGroupLayout>, super::MeshletError> {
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
            let mut entry =
                (requirement.resource).layout_entry(requirement.binding, visibility, false);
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
    pub fn build(
        device: &wgpu::Device,
        stages: &FrameLightStages,
    ) -> Result<Self, super::MeshletError> {
        checked(device, &|| Self::made(device, stages))
    }

    /// The kind of material whose pixels it lights.
    pub fn kind(&self) -> u32 {
        self.kind
    }

    fn made(device: &wgpu::Device, stages: &FrameLightStages) -> Result<Self, super::MeshletError> {
        let backend = device.adapter_info().backend;
        let (mut vertex, mut fragment) = ((*stages.vertex).clone(), (*stages.fragment).clone());
        // The aid's stage stands in for the standard program's.
        if let Some(file) = super::aids().light.as_ref().filter(|_| stages.kind == 0) {
            fragment = super::stage_of(file)?;
        }
        if let Some(why) = too_many_textures(device, &fragment) {
            return Err(super::MeshletError::Other(why));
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
        let vertex_entry = entry_of(&vertex, ShaderStage::Vertex)?;
        let fragment_entry = entry_of(&fragment, ShaderStage::Fragment)?;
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
            kind: stages.kind,
            vertex,
            fragment,
            layouts,
            pipeline,
            feeds: stages.feeds.clone(),
        })
    }
}

/// One kind's pass with the groups it is bound to a scene by.
type BoundPass = (Arc<FrameLightPass>, Vec<(u32, wgpu::BindGroup)>);

/// The lighting passes bound to a scene's targets, with what they hold of their own.
pub(super) struct Lit {
    passes: Vec<BoundPass>,
    /// The records and textures of the frame's light, written each time it moves.
    made: Made,
    view_record: wgpu::Buffer,
    /// The light from all around, written before the passes read it.
    around: Around,
    /// The environment fit the game's program baked, which the forward surfaces read a copy of.
    fit: Option<wgpu::TextureView>,
    /// The step that takes each pixel's occlusion before the passes read it.
    open: Open,
    /// The step that resolves the sun's shadow into the mask the passes read.
    cast: Cast,
    /// The steps that meter, expose and tone the lit frame.
    toned: Toned,
    size: (u32, u32),
}

/// A texture of one texel of `format` holding `bytes`, seen as `dimension`.
pub(super) fn texel(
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
    /// `passes` bound to what `scene` holds: its targets, its depth and its mask, with `tables`,
    /// and `tone` to its lit frame.
    fn bind(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        passes: &[Arc<FrameLightPass>],
        (tables, tone): (&FrameLightTables, &Arc<FrameTone>),
        scene: &MeshletScene,
    ) -> Result<Self, super::MeshletError> {
        let view_record = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame-light-view"),
            size: VIEW_RECORD as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let size = scene.depth.texture().size();
        let size = (size.width, size.height);
        let around = Around::new(
            device,
            tone.around_pipeline(device, &scene.resolve_layout),
            size,
        );
        let open = Open::bind(
            device,
            queue,
            tone,
            (&scene.resolve_layout, &view_record),
            size,
        )?;
        let no_lights = texel(
            device,
            queue,
            wgpu::TextureFormat::R32Uint,
            wgpu::TextureDimension::D3,
            &NO_LIGHT.to_le_bytes(),
        );
        // The step and the passes read the same records of the frame's light.
        let mut made = Made::clamped(device);
        let cast = Cast::bind(
            device,
            queue,
            tone,
            scene,
            (open.depth(), &view_record, &open.lights),
            &mut made,
            size,
        )?;
        let view = |view: &wgpu::TextureView| Some(Feed::Held(Held::View(view.clone())));
        let buffer = |buffer: &wgpu::Buffer| Some(Feed::Held(Held::Buffer(buffer.clone())));
        // What the scene or the tables hold of a feed; `None` leaves it to the frame's own
        // records, or at nought.
        let held = |frame: FrameFeed| match frame {
            // A device with no room for the fifth target has none: noughts, which is no coat.
            FrameFeed::Target(at) => match scene.targets.get(usize::from(at)) {
                Some(Some(target)) => view(target),
                _ => Some(Feed::Bytes(Vec::new())),
            },
            FrameFeed::Depth => view(&scene.depth),
            FrameFeed::SunMask => view(&cast.roots),
            FrameFeed::Kept(super::frame_shadow::TILES_READ) => buffer(&cast.tiles),
            FrameFeed::Kept(super::frame_shadow::CASCADES) => buffer(&cast.cascades),
            FrameFeed::ViewRecord => buffer(&view_record),
            FrameFeed::AroundMatte => view(&around.targets[0]),
            FrameFeed::AroundGloss => view(&around.targets[1]),
            FrameFeed::AroundGlossUnder => view(&around.targets[2]),
            // ponytail: with no table baked, one white texel, which lights a surface the light
            // stands behind as one that faces it.
            FrameFeed::Falloff => match &tables.falloff {
                Some(table) => view(table),
                None => Some(Feed::Textures(vec![None])),
            },
            // With none baked, the editor's own table, which the frame's records hold.
            FrameFeed::EnvironmentFit => tables.fit.as_ref().and_then(view),
            FrameFeed::NoLights => view(&no_lights),
            FrameFeed::Kept(super::frame_cones::CONES) => view(&open.cones),
            FrameFeed::Kept(super::frame_cones::LIGHTS) => buffer(&open.lights),
            // The eye at the origin: the view's record takes a pixel to a place about the eye.
            FrameFeed::Kept(super::frame_cones::VIEW) => Some(Feed::Bytes(Vec::new())),
            // Nothing exposes the light before it is toned: the frame's scale is one.
            FrameFeed::Kept(super::frame_tone::FRAME_SCALE) => {
                Some(Feed::Bytes(bytemuck::bytes_of(&[1.0f32; 4]).to_vec()))
            }
            _ => None,
        };
        let mut bound = Vec::new();
        for pass in passes {
            let mut feeds = pass.feeds.clone();
            for feed in feeds.values_mut() {
                if let Feed::Frame(frame) = feed {
                    if let Some(held) = held(*frame) {
                        *feed = held;
                    }
                }
            }
            let mut groups = Vec::new();
            for (group, layout) in (0..).zip(&pass.layouts) {
                let Some(layout) = layout else {
                    continue;
                };
                let module = match group % 2 {
                    0 => &pass.vertex,
                    _ => &pass.fragment,
                };
                let group_bound = bind(device, queue, module, group, layout, &feeds, &mut made)?;
                groups.push((group, group_bound.group));
            }
            bound.push((Arc::clone(pass), groups));
        }
        let frames = (scene.over.lit(), &scene.toned, &scene.depth);
        let toned = Toned::bind(device, queue, tone, frames, size)?;
        Ok(Self {
            passes: bound,
            made,
            view_record,
            around,
            fit: tables.fit.clone(),
            open,
            cast,
            toned,
            size,
        })
    }

    /// Write what `lighting` lights by, and the shadow `cast` casts into the map, into what the
    /// passes and the steps read of them.
    pub(super) fn write(&self, queue: &wgpu::Queue, lighting: &Lighting, cast: Option<Mat4>) {
        let record = view_record(lighting.view_proj, lighting.camera, self.size);
        queue.write_buffer(&self.view_record, 0, &record);
        // The eye is the origin of the places the view's record gives.
        self.made.frame.write(queue, &lighting.sky, Vec3::ZERO);
        self.toned.write(queue, &lighting.sky);
        let cones = lighting.sky.tone.map_or(Cones::UNSTATED, |tone| tone.cones);
        (self.open).write(queue, &cones, lighting.view_proj, lighting.camera);
        let tuned = (lighting.sky.tone).map_or(Cascades::UNSTATED, |tone| tone.shadow);
        let view = (lighting.view_proj, lighting.camera);
        self.cast.write(queue, &tuned, cast, view);
    }
}

/// How many pixels of each kind `texels` hold, four bytes a pixel: the kind is the low five
/// bits of the fourth.
#[cfg(test)]
fn kinds_of(texels: &[u8]) -> [u32; 32] {
    let mut kinds = [0; 32];
    let (pixels, _) = texels.as_chunks::<4>();
    for pixel in pixels {
        kinds[usize::from(pixel[3] & 31)] += 1;
    }
    kinds
}

/// Counts pixels of each material kind (low 5 bits of `target(0).a`) into 32 u32 bins on the GPU,
/// avoiding a full-resolution texture copy and CPU scan.
const KINDS_HISTOGRAM: &str = "
@group(0) @binding(0) var colour: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> counts: array<atomic<u32>, 32>;

var<workgroup> local_counts: array<atomic<u32>, 32>;

@compute @workgroup_size(16, 16)
fn main(
    @builtin(global_invocation_id) at: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    if li < 32u {
        atomicStore(&local_counts[li], 0u);
    }
    workgroupBarrier();
    let size = textureDimensions(colour);
    if all(at.xy < size) {
        let a = u32(round(textureLoad(colour, vec2<i32>(at.xy), 0).a * 255.0));
        atomicAdd(&local_counts[a & 31u], 1u);
    }
    workgroupBarrier();
    if li < 32u {
        let n = atomicLoad(&local_counts[li]);
        if n > 0u {
            atomicAdd(&counts[li], n);
        }
    }
}";

pub(super) struct KindsCounter {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    counts: wgpu::Buffer,
    readback: wgpu::Buffer,
}

impl KindsCounter {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("frame-light-kinds-hist"),
            source: wgpu::ShaderSource::Wgsl(KINDS_HISTOGRAM.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frame-light-kinds-hist"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("frame-light-kinds-hist"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("frame-light-kinds-hist"),
            layout: Some(&pl),
            module: &shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let counts = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame-light-kinds-counts"),
            size: 32 * 4,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame-light-kinds-readback"),
            size: 32 * 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self {
            layout,
            pipeline,
            counts,
            readback,
        }
    }
}

impl MeshletScene {
    /// Light the pixels of the kinds `passes` are of by them, the game's own lighting programs,
    /// reading `tables`, and meter, expose and tone the lit frame by `tone`, the game's own
    /// steps; with no pass, nothing lights the scene and a caller draws it another way. `Err`
    /// says why a pass or a step does not bind to the scene.
    pub fn light_with(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        passes: &[Arc<FrameLightPass>],
        tables: &FrameLightTables,
        tone: &Arc<FrameTone>,
    ) -> Result<(), super::MeshletError> {
        let cleared = passes.is_empty();
        let lit = match cleared {
            true => None,
            false => Some(Lit::bind(device, queue, passes, (tables, tone), self)?),
        };
        *self.frame_light.borrow_mut() = lit;
        // Taking passes away forgets the targets so the next frame redraws them for a caller to
        // count kinds; attaching passes keeps already-rendered deferred targets valid when the
        // view has not moved.
        if cleared {
            self.forget();
        } else {
            self.forget_lighting();
        }
        Ok(())
    }

    /// Whether the game's own lighting programs light any pixel of the scene.
    pub fn lit_by_game(&self) -> bool {
        self.frame_light.borrow().is_some()
    }

    /// How many pixels of each kind of material the colour target holds, the frame's background
    /// among kind nought's; `None` until every surface has been drawn into the targets.
    // Reduced to 128 bytes on the GPU so callers do not stall on a full-resolution texture copy.
    pub fn kinds_held(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<[u32; 32]> {
        let drawn = {
            let kept = self.kept.borrow();
            kept.view.is_some() && !kept.stale.targets
        };
        if !drawn || !self.waiting.is_empty() {
            return None;
        }
        let target_view = self.targets.first()?.as_ref()?;
        let size = target_view.texture().size();
        let counter = self
            .kinds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame-light-kinds-hist"),
            layout: &counter.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(target_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: counter.counts.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.clear_buffer(&counter.counts, 0, None);
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("frame-light-kinds-hist"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&counter.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(size.width.div_ceil(16), size.height.div_ceil(16), 1);
        }
        encoder.copy_buffer_to_buffer(&counter.counts, 0, &counter.readback, 0, 32 * 4);
        queue.submit([encoder.finish()]);
        let slice = counter.readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        let kinds = {
            let mapped = slice.get_mapped_range();
            let mut kinds = [0u32; 32];
            let (chunks, _) = mapped.as_chunks::<4>();
            for (slot, chunk) in kinds.iter_mut().zip(chunks) {
                *slot = u32::from_le_bytes(*chunk);
            }
            kinds
        };
        counter.readback.unmap();
        Some(kinds)
    }

    /// Write the light from all around the game's lighting reads, where it lights the scene.
    pub(super) fn record_around(&self, encoder: &mut wgpu::CommandEncoder) {
        if let Some(lit) = self.frame_light.borrow().as_ref() {
            // ponytail: copied each time the frame is lit again, 512 KiB; once a scene if it shows.
            if let (Some(baked), Some(held)) = (&lit.fit, self.made.frame.fit_texture()) {
                let (from, to) = (baked.texture().as_image_copy(), held.as_image_copy());
                encoder.copy_texture_to_texture(from, to, held.size());
            }
            lit.around.record(encoder, &self.resolve_group);
            let binds = lit.open.record(encoder, &self.resolve_group);
            self.count_full_screen(1, 1);
            // The copies' pass, then the step's.
            self.count(|calls| {
                calls.passes += 2;
                calls.draws += 1;
                calls.binds += binds;
            });
            // After the copies: the mask's step reads the depth they hold.
            let (passes, binds) = lit.cast.record(encoder, self.traced_writes());
            self.count(|calls| {
                calls.passes += passes;
                calls.draws += 1;
                calls.binds += binds;
            });
        }
    }

    /// Have the game's own steps meter, expose and tone the lit frame, where they are bound.
    pub(super) fn record_tone(&self, encoder: &mut wgpu::CommandEncoder) {
        if let Some(lit) = self.frame_light.borrow().as_ref() {
            let (passes, binds) = lit.toned.record(encoder);
            self.count(|calls| {
                calls.passes += passes;
                calls.draws += 2;
                calls.binds += binds;
            });
        }
    }

    /// Draw the game's lighting into `pass`, the lit frame's, where it lights the scene: how
    /// many groups it bound.
    pub(super) fn record_frame_light(&self, pass: &mut wgpu::RenderPass<'_>) -> u32 {
        let lit = self.frame_light.borrow();
        let mut binds = 0;
        for (built, groups) in lit.iter().flat_map(|lit| &lit.passes) {
            pass.set_pipeline(&built.pipeline);
            for (group, bound) in groups {
                pass.set_bind_group(*group, bound, &[]);
            }
            pass.draw(0..3, 0..1);
            binds += groups.len() as u32;
            self.count(|calls| calls.draws += 1);
        }
        binds
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kinds_a_target_holds_are_counted_by_the_low_bits_of_its_fourth_channel() {
        // Kind 1 under the bit a coat doubles by, kind 29, and two of kind 0.
        let texels = [0, 0, 0, 0x81, 9, 9, 9, 29, 1, 2, 3, 0, 0, 0, 0, 0x20];
        let kinds = kinds_of(&texels);
        assert_eq!((kinds[0], kinds[1], kinds[29]), (2, 1, 1));
        assert_eq!(kinds.iter().sum::<u32>(), 4);
    }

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
