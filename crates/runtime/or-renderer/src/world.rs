//! The world a viewport draws: meshes on the device, each drawn once for every instance that places it, in the bucket of its material.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Weak};

use bytemuck::{Pod, Zeroable};
use or_world::model::VertexLayout;
use wgpu::util::DeviceExt;

use crate::game_shaders::stand_in::constant_view;
use crate::viewport::{MeshVertex, ShadingMode, ViewportRenderer};

pub(crate) mod fed;
mod pipelines;
mod shader;
pub mod shadow;
mod table;
pub mod water_fed;

pub use fed::{FedEntity, FedMaterial, FedPipelines, FedReport, WorldBatch, FORWARD_NOT_FED};
use pipelines::{ByBucket, Laid, Pipelines};
pub use table::device_needs;
pub use water_fed::{SeaReport, WorldSea};

/// How and when a mesh of the world is drawn; declared in the order the buckets draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WorldBucket {
    /// Every texel, writing depth.
    #[default]
    Opaque,
    /// As opaque, but for the texels whose coverage is under a half.
    Cutout,
    /// Blended by its coverage onto the surface it lies on, which it is held in front of.
    Decal,
    /// Blended by its coverage over what is drawn already.
    Blend,
}

impl WorldBucket {
    pub(crate) const COUNT: usize = 4;
}

/// A material as the app hands it over: its bucket and its colour map, white where it has none.
pub struct WorldSurface<'a> {
    pub bucket: WorldBucket,
    pub colour: Option<&'a wgpu::TextureView>,
}

/// What a mesh of the world is drawn with: its colour map on the device and its bucket; a clone shares it.
#[derive(Clone)]
pub struct WorldMaterial {
    maps: Arc<table::Handle>,
    bucket: WorldBucket,
}

impl PartialEq for WorldMaterial {
    fn eq(&self, other: &Self) -> bool {
        self.bucket == other.bucket && Arc::ptr_eq(&self.maps, &other.maps)
    }
}

impl Eq for WorldMaterial {}

impl WorldMaterial {
    pub fn bucket(&self) -> WorldBucket {
        self.bucket
    }

    /// A number to sort draws by so that those one call can issue stand together: materials of a table have it in common, any other exactly when they draw with the same map.
    pub fn key(&self) -> usize {
        match self.maps.id {
            Some(_) => 0,
            None => Arc::as_ptr(&self.maps) as usize,
        }
    }

    /// Whether a draw of `other` goes out in the call of a draw of this: they are one material, or two of a table in one bucket.
    fn joins(&self, other: &Self) -> bool {
        let tabled = self.maps.id.is_some() && other.maps.id.is_some();
        self == other || (tabled && self.bucket == other.bucket)
    }
}

/// One mesh of the world on the device: the vertices and indices it draws, how its vertices are laid out, and the material it draws them with.
pub struct WorldMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    layout: Arc<VertexLayout>,
    base_vertex: i32,
    first_index: u32,
    index_count: u32,
    material: WorldMaterial,
    /// What the game's programs draw it with, where its title's record states its shader.
    fed: Option<Arc<FedMaterial>>,
    /// A number meshes of one pair of buffers have in common, which draws are sorted by.
    page: u32,
}

impl WorldMesh {
    /// Upload a mesh of its own buffers, its vertices laid out as [`MeshVertex::layout`] says, drawn with `material`.
    pub fn new(
        device: &wgpu::Device,
        vertices: &[MeshVertex],
        indices: &[u32],
        material: WorldMaterial,
    ) -> Self {
        let buffer = |label, contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        Self::shared(
            buffer(
                "world-mesh-vertices",
                bytemuck::cast_slice(vertices),
                wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            ),
            buffer(
                "world-mesh-indices",
                bytemuck::cast_slice(indices),
                wgpu::BufferUsages::INDEX,
            ),
            Arc::new(MeshVertex::layout()),
            0,
            0,
            indices.len() as u32,
            material,
        )
    }

    /// A mesh that is a range of buffers it does not own, whose vertices are laid out as `layout`: `index_count` indices from `first_index`, each added to `base_vertex`.
    pub fn shared(
        vertices: wgpu::Buffer,
        indices: wgpu::Buffer,
        layout: Arc<VertexLayout>,
        base_vertex: i32,
        first_index: u32,
        index_count: u32,
        material: WorldMaterial,
    ) -> Self {
        Self {
            vertices,
            indices,
            layout,
            base_vertex,
            first_index,
            index_count,
            material,
            fed: None,
            page: 0,
        }
    }

    /// The same mesh, which the game's programs draw with `fed` where a frame is drawn by them, its buffers numbered `page` among the world's.
    pub fn fed_by(mut self, fed: Option<Arc<FedMaterial>>, page: u32) -> Self {
        (self.fed, self.page) = (fed, page);
        self
    }

    /// The same mesh drawn with `material`, sharing its buffers.
    pub fn with_material(&self, material: WorldMaterial) -> Self {
        Self {
            vertices: self.vertices.clone(),
            indices: self.indices.clone(),
            layout: Arc::clone(&self.layout),
            fed: self.fed.clone(),
            material,
            ..*self
        }
    }

