//! The world viewer on the device: each model's levels of detail in pages of vertices and indices
//! that models share, each texture and each material kept while they draw, and each frame's
//! instances culled to what the camera sees and laid out a run a model and level. It draws in
//! Material: each mesh with its one colour map, under the key light and over the background the
//! viewport has.
//!
//! ⚠ What draws is selected on the world's own thread: a frame reads the last selection and
//! never waits for one, and lays it out again only when the camera, the selection or what is on
//! the device changed.
//!
//! ⚠ A page's bytes are written again once a model leaves it. Whatever puts a model on the
//! device or takes one off counts `changes` up, so that the frame is laid out again before the
//! renderer draws a run of the old bytes.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use glam::Vec3;
use or_renderer::world::WorldSurface;
use or_renderer::{Frustum, ShadingMode, WorldBucket, WorldDraw, WorldMaterial, WorldMesh};

use super::RenderBridge;
use crate::state::gta6_world::worldview::index::ModelRef;
use crate::state::gta6_world::worldview::stream::pick::Tinted;
use crate::state::gta6_world::worldview::stream::{Instance, Rows};
use crate::state::gta6_world::worldview::{Bucket, CpuMaterial};

#[path = "world_budget.rs"]
mod budget;
#[path = "world_kept.rs"]
mod kept;
#[path = "world_layout.rs"]
mod layout;
#[path = "world_plain.rs"]
mod plain;
#[path = "world_ready.rs"]
mod ready;
#[path = "world_textures.rs"]
mod textures;

pub use budget::WorldCost;
use budget::{ahead, may_take, Budgets};
use layout::{order, Layout, View};
use or_renderer::game_shaders::store::{Store, Stored};
use textures::{Texture, Textures, ABSENT, MISSING};

/// One mesh of a level of a model: where it lies in the pages and what draws it.
struct Mesh {
    place: Stored,
    /// Which of the materials draws it.
    material: u32,
    /// How often its texture turns over its surface, in turns a metre.
    density: f32,
    /// The mesh as the renderer draws it, and the making of its material it was built with.
    drawn: Option<(Arc<WorldMesh>, u64)>,
}

/// One level of detail of a model, drawn while the camera is nearer than `until` metres.
struct Lod {
    until: f32,
    meshes: Vec<Mesh>,
}

/// A model on the device, or one that did not read.
enum Slot {
    Ready {
        /// From the highest detail down.
        lods: Vec<Lod>,
        bytes: u64,
        /// The frame it last drew in, and the frame a selection last held it in.
        drawn: u64,
        held: u64,
        /// Where the nearest instance of it stood when it last drew.
        at: Vec3,
    },
    Missing,
}

/// What meshes of the same colour map and bucket draw with: one bind group, made again when the
/// map comes to the device, is replaced by a larger one, or leaves.
struct Material {
    /// The key of its colour map.
    colour: Option<u64>,
    bucket: WorldBucket,
    /// What it draws with, and what its colour map was when it was made.
    made: Option<(WorldMaterial, u64)>,
    /// Counted up each time it is made: a mesh built with an earlier making is built again.
    making: u64,
    /// The frame a mesh that draws last named it in, and for that frame the longest side its
    /// maps are needed at, how soon they are needed and where the nearest thing it draws stands.
    touched: u64,
    pixels: u32,
    priority: f32,
    at: Vec3,
    /// The meshes on the device it draws, and what it was found by: at none it is let go and its slot taken by the next new one.
    meshes: u32,
    of: Option<(CpuMaterial, Bucket)>,
}

/// A run of the layout that draws: a level of a model of the selection, and how far its nearest instance is.
struct Run {
    model: usize,
    level: usize,
    slot: u32,
    away: f32,
}

/// What the world viewer drew last, for the screen to say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorldDrawn {
    /// Instances the selection gave, and those of them the camera sees.
    pub selected: usize,
    pub seen: usize,
    pub draws: usize,
    pub models: usize,
    /// Textures on the device, and those no pack holds or that did not read.
    pub textures: usize,
    pub textures_unread: usize,
    /// The bytes of device memory the pages and the textures hold.
    pub bytes: u64,
    /// The pages of vertices and indices the models share.
    pub pages: usize,
}

