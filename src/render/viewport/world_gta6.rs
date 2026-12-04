//! The GTA VI world viewer on the device: each model's levels of detail in pages of vertices and
//! indices that models share, each texture and each material kept while they draw, and each
//! frame's instances culled to what the camera sees and laid out a run a model and level.
//!
//! ⚠ What draws is selected on the world's own thread: a frame reads the last selection and never
//! waits for one, and lays it out again only when the camera, the selection or what is on the
//! device changed.
//!
//! ⚠ A page's bytes are written again once a model leaves it. Whatever puts a model on the device
//! or takes one off counts `changes` up, so that the frame is laid out again before the renderer
//! draws a run of the old bytes.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec3;
use or_renderer::game_shaders::store::{Store, Stored};
use or_renderer::{Frustum, WorldBucket, WorldMesh};
use or_world_gta6::index::ModelRef;

use super::budget::{self, ahead, may_take, Budgets, WorldCost};
use super::host;
use super::layout::{Layout, View};
use super::ready;
use super::textures::{self, Texture, Textures, ABSENT, MISSING};
use super::{RenderBridge, WorldDrawn};
use crate::state::gta6_world::worldview::stream::pick::Tinted;
use crate::state::gta6_world::worldview::stream::{Instance, Rows, Selected};
use crate::state::gta6_world::worldview::{Bucket, CpuMaterial, Viewer};

/// One mesh of a level of a model: where it lies in the pages and what draws it.
pub(super) struct Mesh {
    pub(super) place: Stored,
    /// Which of the materials draws it.
    pub(super) material: u32,
    /// How often its texture turns over its surface, in turns a metre.
    pub(super) density: f32,
    /// The mesh as the renderer draws it, and the making of its material it was built with.
    pub(super) drawn: Option<(Arc<WorldMesh>, (u64, u64))>,
}

/// One level of detail of a model, drawn while the camera is nearer than `until` metres.
pub(super) struct Lod {
    pub(super) until: f32,
    pub(super) meshes: Vec<Mesh>,
}