    pub fn material(&self) -> &WorldMaterial {
        &self.material
    }

    /// Write `vertices` over those of a mesh [`Self::new`] made, as many as it was made with.
    pub fn write_vertices(&self, queue: &wgpu::Queue, vertices: &[MeshVertex]) {
        let bytes: &[u8] = bytemuck::cast_slice(vertices);
        let fits = bytes.len().min(self.vertices.size() as usize);
        queue.write_buffer(&self.vertices, 0, &bytes[..fits]);
    }

    /// The bytes of the buffers it draws from, which a shared mesh does not own.
    pub fn bytes(&self) -> u64 {
        self.vertices.size() + self.indices.size()
    }
}

/// Where one instance of a mesh stands: the rows of its 3×4 model matrix, and a tint whose colour its surface is multiplied by and whose alpha is how much of it its fade leaves (below nought, by the inverse dither of what it gives way to).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct WorldInstance {
    pub rows: [[f32; 4]; 3],
    pub tint: [f32; 4],
}

/// An instance as a draw is issued it: each draw has its own run, so that its instances name its material's record in the table.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct Placed {
    instance: WorldInstance,
    material: u32,
}

/// The flat tint the overlay marks what a person picked in, and how much of the surface under it it takes the place of: a warm light that no surface of a world has by itself.
pub const PICK_TINT: [f32; 4] = [1.0, 0.62, 0.1, 0.45];

/// The flat tint the overlay marks what a Shaded frame drew by the game's default effect in place of its own, or did not draw: a colour no surface is lit to.
pub const REFUSED_TINT: [f32; 4] = [1.0, 0.1, 0.8, 0.45];

impl WorldInstance {
    /// The instance `matrix` places, its surface multiplied by `tint`.
    pub fn of(matrix: glam::Mat4, tint: [f32; 4]) -> Self {
        Self {
            rows: [0, 1, 2].map(|row| matrix.row(row).to_array()),
            tint,
        }
    }
}

/// A run of the frame's instances drawn with one mesh.
pub struct WorldDraw {
    pub mesh: Arc<WorldMesh>,
    pub instances: Range<u32>,
}

/// What the world's draws of a frame ask of the device, for a measurement to read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldCalls {
    /// Draws, and the calls they go out in.
    pub draws: usize,
    pub calls: usize,
    /// Triangles drawn, each instance's counted.
    pub triangles: u64,
}

/// The bytes one draw's arguments take in the buffer the draws of a frame are issued from.
const ARGS: wgpu::BufferAddress =
    std::mem::size_of::<wgpu::util::DrawIndexedIndirectArgs>() as wgpu::BufferAddress;

/// What a viewport keeps of the world: the pipelines that draw it, what its materials share, the instances of this frame and the runs of them each mesh draws.
pub(crate) struct World {
    pipelines: Pipelines,
    /// The pipelines made for each vertex layout a mesh was drawn with, and those of each draw of this frame and of each draw that marks a pick.
    laid: HashMap<Arc<VertexLayout>, Arc<Laid>>,
    laid_of: Vec<Arc<Laid>>,
    picked_of: Vec<Arc<Laid>>,
    materials: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// What a material samples where it names no map.
    white: wgpu::TextureView,
    /// Every material's map bound once, where the device binds an array of textures, and the group that binds them as the last frame set left them.
    table: Option<RefCell<table::Table>>,
    table_group: Option<wgpu::BindGroup>,
    /// The frame's instances, `per` to a buffer, each buffer made again only when a frame has more instances for it than it holds.
    instances: Vec<Option<wgpu::Buffer>>,
    per: u32,
    count: u32,
    /// The draws of this frame that draw something, in the order of their buckets, and the buffer of instances each draws from.
    draws: Vec<WorldDraw>,
    parts: Vec<u32>,
    /// The runs of `draws` one call issues.
    batches: Vec<Range<u32>>,
    /// The arguments of each draw, where the device issues several draws by one call.
    indirect: Option<wgpu::Buffer>,
    multi: bool,
    calls: WorldCalls,
    /// The frame's instances, a run for each draw, and the instance of the caller's each stands for: the entity it is of.
    given: Vec<Placed>,
    origin: Vec<u32>,
    /// Counted up with each set of the frame's draws.
    sets: u64,
    /// The sphere about each instance the caller gave, `[x, y, z, radius]`, which a cascade culls by; one with none is cast into every cascade.
    spheres: Vec<[f32; 4]>,
    /// What the game sets for a draw of each instance the caller gave, in their order; one with none is drawn whole, as one drawable alone is.
    entities: Vec<fed::FedEntity>,
    /// The cascades the last Shaded frame of the world was made for; none where the sun does not shine or nothing of the world is drawn by a game's programs.
    cascades: Option<shadow::Cascades>,
    /// The world as the game's own programs draw it, where a pack was given.
    fed: Option<fed::FedWorld>,
    /// The wind a host stated for the world, kept for a pack given after it.
    wind: Option<or_world_gta5::wind::WorldWind>,
    /// The sea a host read for the world, and what draws it by the game's water effect once a pack was given.
    sea_given: Option<Arc<water_fed::WorldSea>>,
    sea: Option<water_fed::FedSea>,
    /// Whether the overlay marks what a Shaded frame drew by the game's default effect or did not draw.
    marks_refused: bool,
    /// What a person picked, drawn again over the frame: its draws, and the instances they place.
    picked: Vec<WorldDraw>,
    picked_instances: Option<wgpu::Buffer>,
    /// The map of each material made, by its view, so that materials alike bind one group and their draws join; and the size past which the dead are let go.
    alike: RefCell<(Alike, usize)>,
}