/// What a layout was made for: the selection, the camera, what is on the device, the scale of
/// the level-of-detail distances, the height of the screen and how many swaps are open.
type LaidFor = (u64, [u32; 16], u64, u32, u32, usize);

#[derive(Default)]
pub(super) struct WorldGpu {
    models: HashMap<ModelRef, Slot>,
    /// The bytes the models take of the pages.
    model_bytes: u64,
    /// The meshes on the device, and how a vertex of a GTA VI model's is laid out there.
    store: Store,
    packed: Option<or_world::model::VertexLayout>,
    textures: Textures,
    materials: Vec<Material>,
    /// The materials by what they are made of, one a bucket, and the slots of those let go.
    material_of: HashMap<CpuMaterial, Vec<(Bucket, u32)>>,
    free_materials: Vec<u32>,
    /// What the device may hold, worked out the first frame.
    budgets: Option<Budgets>,
    /// The plain mode a person chose for a world; Material until one is chosen.
    mode: Option<ShadingMode>,
    frame: u64,
    /// Whether the world panel asked for the world this frame.
    pub(super) shown: bool,
    /// Counted up whenever a model or a texture comes to the device or leaves it.
    changes: u64,
    /// The models that came, will never come (`None`) or left (`false`), not yet told to the world's thread.
    told: Vec<(ModelRef, Option<bool>)>,
    /// The models on the device not yet told, for the maps they sample are not all there, with when each was put there.
    pending: HashMap<ModelRef, Instant>,
    /// What each model read and not yet put on the device will sample.
    early: HashMap<ModelRef, ready::Early>,
    /// The models told once whole since the world began, the seconds they waited on the device for their maps in all, and the most.
    whole: (usize, f64, f32),
    laid_for: Option<LaidFor>,
    layout: Layout,
    /// Which swaps of the selection of this version the last layout drew as open.
    open: (u64, Vec<bool>),
    /// When the last frame was and where the camera stood in it.
    was: Option<(Instant, Vec3)>,
    drawn: WorldDrawn,
    cost: WorldCost,
    /// The models and textures let go, to count those that come back; each set held to a bound by `remember`.
    gone: (HashSet<ModelRef>, HashSet<u64>),
    /// What a person picked, as the last layout was asked to tint it.
    picked: Option<Tinted>,
    /// What the last layout was asked to draw what was picked through, with the rows of the instances it moves.
    shift: Option<(Rows, glam::Mat4)>,
    /// A world a session feeds through the seam, drawn in the plain pass.
    pub(super) plain: plain::Plain,
}

fn bucket_of(bucket: Bucket) -> WorldBucket {
    match bucket {
        Bucket::Opaque => WorldBucket::Opaque,
        Bucket::Cutout => WorldBucket::Cutout,
        Bucket::Blend => WorldBucket::Blend,
        Bucket::Decal => WorldBucket::Decal,
    }
}

/// One ask a key of `wanted`, sorted by key: the soonest of its asks and the largest.
fn merged(mut wanted: Vec<(f32, u64, u32)>) -> Vec<(f32, u64, u32)> {
    wanted.sort_unstable_by_key(|(_, key, _)| *key);
    wanted.dedup_by(|next, kept| {
        let same = next.1 == kept.1;
        if same {
            kept.0 = kept.0.min(next.0);
            kept.2 = kept.2.max(next.2);
        }
        same
    });
    wanted
}

impl RenderBridge {
    /// The plain mode a world is drawn in: Material until a person chooses another.
    pub fn world_mode(&self) -> ShadingMode {
        self.world.mode.unwrap_or(ShadingMode::Material)
    }

    /// Draw a world in `mode` from the next frame on; a mode a world has no drawing for is not taken.
    pub fn set_world_mode(&mut self, mode: ShadingMode) {
        let plain = matches!(mode, ShadingMode::Solid | ShadingMode::Material);
        if plain || (mode == ShadingMode::Wireframe && self.world_wireframes()) {
            self.world.mode = Some(mode);
        }
    }

    /// Whether the device draws a world as a wireframe.
    pub fn world_wireframes(&self) -> bool {
        self.renderer.world_wireframes()
    }

    /// What the world viewer drew last.
    pub fn world_drawn(&self) -> WorldDrawn {
        self.world.drawn
    }