/// A model on the device, or one that did not read.
pub(super) enum Slot {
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
pub(super) struct Material {
    /// The key of its colour map.
    pub(super) colour: Option<u64>,
    pub(super) bucket: WorldBucket,
    /// What it draws with, and what its colour map was when it was made.
    pub(super) made: host::Made,
    /// Counted up each time it is made: a mesh built with an earlier making is built again.
    pub(super) making: u64,
    /// The frame a mesh that draws last named it in, and for that frame the longest side its
    /// maps are needed at, how soon they are needed and where the nearest thing it draws stands.
    pub(super) touched: u64,
    pub(super) pixels: u32,
    pub(super) priority: f32,
    pub(super) at: Vec3,
    /// The meshes on the device it draws, and what it was found by: at none it is let go and its slot taken by the next new one.
    pub(super) meshes: u32,
    pub(super) of: Option<(CpuMaterial, Bucket)>,
}

/// A run of the layout that draws: a level of a model of the selection, and how far its nearest instance is.
struct Run {
    model: usize,
    level: usize,
    slot: u32,
    away: f32,
}

/// What a layout was made for: the selection, the camera, what is on the device, the scale of
/// the level-of-detail distances, the height of the screen, how many swaps are open and the
/// version of the cast.
type LaidFor = (u64, [u32; 16], u64, u32, u32, usize, u64);

/// GTA VI world viewer state on the device.
#[derive(Default)]
pub(super) struct Gta6WorldGpu {
    pub(super) models: HashMap<ModelRef, Slot>,
    /// A cutscene's cast, drawn with the world.
    pub(super) cast: super::gta6_cast::Cast,
    /// The bytes the models take of the pages.
    pub(super) model_bytes: u64,
    /// The meshes on the device, and how a vertex of a GTA VI model's is laid out there.
    pub(super) store: Store,
    pub(super) packed: Option<or_world::model::VertexLayout>,
    pub(super) textures: Textures,
    pub(super) materials: Vec<Material>,
    /// The materials by what they are made of, one a bucket, and the slots of those let go.
    pub(super) material_of: HashMap<CpuMaterial, Vec<(Bucket, u32)>>,
    pub(super) free_materials: Vec<u32>,
    frame: u64,
    /// Counted up whenever a model or a texture comes to the device or leaves it.
    pub(super) changes: u64,
    /// The models that came, will never come (`None`) or left (`false`), not yet told to the world's thread.
    pub(super) told: Vec<(ModelRef, Option<bool>)>,
    /// The models on the device not yet told, for the maps they sample are not all there, with when each was put there.
    pub(super) pending: HashMap<ModelRef, Instant>,
    /// What each model read and not yet put on the device will sample.
    pub(super) early: HashMap<ModelRef, ready::Early>,
    /// The models told once whole since the world began, the seconds they waited on the device for their maps in all, and the most.
    pub(super) whole: (usize, f64, f32),
    laid_for: Option<LaidFor>,
    layout: Layout,
    /// Which swaps of the selection of this version the last layout drew as open.
    open: (u64, Vec<bool>),
    /// When the last frame was and where the camera stood in it.
    was: Option<(Instant, Vec3)>,
    /// The models and textures let go, to count those that come back; each set held to a bound by `remember`.
    pub(super) gone: (HashSet<ModelRef>, HashSet<u64>),
    /// What a person picked, as the last layout was asked to tint it.
    picked: Option<Tinted>,
    /// What the last layout was asked to draw what was picked through, with the rows of the instances it moves.
    shift: Option<(Rows, glam::Mat4)>,
}

pub(super) fn bucket_of(bucket: Bucket) -> WorldBucket {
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
    /// How many times a model or texture came to the device or left it.
    pub fn world_changes(&self) -> u64 {
        self.world.gta6.changes
    }

    /// The world's textures on the device, each as a sorted line, for the check that two runs hold the same.
    pub fn world_residency(&self) -> Vec<String> {
        self.world.gta6.textures.residency()
    }

    /// The models told once whole, the seconds they waited on the device for their maps in all, and the most.
    pub fn world_whole(&self) -> (usize, f64, f32) {
        self.world.gta6.whole
    }

    /// The version of the selection last laid out, and which of its swaps it drew open.
    pub fn world_open(&self) -> (u64, &[bool]) {
        (self.world.gta6.open.0, &self.world.gta6.open.1)
    }

    /// Have the next frame lay the world out again, as though the camera had moved.
    pub fn relay_world(&mut self) {
        self.world.gta6.forget_layout();
    }

    /// Draw the GTA VI world this frame in the plain pass: put the models and textures that
    /// arrived on the device, and lay out the instances of the last selection the camera sees.
    pub fn refresh_world(&mut self, world_session: &crate::state::gta6::world::WorldSession) {
        let started = Instant::now();
        (self.world.cost.laid, self.world.cost.uploaded) = (false, (0, 0));
        self.lay_world(world_session);
        self.world.cost.refresh = started.elapsed();
    }

    fn lay_world(&mut self, world_session: &crate::state::gta6::world::WorldSession) {
        self.world.shown = true;
        self.world.gta6.frame += 1;
        // No program of GTA VI draws its world yet.
        self.frame_world_shaded(false);
        self.frame.mode = self.world_plain_mode();
        let bc = (self.device.features()).contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
        let budgets = self.world_budgets();
        let mut viewer = crate::state::gta6_world::worldview::viewer(world_session);
        let eye = viewer.camera.position;
        let now = Instant::now();
        let lead = self.world.gta6.was.map_or(eye, |(then, was)| {
            ahead(eye, was, now.duration_since(then).as_secs_f32())
        });
        let (time, more) = budget::taking(
            self.world
                .gta6
                .was
                .map(|(then, _)| now.duration_since(then)),
        );
        self.world.gta6.was = Some((now, eye));

        viewer.order_reads();
        // The textures first, for half the time: one completes a model already on the device, where a model asks for more.
        let taking = Instant::now();
        self.upload_world_textures(&mut viewer, (&budgets, bc), (taking, time, more), eye);
        self.upload_world_models(&mut viewer, &budgets, (taking, time, more), eye);
        // ⚠ What a model will sample is asked for as its read ends, not once a frame has room to put it on the device: a frame lays out again to ask.
        let mut noted = false;
        viewer.each_read(|model, read| noted |= self.world.gta6.note_read(*model, read));
        self.world.gta6.changes += u64::from(noted);
        self.world.gta6.release_whole(viewer.reads_textures());
        self.world.cost.taking = taking.elapsed();

        let (width, height) = self.frame.desired_size;
        let aspect = width.max(1) as f32 / height.max(1) as f32;
        viewer.aspect = aspect;
        let selected = viewer.selected(&mut self.world.gta6.told);
        let (picked, shift) = (viewer.picked, viewer.picked_shift);
        let view_proj = viewer.camera.view_proj(aspect);
        let (lod_scale, fov_y) = (viewer.lod_scale, viewer.camera.fov_y);
        drop(viewer);
        let Some(selected) = selected else {
            host::hand_nothing((&mut self.renderer, &*self.device, &*self.queue));
            self.world.gta6.laid_for = None;
            self.world.drawn = WorldDrawn::default();
            return;
        };
        // ⚠ What is picked is marked from the layout: a pick made or let go lays the frame out again.
        // ⚠ So is the shift of a drag: each step of the drag lays what is picked out again.
        if (self.world.gta6.picked, self.world.gta6.shift) != (picked, shift) {
            (self.world.gta6.picked, self.world.gta6.shift) = (picked, shift);
            self.world.gta6.changes += 1;
        }
        // A swap opens the frame its last model is ready in: a model on the device and told, or one that never comes.
        let ready = |model: &ModelRef| match self.world.gta6.models.get(model) {
            Some(Slot::Ready { .. }) => !self.world.gta6.pending.contains_key(model),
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
            self.world.gta6.changes,
            lod_scale.to_bits(),
            height,
            open.iter().filter(|open| **open).count(),
            self.world.gta6.cast.version,
        );
        if self.world.gta6.laid_for == Some(key) {
            return;
        }
        self.world.gta6.laid_for = Some(key);
        let laying = Instant::now();

        let view = View {
            frustum: Frustum::of(view_proj),
            view_proj,
            eye,
            lod_scale,
        };
        let (occluded, culled) =
            self.world
                .gta6
                .cull_and_place(&selected, open, &view, (picked, shift));
        let per_metre = textures::per_metre(height, fov_y);
        let (runs, touched) = self.world.gta6.collect_runs_and_touch_materials(
            &selected,
            (eye, lead),
            (per_metre, budgets.most_side),
        );
        self.schedule_world_textures(
            world_session,
            &selected,
            touched,
            (view_proj, eye, lod_scale),
            (per_metre, &budgets),
        );
        let draws = self.emit_world_draws(&selected, &runs);
        self.finish_world_layout(&selected, draws, &budgets, eye, (occluded, culled, laying));
    }

    /// Put arrived textures from `viewer` onto the device within this frame's time and byte budget.
    fn upload_world_textures(
        &mut self,
        viewer: &mut Viewer,
        (budgets, bc): (&Budgets, bool),
        (taking, time, more): (Instant, Duration, u64),
        eye: Vec3,
    ) {
        let gta6 = &mut self.world.gta6;
        let frame = gta6.frame;
        let mut uploaded = 0u64;
        while uploaded < budgets.textures_a_frame * more && may_take(taking, uploaded, time / 2) {
            let Some((key, pixels, read)) = viewer.take_texture() else {
                break;
            };
            self.world.cost.reread.1 += u64::from(gta6.gone.1.remove(&key));
            uploaded += gta6.textures.arrive(
                &self.device,
                &self.queue,
                (key, pixels),
                read.as_ref(),
                (bc, budgets.most_side),
                (frame, eye),
            );
            gta6.changes += 1;
        }
        self.world.cost.uploaded.1 = uploaded;
    }

    /// Put arrived models from `viewer` into the store within this frame's time and byte budget.
    fn upload_world_models(
        &mut self,
        viewer: &mut Viewer,
        budgets: &Budgets,
        (taking, time, more): (Instant, Duration, u64),
        eye: Vec3,
    ) {
        let gta6 = &mut self.world.gta6;
        let frame = gta6.frame;
        let mut uploaded = 0u64;
        while uploaded < budgets.models_a_frame * more && may_take(taking, uploaded, time) {
            let Some((model, read)) = viewer.take_model() else {
                break;
            };
            gta6.forget(&model);
            gta6.early.remove(&model);
            self.world.cost.reread.0 += u64::from(gta6.gone.0.remove(&model));
            let slot = match read {
                Some(read) => {
                    let before = gta6.model_bytes;
                    let slot = gta6.put(&self.device, &self.queue, budgets, &read, (frame, eye));
                    uploaded += gta6.model_bytes - before;
                    gta6.pending.insert(model, Instant::now());
                    viewer.on_device(model);
                    viewer.hold_shape(model, Arc::clone(&read.shape));
                    slot
                }
                None => {
                    gta6.told.push((model, None));
                    Slot::Missing
                }
            };
            gta6.changes += 1;
            gta6.models.insert(model, slot);
        }
        self.world.cost.uploaded.0 = uploaded;
    }

    /// Rebuild touched materials with their current colour maps and report wanted models and textures to the viewer.
    fn schedule_world_textures(
        &mut self,
        world_session: &crate::state::gta6::world::WorldSession,
        selected: &Selected,
        touched: Vec<u32>,
        (view_proj, eye, lod_scale): (glam::Mat4, Vec3, f32),
        (per_metre, budgets): (f32, &Budgets),
    ) {
        let gta6 = &mut self.world.gta6;
        let frame = gta6.frame;
        // Each of those materials with its colour map as the device holds it now, or waited for.
        let grey = gta6.textures.grey(&self.device, &self.queue);
        let room = gta6.textures.bytes < budgets.textures_kept;
        let mut wanted = Vec::new();
        // The soonest and the largest each map on the device is seen at, over every material that draws with it.
        let mut seen_at: HashMap<u64, (f32, u32)> = HashMap::new();
        for id in touched {
            let material = &mut gta6.materials[id as usize];
            let mut with = ABSENT;
            if let Some(key) = material.colour {
                let pixels = material.pixels;
                match gta6.textures.map.get_mut(&key) {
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
            // A colour map that is not on the device is a mid grey, never the white of no map.
            let colour = (material.colour).map(|key| gta6.textures.of(key).1.unwrap_or(&grey));
            host::make_again(
                (&self.renderer, &*self.device),
                (&mut material.made, &mut material.making),
                material.bucket,
                colour,
                with,
            );
        }
        // A map seen at another size than it was asked for at is asked for again, larger while there is room and smaller always, so that the device holds what the selection wants and not the largest it wanted on the way.
        for (key, (priority, pixels)) in seen_at {
            if let Some(Texture::Ready(ready)) = gta6.textures.map.get(&key) {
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
        wanted.extend(gta6.ask_whole(
            &selected.wanted,
            seen,
            (eye, lod_scale),
            (per_metre, budgets.most_side),
            frame,
        ));
        wanted.extend(gta6.ask_early(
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
        gta6.textures.hold(&mut wanted);
        let mut viewer = crate::state::gta6_world::worldview::viewer(world_session);
        viewer.see_models(in_view);
        viewer.want_textures(wanted);
    }

    /// Gather one draw for each mesh of each visible run and hand them to the renderer.
    fn emit_world_draws(&mut self, selected: &Selected, runs: &[Run]) -> usize {
        let gta6 = &mut self.world.gta6;
        let mut gathered = host::Gathered::with_room(runs.len());
        for run in runs {
            let Some(Slot::Ready { lods, .. }) = gta6.models.get_mut(&selected.models[run.model])
            else {
                continue;
            };
            let Some(lod) = lods.get_mut(run.level) else {
                continue;
            };
            for mesh in &mut lod.meshes {
                let material = &gta6.materials[mesh.material as usize];
                let Some((made, _)) = &material.made else {
                    continue;
                };
                let with = (made, material.making);
                let Some(drawn) =
                    host::drawn_mesh(&gta6.store, &mesh.place, &mut mesh.drawn, with, &None)
                else {
                    continue;
                };
                gathered.draw(
                    drawn,
                    (material.bucket, made.key()),
                    &mesh.place,
                    (gta6.layout.run(run.slot), run.away),
                    &gta6.layout.picked_laid,
                );
            }
        }
        // The cast stands after the world's instances, one a member, for as long as the hand.
        let laid = gta6.layout.laid.len();
        gta6.layout.laid.extend_from_slice(&gta6.cast.instances);
        for (mesh, at) in gta6.cast.draws() {
            let at = laid as u32 + at;
            gathered.draw_alone(Arc::clone(mesh), at..at + 1);
        }
        let on = (&mut self.renderer, &*self.device, &*self.queue);
        let draws = gathered.hand(on, &gta6.layout.laid, &gta6.layout.picked_laid);
        gta6.layout.laid.truncate(laid);
        draws
    }

    /// Record drawn counts, evict idle models and textures past `budgets`, compact pages, and record layout timing.
    fn finish_world_layout(
        &mut self,
        selected: &Selected,
        draws: usize,
        budgets: &Budgets,
        eye: Vec3,
        (occluded, culled, laying): (Duration, Duration, Instant),
    ) {
        let gta6 = &mut self.world.gta6;
        let frame = gta6.frame;
        let (pages, page_bytes) = gta6.store.held();
        let (textures, textures_unread) = gta6.textures.counts();
        self.world.drawn = WorldDrawn {
            selected: selected.instances.len(),
            seen: gta6.layout.seen.len(),
            draws,
            models: gta6.models.len(),
            textures,
            textures_unread,
            bytes: page_bytes + gta6.textures.bytes,
            pages,
        };
        gta6.evict(budgets, frame, eye, &mut self.world.cost);
        gta6.compact((&self.device, &self.queue), budgets);
        let layout = &gta6.layout;
        self.world.cost = WorldCost {
            laid: true,
            occlude: occluded,
            cull: culled,
            layout: laying.elapsed(),
            chunks: selected.chunks.len(),
            hidden: layout.hidden,
            occluders: layout.occluders(),
            laid_instances: layout.seen.len(),
            ..self.world.cost
        };
    }
}

impl Gta6WorldGpu {
    /// Have the next frame lay the world out again: the renderer no longer holds what the last layout gave it.
    pub(super) fn forget_layout(&mut self) {
        self.laid_for = None;
    }

    /// Register active models into the layout, occlude and cull `selected`, mark picked/shifted instances, and place them.
    fn cull_and_place(
        &mut self,
        selected: &Selected,
        open: Vec<bool>,
        view: &View,
        (picked, shift): (Option<Tinted>, Option<(Rows, glam::Mat4)>),
    ) -> (Duration, Duration) {
        // A slot for each level of each model of the selection that is on the device.
        let instances = &selected.instances;
        self.layout.clear();
        for model in &selected.models {
            match self.models.get_mut(model) {
                Some(Slot::Ready { lods, held, .. }) => {
                    *held = self.frame;
                    self.layout.model(lods.iter().map(|lod| lod.until));
                }
                _ => self.layout.model(std::iter::empty()),
            }
        }
        let occluding = Instant::now();
        self.layout.occlude(&selected.occluders, view);
        let occluded = occluding.elapsed();
        self.layout.cull((&selected.chunks, &open), instances, view);
        self.open = (selected.version, open);
        self.layout.picked.clear();
        if let Some(picked) = picked {
            let model_of = |i: &Instance| selected.models.get(i.model as usize).copied();
            let held = |i: &Instance| model_of(i).is_some_and(|model| picked.holds(i, model));
            let places = (0..instances.len() as u32).filter(|at| held(&instances[*at as usize]));
            self.layout.picked.extend(places);
        }
        self.layout.shifted.clear();
        self.layout.shift = None;
        if let Some((picked, (from, shift))) = picked.zip(shift) {
            // ⚠ By the rows the drag began over: once the edit is applied and the selection places them anew, nothing is moved twice.
            let moved = |i: &Instance| i.node == picked.node && i.rows == from && !picked.whole;
            let places = (0..instances.len() as u32).filter(|at| moved(&instances[*at as usize]));
            self.layout.shifted.extend(places);
            self.layout.shift = Some(shift);
            // What a drag moves is what was picked, marked as such until the selection says so itself.
            let moved = self.layout.shifted.clone();
            self.layout.picked.extend(moved);
            self.layout.picked.sort_unstable();
            self.layout.picked.dedup();
        }
        self.layout.place(instances);
        let culled = occluding.elapsed() - occluded;
        (occluded, culled)
    }

    /// Collect visible model/LOD runs from the layout and record how large and how soon each touched material needs its maps.
    fn collect_runs_and_touch_materials(
        &mut self,
        selected: &Selected,
        (eye, lead): (Vec3, Vec3),
        (per_metre, most_side): (f32, u32),
    ) -> (Vec<Run>, Vec<u32>) {
        let instances = &selected.instances;
        let frame = self.frame;
        let (mut runs, mut touched) = (Vec::new(), Vec::new());
        for (model, named) in selected.models.iter().enumerate() {
            let Some(Slot::Ready {
                lods, drawn, at, ..
            }) = self.models.get_mut(named)
            else {
                continue;
            };
            let mut nearest = f32::INFINITY;
            for (level, slot) in self.layout.slots(model).enumerate() {
                let Some(lod) = lods.get(level) else {
                    continue;
                };
                if self.layout.run(slot).is_empty() {
                    continue;
                }
                let (away, which) = self.layout.nearest[slot as usize];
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
                    let material = &mut self.materials[mesh.material as usize];
                    blends |= material.bucket == WorldBucket::Blend;
                    let needed = textures::pixels(mesh.density, away, scale, per_metre, most_side);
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
                    self.layout.far_first(slot, eye);
                }
                runs.push(Run {
                    model,
                    level,
                    slot,
                    away,
                });
            }
        }
        (runs, touched)
    }
}