/// What was made for each material, by its bucket's map, held weakly.
// ⚠ What a material made holds its view, so a view met again under a live entry is the one it was made with.
#[allow(clippy::mutable_key_type)]
type Alike = HashMap<wgpu::TextureView, Weak<table::Handle>>;

/// Write `bytes` to the buffer in `slot`, which is made again where there is none or it holds fewer.
fn fill(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    slot: &mut Option<wgpu::Buffer>,
    label: &'static str,
    usage: wgpu::BufferUsages,
    bytes: &[u8],
) {
    let needed = bytes.len() as wgpu::BufferAddress;
    let most = device.limits().max_buffer_size;
    if needed > most {
        tracing::warn!(
            needed,
            most,
            label,
            "buffer payload exceeds device max_buffer_size"
        );
        return;
    }
    let buffer = match slot {
        Some(existing) if existing.size() >= needed => existing,
        _ => slot.insert(device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: needed.next_power_of_two().max(4096).min(most),
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })),
    };
    queue.write_buffer(buffer, 0, bytes);
}

/// The runs of `draws`, which are in the order of their buckets, that one call can issue: draws side by side of one bucket, the same two buffers, the same buffer of instances by `parts` and materials that join.
fn batches(draws: &[WorldDraw], parts: &[u32]) -> Vec<Range<u32>> {
    let mut batches: Vec<Range<u32>> = Vec::new();
    let mut before: Option<(&WorldMesh, u32)> = None;
    for (at, (draw, part)) in draws.iter().zip(parts).enumerate() {
        let (at, mesh) = (at as u32, &*draw.mesh);
        let joins = before.is_some_and(|(before, was)| {
            was == *part
                && before.vertices == mesh.vertices
                && before.indices == mesh.indices
                && before.material.joins(&mesh.material)
        });
        match batches.last_mut().filter(|last| joins && last.end == at) {
            Some(last) => last.end = at + 1,
            None => batches.push(at..at + 1),
        }
        before = Some((mesh, *part));
    }
    batches
}

/// `draws` with each run of instances that crosses the end of a buffer of `per` cut into one draw a buffer, in the same order, and the buffer each draws from.
fn split(draws: Vec<WorldDraw>, per: u32) -> (Vec<WorldDraw>, Vec<u32>) {
    let per = per.max(1);
    let (mut out, mut parts) = (
        Vec::with_capacity(draws.len()),
        Vec::with_capacity(draws.len()),
    );
    for draw in draws {
        let mut start = draw.instances.start;
        while start < draw.instances.end {
            let part = start / per;
            let end = draw.instances.end.min((part + 1).saturating_mul(per));
            out.push(WorldDraw {
                mesh: Arc::clone(&draw.mesh),
                instances: start..end,
            });
            parts.push(part);
            start = end;
        }
    }
    (out, parts)
}