    /// What the last frame of the world cost the CPU, and what its draws ask of the device.
    pub fn world_cost(&self) -> (WorldCost, or_renderer::world::WorldCalls) {
        (self.world.cost, self.renderer.world_calls())
    }

    /// How many times a model or texture came to the device or left it.
    pub fn world_changes(&self) -> u64 {
        self.world.changes
    }

    /// The world's textures on the device, each as a sorted line, for the check that two runs hold the same.
    pub fn world_residency(&self) -> Vec<String> {
        self.world.textures.residency()
    }

    /// The models told once whole, the seconds they waited on the device for their maps in all, and the most.
    pub fn world_whole(&self) -> (usize, f64, f32) {
        self.world.whole
    }

    /// The version of the selection last laid out, and which of its swaps it drew open.
    pub fn world_open(&self) -> (u64, &[bool]) {
        (self.world.open.0, &self.world.open.1)
    }

    /// Have the next frame lay the world out again, as though the camera had moved.
    pub fn relay_world(&mut self) {
        self.world.laid_for = None;
    }

    /// Draw the GTA VI world this frame in the plain pass: put the models and textures that
    /// arrived on the device, and lay out the instances of the last selection the camera sees.
    pub fn refresh_world(&mut self) {
        let started = Instant::now();
        (self.world.cost.laid, self.world.cost.uploaded) = (false, (0, 0));
        self.lay_world();
        self.world.cost.refresh = started.elapsed();
    }