impl World {
    /// The pipelines and what the materials share, for a viewport whose colour target is of `colour_format`, with the layout of its camera.
    pub(crate) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera_bgl: &wgpu::BindGroupLayout,
        colour_format: wgpu::TextureFormat,
    ) -> Self {
        let materials = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewport-world-material-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("viewport-world-sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let white = constant_view(device, queue, [1.0; 4]);
        let table = table::Table::new(device, &white);
        Self {
            pipelines: Pipelines::new(
                device,
                camera_bgl,
                // A table's draws read the program that reads the table
                (table.as_ref()).map_or((&materials, false), |table| (&table.layout, true)),
                colour_format,
            ),
            laid: HashMap::new(),
            laid_of: Vec::new(),
            picked_of: Vec::new(),
            calls: WorldCalls::default(),
            given: Vec::new(),
            origin: Vec::new(),
            sets: 0,
            spheres: Vec::new(),
            entities: Vec::new(),
            cascades: None,
            fed: None,
            wind: None,
            sea_given: None,
            sea: None,
            marks_refused: false,
            picked: Vec::new(),
            picked_instances: None,
            alike: RefCell::default(),
            materials,
            sampler,
            white,
            table: table.map(RefCell::new),
            table_group: None,
            instances: Vec::new(),
            per: 1,
            count: 0,
            draws: Vec::new(),
            parts: Vec::new(),
            batches: Vec::new(),
            indirect: None,
            // An indirect draw may start at an instance other than the first only where the device says so
            multi: device
                .features()
                .contains(wgpu::Features::INDIRECT_FIRST_INSTANCE),
        }
    }

    #[allow(clippy::mutable_key_type)]
    fn material(&self, device: &wgpu::Device, surface: &WorldSurface<'_>) -> WorldMaterial {
        let view = surface.colour.unwrap_or(&self.white);
        let (made, prune_at) = &mut *self.alike.borrow_mut();
        let maps = match made.get(view).and_then(Weak::upgrade) {
            Some(maps) => maps,
            None => {
                let mut table = self.table.as_ref().map(RefCell::borrow_mut);
                let maps = Arc::new(table::Handle::new(
                    &self.materials,
                    &self.sampler,
                    view,
                    table.as_deref_mut(),
                ));
                // With no table a material is drawn by its own bind group
                if maps.id.is_none() {
                    maps.group(device);
                }
                if made.len() >= *prune_at {
                    made.retain(|_, group| group.strong_count() > 0);
                    *prune_at = (2 * made.len()).max(1024);
                }
                made.insert(view.clone(), Arc::downgrade(&maps));
                maps
            }
        };
        WorldMaterial {
            maps,
            bucket: surface.bucket,
        }
    }

    /// The pipelines of each of `draws`, made where a draw's mesh is of a layout none was drawn with yet.
    fn laid_for(&mut self, device: &wgpu::Device, draws: &[WorldDraw]) -> Vec<Arc<Laid>> {
        let mut of: Vec<Arc<Laid>> = Vec::with_capacity(draws.len());
        let mut before: Option<&Arc<VertexLayout>> = None;
        for draw in draws {
            let layout = &draw.mesh.layout;
            // Draws side by side are mostly of one page, and so of one layout.
            let same = before.is_some_and(|before| Arc::ptr_eq(before, layout));
            let laid = match (same, of.last()) {
                (true, Some(last)) => Arc::clone(last),
                _ => match self.laid.get(layout) {
                    Some(found) => Arc::clone(found),
                    None => {
                        let made = Arc::new(self.pipelines.laid(device, layout));
                        self.laid.insert(Arc::clone(layout), Arc::clone(&made));
                        made
                    }
                },
            };
            of.push(laid);
            before = Some(layout);
        }
        of
    }

    fn set(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[WorldInstance],
        mut draws: Vec<WorldDraw>,
    ) {
        // ⚠ The device makes no buffer larger than its limit: the frame's instances are laid in as many as hold them.
        let most = device.limits().max_buffer_size / std::mem::size_of::<Placed>() as u64;
        self.per = most.clamp(1, u64::from(u32::MAX)) as u32;
        let instances = &instances[..instances.len().min(u32::MAX as usize)];
        self.count = instances.len() as u32;
        // A run past the instances of this frame would read what an earlier frame left in the buffer
        for draw in &mut draws {
            draw.instances.end = draw.instances.end.min(self.count);
        }
        draws.retain(|draw| !draw.instances.is_empty() && draw.mesh.index_count > 0);
        // Each draw is given a run of its own, whose instances name its material
        self.given.clear();
        self.origin.clear();
        self.sets += 1;
        for draw in &mut draws {
            let start = self.given.len() as u32;
            let material = draw.mesh.material.maps.id.unwrap_or(0);
            let room = (u32::MAX - start) as usize;
            for at in draw.instances.clone().take(room) {
                self.given.push(Placed {
                    instance: instances[at as usize],
                    material,
                });
                self.origin.push(at);
            }
            draw.instances = start..self.given.len() as u32;
        }
        if let Some(table) = &mut self.table {
            let drawn = draws.iter().filter_map(|draw| draw.mesh.material.maps.id);
            self.table_group = Some(table.get_mut().flush(device, queue, &self.sampler, drawn));
        }
        // The sort keeps the order the caller gave the draws of a bucket
        draws.sort_by_key(|draw| draw.mesh.material.bucket);
        let (draws, parts) = split(draws, self.per);
        self.batches = batches(&draws, &parts);
        let triangles = |draw: &WorldDraw| {
            u64::from(draw.mesh.index_count / 3)
                * u64::from(draw.instances.end - draw.instances.start)
        };
        self.calls = WorldCalls {
            draws: draws.len(),
            calls: match self.multi {
                true => self.batches.len(),
                false => draws.len(),
            },
            triangles: draws.iter().map(triangles).sum(),
        };
        if !draws.is_empty() {
            let laid: Vec<&[Placed]> = self.given.chunks(self.per as usize).collect();
            self.instances.resize_with(laid.len(), || None);
            for (slot, part) in self.instances.iter_mut().zip(laid) {
                fill(
                    device,
                    queue,
                    slot,
                    "viewport-world-instances",
                    wgpu::BufferUsages::VERTEX,
                    bytemuck::cast_slice(part),
                );
            }
        }
        if self.multi && !draws.is_empty() {
            let mut arguments = Vec::with_capacity(draws.len() * ARGS as usize);
            for (draw, part) in draws.iter().zip(&parts) {
                let call = wgpu::util::DrawIndexedIndirectArgs {
                    index_count: draw.mesh.index_count,
                    instance_count: draw.instances.end - draw.instances.start,
                    first_index: draw.mesh.first_index,
                    base_vertex: draw.mesh.base_vertex,
                    first_instance: draw.instances.start - part * self.per,
                };
                arguments.extend_from_slice(call.as_bytes());
            }
            fill(
                device,
                queue,
                &mut self.indirect,
                "viewport-world-draws",
                wgpu::BufferUsages::INDIRECT,
                &arguments,
            );
        }
        self.laid_of = self.laid_for(device, &draws);
        (self.draws, self.parts) = (draws, parts);
    }

    fn draws_anything(&self) -> bool {
        !self.draws.is_empty() || self.fed.as_ref().is_some_and(fed::FedWorld::has_batches)
    }

    /// Issue the frame's batches into `pass`, each with the pipeline its layout's pipelines hold for its bucket in the mode `of` picks: a bucket they hold none for is left out, and a buffer or a material that is bound already is not bound again.
    fn record(&self, pass: &mut wgpu::RenderPass<'_>, of: fn(&Laid) -> &ByBucket) {
        let mut set: Option<(&wgpu::RenderPipeline, &WorldMesh)> = None;
        let mut bound = None;
        let mut defaults_bound: Option<&wgpu::Buffer> = None;
        let mut maps_bound: Option<*const wgpu::BindGroup> = None;
        for batch in &self.batches {
            let run = &self.draws[batch.start as usize..batch.end as usize];
            let Some(mesh) = run.first().map(|draw| &*draw.mesh) else {
                continue;
            };
            let Some(laid) = self.laid_of.get(batch.start as usize) else {
                continue;
            };
            let Some(pipeline) = &of(laid)[mesh.material.bucket as usize] else {
                continue;
            };
            // A batch draws from one buffer of the frame's instances.
            let part = self.parts.get(batch.start as usize).copied().unwrap_or(0);
            if bound != Some(part) {
                let Some(Some(instances)) = self.instances.get(part as usize) else {
                    continue;
                };
                pass.set_vertex_buffer(1, instances.slice(..));
                bound = Some(part);
            }
            if !set.is_some_and(|(last, _)| std::ptr::eq(last, pipeline)) {
                pass.set_pipeline(pipeline);
            }
            if !set.is_some_and(|(_, last)| last.vertices == mesh.vertices) {
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            }
            // What feeds the inputs a layout lacks is that layout's own.
            if let Some(defaults) = laid.defaults.as_ref() {
                if defaults_bound != Some(defaults) {
                    pass.set_vertex_buffer(2, defaults.slice(..));
                    defaults_bound = Some(defaults);
                }
            }
            if !set.is_some_and(|(_, last)| last.indices == mesh.indices) {
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            }
            // A material of the table is bound with every other, once
            let maps = match mesh.material.maps.id {
                Some(_) => self.table_group.as_ref(),
                None => mesh.material.maps.made(),
            };
            let Some(maps) = maps else {
                continue;
            };
            if maps_bound != Some(std::ptr::from_ref(maps)) {
                pass.set_bind_group(1, maps, &[]);
                maps_bound = Some(std::ptr::from_ref(maps));
            }
            set = Some((pipeline, mesh));
            match self.indirect.as_ref().filter(|_| self.multi) {
                Some(arguments) => pass.multi_draw_indexed_indirect(
                    arguments,
                    wgpu::BufferAddress::from(batch.start) * ARGS,
                    batch.end - batch.start,
                ),
                None => {
                    for draw in run {
                        let mesh = &draw.mesh;
                        let first = part * self.per;
                        pass.draw_indexed(
                            mesh.first_index..mesh.first_index + mesh.index_count,
                            mesh.base_vertex,
                            draw.instances.start - first..draw.instances.end - first,
                        );
                    }
                }
            }
        }
    }

    /// Draw the world as `mode` draws a surface, into a pass over the viewport's colour and depth: its triangles as lines, each surface with no map, or each with its colour map. No program of a game draws a world, so Shaded draws none.
    pub(crate) fn draw_forward(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        camera: &wgpu::BindGroup,
        mode: ShadingMode,
    ) {
        let of: fn(&Laid) -> &ByBucket = match mode {
            ShadingMode::Wireframe => |laid| &laid.wire,
            ShadingMode::Solid => |laid| &laid.solid,
            ShadingMode::Material | ShadingMode::Channel => |laid| &laid.material,
            // The frame of the game's own programs has drawn it; the marks of the overlay are laid over that.
            ShadingMode::Shaded => {
                self.record_refused(pass, camera);
                return self.record_picked(pass, camera);
            }
        };
        if self.draws_anything() {
            pass.set_bind_group(0, camera, &[]);
            self.record(pass, of);
        }
        self.record_picked(pass, camera);
    }

    fn set_picked(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[WorldInstance],
        mut draws: Vec<WorldDraw>,
    ) {
        let count = instances.len().min(u32::MAX as usize) as u32;
        for draw in &mut draws {
            draw.instances.end = draw.instances.end.min(count);
        }
        draws.retain(|draw| !draw.instances.is_empty() && draw.mesh.index_count > 0);
        if !draws.is_empty() {
            let placed: Vec<Placed> = (instances.iter())
                .map(|instance| Placed {
                    instance: *instance,
                    material: 0,
                })
                .collect();
            fill(
                device,
                queue,
                &mut self.picked_instances,
                "viewport-world-picked",
                wgpu::BufferUsages::VERTEX,
                bytemuck::cast_slice(&placed),
            );
        }
        self.picked_of = self.laid_for(device, &draws);
        self.picked = draws;
    }

    /// The cascades of the sun's shadow the last Shaded frame cast its entities into, where it cast any.
    pub(crate) fn cascades(&self) -> Option<&shadow::Cascades> {
        let casts = (self.fed.as_ref()).is_some_and(|fed| fed.report().draws.len() > 1);
        self.cascades.as_ref().filter(|_| casts)
    }

    /// Issue the draws of the camera's view of a Shaded frame by the game's programs into `pass`, which fills the G-buffer.
    pub(crate) fn record_fed_gbuffer(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(fed) = &self.fed {
            fed.record(pass, 0, &self.draws);
        }
    }

    /// Issue the decals of the camera's view of a Shaded frame by the game's programs into `pass`, after the surfaces of the G-buffer.
    pub(crate) fn record_fed_decals(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(fed) = &self.fed {
            fed.record_decals(pass, &self.draws);
        }
    }

    /// Issue what blends in the camera's view of a Shaded frame by the game's programs into `pass`, over the lit frame.
    pub(crate) fn record_fed_forward(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(fed) = &self.fed {
            fed.record_forward(pass, &self.draws);
        }
    }

    /// Issue the water of the maps in the camera's view of a Shaded frame by the game's programs into `pass`, over the lit frame.
    pub(crate) fn record_fed_water(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(fed) = &self.fed {
            fed.record_water(pass, &self.draws);
        }
    }

    /// Whether the last Shaded frame made draws any water of a map.
    pub(crate) fn draws_fed_water(&self) -> bool {
        self.fed.as_ref().is_some_and(fed::FedWorld::draws_water)
    }

    /// Issue what the cascade `tile` of the sun's shadow casts into `pass`, by the game's programs.
    pub(crate) fn record_fed_cascade(&self, pass: &mut wgpu::RenderPass<'_>, tile: u32) {
        if let Some(fed) = &self.fed {
            fed.record(pass, 1 + tile as usize, &self.draws);
        }
    }

    /// Draw again, in the overlay's tint for it, each mesh the last Shaded frame drew by the game's default effect in place of its own or did not draw, where a person asked for the marks.
    fn record_refused(&self, pass: &mut wgpu::RenderPass<'_>, camera: &wgpu::BindGroup) {
        let Some(fed) = self.fed.as_ref().filter(|_| self.marks_refused) else {
            return;
        };
        pass.set_bind_group(0, camera, &[]);
        for at in fed.marked() {
            let at = *at as usize;
            let (Some(draw), Some(laid), Some(part)) =
                (self.draws.get(at), self.laid_of.get(at), self.parts.get(at))
            else {
                continue;
            };
            let Some(Some(instances)) = self.instances.get(*part as usize) else {
                continue;
            };
            let mesh = &draw.mesh;
            pass.set_pipeline(&laid.refused);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_vertex_buffer(1, instances.slice(..));
            if let Some(defaults) = laid.defaults.as_ref() {
                pass.set_vertex_buffer(2, defaults.slice(..));
            }
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            let first = part * self.per;
            pass.draw_indexed(
                mesh.first_index..mesh.first_index + mesh.index_count,
                mesh.base_vertex,
                draw.instances.start - first..draw.instances.end - first,
            );
        }
    }

    /// Draw what a person picked again over what the frame drew of it, in the overlay's flat tint: where the frame's depth is its own surface's, so that what hides it hides its mark.
    fn record_picked(&self, pass: &mut wgpu::RenderPass<'_>, camera: &wgpu::BindGroup) {
        let Some(instances) = (self.picked_instances.as_ref()).filter(|_| !self.picked.is_empty())
        else {
            return;
        };
        pass.set_bind_group(0, camera, &[]);
        pass.set_vertex_buffer(1, instances.slice(..));
        for (draw, laid) in self.picked.iter().zip(&self.picked_of) {
            let mesh = &draw.mesh;
            pass.set_pipeline(&laid.picked);
            if let Some(defaults) = laid.defaults.as_ref() {
                pass.set_vertex_buffer(2, defaults.slice(..));
            }
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(
                mesh.first_index..mesh.first_index + mesh.index_count,
                mesh.base_vertex,
                draw.instances.clone(),
            );
        }
    }
}

/// The lights a Shaded frame of a world is lit by: the lights its models carry and the far lights of its maps, each kind for the game's own pass of that kind, and the glows about their sources.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorldLights {
    pub points: Vec<crate::PointLight>,
    pub spots: Vec<crate::SpotLight>,
    pub capsules: Vec<crate::CapsuleLight>,
    /// The glows, and how the pass reads the depth about each.
    pub coronas: Option<(crate::CoronaLook, Vec<crate::Corona>)>,
}

impl ViewportRenderer {
    /// A material of `bucket` that samples `colour`, white where it is left out.
    pub fn world_material(
        &self,
        device: &wgpu::Device,
        colour: Option<&wgpu::TextureView>,
        bucket: WorldBucket,
    ) -> WorldMaterial {
        self.world
            .material(device, &WorldSurface { bucket, colour })
    }

    /// A material that draws `surface`; a clone shares its map.
    pub fn world_surface(
        &self,
        device: &wgpu::Device,
        surface: &WorldSurface<'_>,
    ) -> WorldMaterial {
        self.world.material(device, surface)
    }

    /// The world this frame draws: every instance, and the runs of them each mesh draws, in any order; an empty list draws none.
    pub fn set_world(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[WorldInstance],
        draws: Vec<WorldDraw>,
    ) {
        self.world.set(device, queue, instances, draws);
    }