    fn lay_world(&mut self) {
        self.world.shown = true;
        self.world.frame += 1;
        let frame = self.world.frame;
        self.mode = self.world_mode();
        let bc = (self.device.features()).contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
        let world = &mut self.world;
        // ponytail: wgpu 29's adapter states no size of memory, so the kept bytes are the fixed ones or those a person set; a size read from the backend goes here.
        let budgets = *(world.budgets).get_or_insert_with(|| {
            let set = std::env::var(budget::MEMORY_VARIABLE).ok();
            Budgets::of(&self.device.limits(), budget::memory_set(set.as_deref()))
        });
        let mut viewer = crate::state::gta6_world::worldview::viewer();
        let eye = viewer.camera.position;
        let now = Instant::now();
        let lead = world.was.map_or(eye, |(then, was)| {
            ahead(eye, was, now.duration_since(then).as_secs_f32())
        });
        let (time, more) = budget::taking(world.was.map(|(then, _)| now.duration_since(then)));
        world.was = Some((now, eye));

        viewer.order_reads();
        // The textures first, for half the time: one completes a model already on the device, where a model asks for more.
        let taking = Instant::now();
        let mut uploaded = 0u64;
        while uploaded < budgets.textures_a_frame * more && may_take(taking, uploaded, time / 2) {
            let Some((key, pixels, read)) = viewer.take_texture() else {
                break;
            };
            world.cost.reread.1 += u64::from(world.gone.1.remove(&key));
            uploaded += world.textures.arrive(
                &self.device,
                &self.queue,
                (key, pixels),
                read.as_ref(),
                (bc, budgets.most_side),
                (frame, eye),
            );
            world.changes += 1;
        }
        world.cost.uploaded.1 = uploaded;
        let mut uploaded = 0u64;
        while uploaded < budgets.models_a_frame * more && may_take(taking, uploaded, time) {
            let Some((model, read)) = viewer.take_model() else {
                break;
            };
            world.forget(&model);
            world.early.remove(&model);
            world.cost.reread.0 += u64::from(world.gone.0.remove(&model));
            let slot = match read {
                Some(read) => {
                    let before = world.model_bytes;
                    let slot = world.put(&self.device, &self.queue, &budgets, &read, (frame, eye));
                    uploaded += world.model_bytes - before;
                    world.pending.insert(model, Instant::now());
                    viewer.on_device(model);
                    viewer.hold_shape(model, Arc::clone(&read.shape));
                    slot
                }
                None => {
                    world.told.push((model, None));
                    Slot::Missing
                }
            };
            world.changes += 1;
            world.models.insert(model, slot);
        }
        world.cost.uploaded.0 = uploaded;
        // ⚠ What a model will sample is asked for as its read ends, not once a frame has room to put it on the device: a frame lays out again to ask.
        let mut noted = false;
        viewer.each_read(|model, read| noted |= world.note_read(*model, read));
        world.changes += u64::from(noted);
        world.release_whole(viewer.reads_textures());
        world.cost.taking = taking.elapsed();

        let selected = viewer.selected(&mut world.told);
        let (picked, shift) = (viewer.picked, viewer.picked_shift);
        let (width, height) = self.desired_size;
        let aspect = width.max(1) as f32 / height.max(1) as f32;
        let view_proj = viewer.camera.view_proj(aspect);
        let (lod_scale, fov_y) = (viewer.lod_scale, viewer.camera.fov_y);
        drop(viewer);
        let Some(selected) = selected else {
            if self.renderer.has_world() {
                (self.renderer).set_world(&self.device, &self.queue, &[], Vec::new());
            }
            (self.renderer).set_world_picked(&self.device, &self.queue, &[], Vec::new());
            world.laid_for = None;
            world.drawn = WorldDrawn::default();
            return;
        };
        // ⚠ What is picked is marked from the layout: a pick made or let go lays the frame out again.
        // ⚠ So is the shift of a drag: each step of the drag lays what is picked out again.
        if (world.picked, world.shift) != (picked, shift) {
            (world.picked, world.shift) = (picked, shift);
            world.changes += 1;
        }
        // A swap opens the frame its last model is ready in: a model on the device and told, or one that never comes.
        let ready = |model: &ModelRef| match world.models.get(model) {
            Some(Slot::Ready { .. }) => !world.pending.contains_key(model),
            Some(Slot::Missing) => true,
            None => false,
        };
        let open: Vec<bool> = (selected.swaps.iter())
            .map(|swap| swap.waits.iter().all(ready))
            .collect();
        // Nothing moved, arrived or left: the device holds this frame's instances already.
        let key = (
            selected.version,
            view_proj.to_cols_array().map(f32::to_bits),
            world.changes,
            lod_scale.to_bits(),
            height,
            open.iter().filter(|open| **open).count(),
        );
        if world.laid_for == Some(key) {
            return;
        }
        world.laid_for = Some(key);
        let laying = Instant::now();

        // A slot for each level of each model of the selection that is on the device.
        let instances = &selected.instances;
        world.layout.clear();
        for model in &selected.models {
            match world.models.get_mut(model) {
                Some(Slot::Ready { lods, held, .. }) => {
                    *held = frame;
                    world.layout.model(lods.iter().map(|lod| lod.until));
                }
                _ => world.layout.model(std::iter::empty()),
            }
        }
        let view = View {
            frustum: Frustum::of(view_proj),
            view_proj,
            eye,
            lod_scale,
        };
        let occluding = Instant::now();
        world.layout.occlude(&selected.occluders, &view);
        let occluded = occluding.elapsed();
        world
            .layout
            .cull((&selected.chunks, &open), instances, &view);
        world.open = (selected.version, open);
        world.layout.picked.clear();
        if let Some(picked) = picked {
            let model_of = |i: &Instance| selected.models.get(i.model as usize).copied();
            let held = |i: &Instance| model_of(i).is_some_and(|model| picked.holds(i, model));
            let places = (0..instances.len() as u32).filter(|at| held(&instances[*at as usize]));
            world.layout.picked.extend(places);
        }
        world.layout.shifted.clear();
        world.layout.shift = None;
        if let Some((picked, (from, shift))) = picked.zip(shift) {
            // ⚠ By the rows the drag began over: once the edit is applied and the selection places them anew, nothing is moved twice.
            let moved = |i: &Instance| i.node == picked.node && i.rows == from && !picked.whole;
            let places = (0..instances.len() as u32).filter(|at| moved(&instances[*at as usize]));
            world.layout.shifted.extend(places);
            world.layout.shift = Some(shift);
            // What a drag moves is what was picked, marked as such until the selection says so itself.
            let moved = world.layout.shifted.clone();
            world.layout.picked.extend(moved);
            world.layout.picked.sort_unstable();
            world.layout.picked.dedup();
        }
        world.layout.place(instances);
        let culled = occluding.elapsed() - occluded;

        // The runs that draw, and for each material they name how large and how soon its maps are needed.
        let per_metre = textures::per_metre(height, fov_y);
        let (mut runs, mut touched) = (Vec::new(), Vec::new());
        for (model, named) in selected.models.iter().enumerate() {
            let Some(Slot::Ready {
                lods, drawn, at, ..
            }) = world.models.get_mut(named)
            else {
                continue;
            };
            let mut nearest = f32::INFINITY;
            for (level, slot) in world.layout.slots(model).enumerate() {
                let Some(lod) = lods.get(level) else {
                    continue;
                };
                if world.layout.run(slot).is_empty() {
                    continue;
                }
                let (away, which) = world.layout.nearest[slot as usize];
                *drawn = frame;
                let instance = &instances[which as usize];
                if away < nearest {
                    (nearest, *at) = (away, instance.centre);
                }
                let rows = &instance.rows;
                let scale = Vec3::new(rows[0][0], rows[1][0], rows[2][0]).length();
                // What is nearest where the camera will shortly be is asked for first.
                let priority = lead.distance(instance.centre);
                let mut blends = false;
                for mesh in &lod.meshes {
                    let material = &mut world.materials[mesh.material as usize];
                    blends |= material.bucket == WorldBucket::Blend;
                    let needed =
                        textures::pixels(mesh.density, away, scale, per_metre, budgets.most_side);
                    if material.touched != frame {
                        touched.push(mesh.material);
                        material.touched = frame;
                        (material.pixels, material.priority) = (needed, priority);
                        material.at = instance.centre;
                    } else {
                        material.pixels = material.pixels.max(needed);
                        if priority < material.priority {
                            (material.priority, material.at) = (priority, instance.centre);
                        }
                    }
                }
                // ⚠ What blends is drawn far to near, the instances of one run too: a pane seen through another is drawn first.
                if blends {
                    world.layout.far_first(slot, eye);
                }
                runs.push(Run {
                    model,
                    level,
                    slot,
                    away,
                });
            }
        }

        // Each of those materials with its colour map as the device holds it now, or waited for.
        let grey = world.textures.grey(&self.device, &self.queue);
        let room = world.textures.bytes < budgets.textures_kept;
        let mut wanted = Vec::new();
        // The soonest and the largest each map on the device is seen at, over every material that draws with it.
        let mut seen_at: HashMap<u64, (f32, u32)> = HashMap::new();
        for id in touched {
            let material = &mut world.materials[id as usize];
            let mut with = ABSENT;
            if let Some(key) = material.colour {
                let pixels = material.pixels;
                match world.textures.map.get_mut(&key) {
                    Some(Texture::Ready(ready)) => {
                        if ready.used != frame || eye.distance(material.at) < eye.distance(ready.at)
                        {
                            (ready.used, ready.at) = (frame, material.at);
                        }
                        with = ready.stamp;
                        let seen = seen_at.entry(key).or_insert((material.priority, pixels));
                        *seen = (seen.0.min(material.priority), seen.1.max(pixels));
                    }
                    Some(Texture::Missing) => with = MISSING,
                    None => wanted.push((material.priority, key, pixels)),
                }
            }
            if (material.made.as_ref()).is_none_or(|(_, made_with)| *made_with != with) {
                // A colour map that is not on the device is a mid grey, never the white of no map.
                let colour = (material.colour).map(|key| world.textures.of(key).1.unwrap_or(&grey));
                let surface = WorldSurface {
                    bucket: material.bucket,
                    colour,
                };
                let made = (self.renderer).world_surface(&self.device, &surface);
                material.made = Some((made, with));
                material.making += 1;
            }
        }
        // A map seen at another size than it was asked for at is asked for again, larger while there is room and smaller always, so that the device holds what the selection wants and not the largest it wanted on the way.
        for (key, (priority, pixels)) in seen_at {
            if let Some(Texture::Ready(ready)) = world.textures.map.get(&key) {
                if (!ready.top && pixels > ready.got && room) || pixels < ready.got {
                    wanted.push((priority, key, pixels));
                }
            }
        }
        let frustum = Frustum::of(view_proj);
        let seen = |model: &ModelRef| {
            let at = selected.waiting_at.get(model);
            at.is_some_and(|at| at.iter().any(|(c, r)| frustum.sees_sphere(*c, *r)))
        };
        wanted.extend(world.ask_whole(
            &selected.wanted,
            seen,
            (eye, lod_scale),
            (per_metre, budgets.most_side),
            frame,
        ));
        wanted.extend(world.ask_early(
            &selected.wanted,
            seen,
            lod_scale,
            (per_metre, budgets.most_side),
        ));
        let in_view = (selected.wanted.iter())
            .map(|(_, model)| *model)
            .filter(|model| seen(model))
            .collect();
        let mut wanted = merged(wanted);
        world.textures.hold(&mut wanted);
        let mut viewer = crate::state::gta6_world::worldview::viewer();
        viewer.see_models(in_view);
        viewer.want_textures(wanted);
        drop(viewer);

        // A draw for each mesh of each run, in the order the renderer sends most of them together.
        let mut keyed = Vec::with_capacity(runs.len());
        // The meshes of the runs that hold what is picked, which the overlay draws again.
        let mut marked = Vec::new();
        for run in &runs {
            let Some(Slot::Ready { lods, .. }) = world.models.get_mut(&selected.models[run.model])
            else {
                continue;
            };
            let Some(lod) = lods.get_mut(run.level) else {
                continue;
            };
            for mesh in &mut lod.meshes {
                let material = &world.materials[mesh.material as usize];
                let Some((made, _)) = &material.made else {
                    continue;
                };
                if (mesh.drawn.as_ref()).is_none_or(|(_, making)| *making != material.making) {
                    let Some((vertices, indices)) = world.store.buffers(&mesh.place) else {
                        continue;
                    };
                    let Some(layout) = world.store.layout(&mesh.place) else {
                        continue;
                    };
                    let shared = WorldMesh::shared(
                        vertices.clone(),
                        indices.clone(),
                        Arc::clone(layout),
                        mesh.place.base_vertex as i32,
                        mesh.place.first_index,
                        mesh.place.indices,
                        made.clone(),
                    );
                    mesh.drawn = Some((Arc::new(shared), material.making));
                }
                let Some((drawn, _)) = &mesh.drawn else {
                    continue;
                };
                let laid = world.layout.run(run.slot);
                if world.layout.picked_laid.iter().any(|at| laid.contains(at)) {
                    marked.push((Arc::clone(drawn), laid));
                }
                keyed.push((
                    order(material.bucket, run.away, &mesh.place, made.key()),
                    WorldDraw {
                        mesh: Arc::clone(drawn),
                        instances: world.layout.run(run.slot),
                    },
                ));
            }
        }
        keyed.sort_unstable_by_key(|(key, _)| *key);
        let draws: Vec<WorldDraw> = keyed.into_iter().map(|(_, draw)| draw).collect();

        let (pages, page_bytes) = world.store.held();
        let (textures, textures_unread) = world.textures.counts();
        world.drawn = WorldDrawn {
            selected: instances.len(),
            seen: world.layout.seen.len(),
            draws: draws.len(),
            models: world.models.len(),
            textures,
            textures_unread,
            bytes: page_bytes + world.textures.bytes,
            pages,
        };
        (self.renderer).set_world(&self.device, &self.queue, &world.layout.laid, draws);
        let (instances, marks) =
            plain::marks(&world.layout.laid, &world.layout.picked_laid, &marked);
        (self.renderer).set_world_picked(&self.device, &self.queue, &instances, marks);
        world.evict(&budgets, frame, eye);
        world.compact((&self.device, &self.queue), &budgets);
        let layout = &world.layout;
        world.cost = WorldCost {
            laid: true,
            occlude: occluded,
            cull: culled,
            layout: laying.elapsed(),
            chunks: selected.chunks.len(),
            hidden: layout.hidden,
            occluders: layout.occluders(),
            laid_instances: layout.seen.len(),
            ..world.cost
        };
    }

    /// Take the world away where no panel asked for it this frame.
    pub(super) fn end_world(&mut self) {
        if !self.world.shown && self.renderer.has_world() {
            (self.renderer).set_world(&self.device, &self.queue, &[], Vec::new());
            (self.renderer).set_world_picked(&self.device, &self.queue, &[], Vec::new());
            self.world.laid_for = None;
            self.world.plain.forget_layout();
        }
    }
}