    /// Mark what a person picked over the frame: `draws` drawn again in the overlay's tint, each a run of `instances`, which place them where the frame shows them; an empty list marks nothing.
    pub fn set_world_picked(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[WorldInstance],
        draws: Vec<WorldDraw>,
    ) {
        self.world.set_picked(device, queue, instances, draws);
    }

    /// How many draws mark what a person picked.
    pub fn world_picked(&self) -> usize {
        self.world.picked.len()
    }

    /// How many instances the world draws.
    pub fn world_instances(&self) -> u32 {
        self.world.count
    }

    /// What the world's draws of the last frame set ask of the device.
    pub fn world_calls(&self) -> WorldCalls {
        self.world.calls
    }

    /// Draw a world by the programs of `pack` where a frame is Shaded, or by none of a game's for `None`.
    pub fn set_world_pack(
        &mut self,
        device: &wgpu::Device,
        pack: Option<Arc<crate::game_shaders::pack::GamePack>>,
    ) {
        self.world.fed = pack.map(|pack| fed::FedWorld::new(device, pack));
        if let Some(fed) = &mut self.world.fed {
            fed.set_wind(self.world.wind.clone());
        }
        // Made again by the pack the world is now drawn by, or by none.
        self.world.sea = None;
    }

    /// Whether a pack was given to draw a world by.
    pub fn has_world_pack(&self) -> bool {
        self.world.fed.is_some()
    }

    /// The tiles the sun's shadow of a Shaded frame from `camera` is cast into, so that a host hands the frame what casts into them as well as what the camera sees; none where no shadow is cast.
    pub fn world_caster_tiles(
        &self,
        camera: &crate::viewport::OrbitCamera,
    ) -> Option<shadow::CasterTiles> {
        if !self.shadows() || self.world.fed.is_none() {
            return None;
        }
        let (width, height) = self.size();
        let aspect = width as f32 / height.max(1) as f32;
        let engine = self.game_constants(camera, aspect);
        let focus = (self.cycle_shadow(), shadow::ShadowFocus::FREE);
        shadow::Cascades::about(&engine, camera, aspect, focus).map(|cascades| cascades.tiles())
    }

    /// Make the draws a Shaded frame of the world issues from `camera`: call it before the frame is drawn, after the world is set.
    pub fn prepare_world_fed(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &crate::viewport::OrbitCamera,
        mode: ShadingMode,
    ) {
        if mode != ShadingMode::Shaded || self.world.fed.is_none() {
            return;
        }
        use crate::game_shaders::fed::View;
        let (width, height) = self.size();
        let aspect = width as f32 / height.max(1) as f32;
        let engine = self.game_constants(camera, aspect);
        // What the cycle of the day gives the sun's shadow, and the split as it is where no day is set.
        let focus = (self.cycle_shadow(), shadow::ShadowFocus::FREE);
        let cascades = match self.shadows() && self.world.draws_anything() {
            true => shadow::Cascades::about(&engine, camera, aspect, focus),
            false => None,
        };
        // The one depth of the tiles reaches what the frame draws, wherever along the light it stands.
        let cascades = cascades.map(|cascades| {
            let along = cascades.along();
            let places = self.world.spheres.iter().map(|sphere| {
                let centre = glam::Vec3::new(sphere[0], sphere[1], sphere[2]);
                (centre.dot(along), sphere[3])
            });
            let finite = places.filter(|(at, radius)| at.is_finite() && radius.is_finite());
            let span = finite.fold(None, |span: Option<(f32, f32)>, (at, radius)| {
                let (near, far) = span.unwrap_or((at - radius, at + radius));
                Some((near.min(at - radius), far.max(at + radius)))
            });
            match span {
                Some(span) => cascades.spanning(span),
                None => cascades,
            }
        });
        let mut views = vec![View::of(&engine)];
        // The registers the water programs share.
        let water = self.world_water_values(camera, engine.lighting.as_ref());
        views[0].values.extend(water.into_iter().flatten());
        // What blends and the water read the sun's shadow for themselves, by what the pass that receives it reads.
        if let Some(cascades) = &cascades {
            views[0].values.extend(cascades.values(camera.eye()));
        }
        views[0].values.extend(self.screen_values(camera, &engine));
        // What every batch of grass moves by: the clock, and how far the frame's wind leans it.
        let seconds = self.game_clock();
        let timer = or_world_gta5::grass::fade_and_timer(seconds).to_vec();
        (views[0].values).insert(or_world_gta5::grass::FADE_AND_TIMER, timer);
        if let Some(wind) = &self.world.wind {
            let [across, along] = or_world_gta5::wind::grass_bending(wind.velocity);
            let lean = vec![across, along, 0.0, 0.0];
            (views[0].values).insert(or_world_gta5::grass::WIND_BENDING, lean);
        }
        let of_the_camera = views[0].clone();
        let named = self.forward_maps(cascades.is_some()).into_iter();
        let mut maps: Vec<(u32, wgpu::TextureView)> = named
            .map(|(name, view)| (or_io::hash::string_hash_str(name), view))
            .collect();
        // What a map's water reads beside them: the sea's own maps, the copy of the lit frame and how far that lies.
        maps.extend(self.world_water_maps(device, queue));
        if let Some(fed) = &mut self.world.fed {
            fed.set_frame_maps(maps);
        }
        let casters = cascades.iter().flat_map(shadow::Cascades::casters);
        views.extend(casters.map(|caster| View::of(&caster)));
        let tiles = cascades.as_ref().map(shadow::Cascades::views);
        let World {
            fed,
            draws,
            given,
            origin,
            spheres,
            entities,
            sets,
            sea_given,
            ..
        } = &mut self.world;
        // An entity is drawn where the camera sees its sphere, and cast into the cascades whose tile its sphere reaches: a host hands what casts from out of sight as well.
        let seen = crate::fly::Frustum::of(camera.view_proj(aspect));
        let takes_sphere = |view: usize, sphere: [f32; 4]| {
            let centre = glam::Vec3::new(sphere[0], sphere[1], sphere[2]);
            if view == 0 {
                return seen.sees_sphere(centre, sphere[3]);
            }
            let tile = tiles.as_ref().and_then(|tiles| tiles.get(view - 1));
            tile.is_some_and(|tile| shadow::reaches(tile, centre, sphere[3]))
        };
        let takes = |view: usize, placed: u32| {
            let entity = origin.get(placed as usize).copied().unwrap_or(placed);
            match spheres.get(entity as usize) {
                Some(sphere) => takes_sphere(view, *sphere),
                // One with no sphere is drawn by the camera whatever it sees, and cast into every cascade there is.
                None => view == 0 || tiles.as_ref().is_some_and(|tiles| view <= tiles.len()),
            }
        };
        // The water under a tree is the sheet of the level's water file it stands over, and where it stands over none, at nought.
        // ⚠ The game asks a map of its own, which holds its rivers as well; that map is not read.
        let water_at = |x: f32, y: f32| {
            let sheets = sea_given.iter().flat_map(|given| &given.sea.sheets);
            let over = |sheet: &&or_world_gta5::sea::Sheet| {
                (sheet.min[0]..=sheet.max[0]).contains(&x)
                    && (sheet.min[1]..=sheet.max[1]).contains(&y)
            };
            sheets
                .into_iter()
                .find(over)
                .map_or(0.0, |sheet| sheet.height)
        };
        if let Some(fed) = fed {
            let world = (&draws[..], &given[..], &origin[..], *sets);
            let of = (
                &takes as &dyn Fn(usize, u32) -> bool,
                &water_at as &dyn Fn(f32, f32) -> f32,
            );
            fed.prepare(device, queue, world, entities, views, of, &takes_sphere);
        }
        self.world.cascades = cascades;
        self.prepare_world_sea(device, queue, camera, of_the_camera);
    }

    /// The sphere about each instance of the world last set, `[x, y, z, radius]`, in their order: what the cascades of the sun's shadow cull by.
    pub fn set_world_spheres(&mut self, spheres: &[[f32; 4]]) {
        self.world.spheres.clear();
        self.world.spheres.extend_from_slice(spheres);
    }

    /// What the game sets for a draw of each instance of the world last set, in their order: its alpha and ambient scales, its stipple, its interior flag and its tint row.
    pub fn set_world_entities(&mut self, entities: &[fed::FedEntity]) {
        if self.world.entities == entities {
            return;
        }
        self.world.entities.clear();
        self.world.entities.extend_from_slice(entities);
        // A frame made for the entities as they were is made again.
        self.world.sets += 1;
    }

    /// The batches a Shaded frame of the world draws by the game's own instanced programs, each with one draw of every instance of each of its meshes.
    pub fn set_world_batches(&mut self, batches: Vec<fed::WorldBatch>) {
        if let Some(fed) = &mut self.world.fed {
            fed.set_batches(batches);
        }
    }

    /// The wind the trees of a Shaded frame of the world are bent by, or none: a tree's programs then read their effect's own values, as one drawable's do.
    pub fn set_world_wind(&mut self, wind: Option<or_world_gta5::wind::WorldWind>) {
        if let Some(fed) = &mut self.world.fed {
            fed.set_wind(wind.clone());
        }
        self.world.wind = wind;
    }

    /// Mark, over a Shaded frame of the world, each mesh the game's default effect drew in place of its own and each that was not drawn; off until set.
    pub fn set_world_refusals_marked(&mut self, marked: bool) {
        self.world.marks_refused = marked;
    }

    /// What the last Shaded frame of the world drew by the game's programs and left out; `None` where no pack was given.
    pub fn world_fed_report(&self) -> Option<&FedReport> {
        self.world.fed.as_ref().map(fed::FedWorld::report)
    }

    /// Whether there is a world to draw.
    pub fn has_world(&self) -> bool {
        self.world.draws_anything()
    }

    /// Whether the device draws a world's triangles as lines, which its wireframe needs.
    pub fn world_wireframes(&self) -> bool {
        self.world.pipelines.lines
    }
}

#[cfg(test)]
mod tests;
