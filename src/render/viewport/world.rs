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
use std::time::{Duration, Instant};

use glam::Vec3;
use or_renderer::{Frustum, ShadingMode, WorldBucket, WorldMesh};
use or_world_gta6::index::ModelRef;

use super::RenderBridge;
use crate::state::gta6_world::worldview::stream::pick::Tinted;
use crate::state::gta6_world::worldview::stream::{Instance, Rows, Selected};
use crate::state::gta6_world::worldview::{Bucket, CpuMaterial, Viewer};

#[path = "world_budget.rs"]
mod budget;
#[path = "world_host.rs"]
mod host;
#[path = "world_kept.rs"]
mod kept;
#[path = "world_layout.rs"]
mod layout;
#[path = "world_plain.rs"]
mod plain;
#[path = "world_ready.rs"]
mod ready;
#[cfg(test)]
#[path = "world_shown_tests.rs"]
mod shown_tests;
#[path = "world_textures.rs"]
mod textures;

pub use budget::WorldCost;
use budget::{ahead, may_take, Budgets};
use layout::{Layout, View};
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
    drawn: Option<(Arc<WorldMesh>, (u64, u64))>,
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
    made: host::Made,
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
    /// The mode a person chose for a world; Material until one is chosen.
    mode: Option<ShadingMode>,
    /// Whether the world on screen may be drawn in Shaded: its title's programs are translated and read. Said by its panel each frame.
    pub(super) shaded_offered: bool,
    /// Whether the overlay marks what its own shader does not draw of a Shaded world.
    marks_refused: bool,
    /// The pack the frame of a Shaded world was made for, by its epoch; none while no world is drawn in Shaded.
    shaded_for: Option<u64>,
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
    pub(super) cost: WorldCost,
    /// The models and textures let go, to count those that come back; each set held to a bound by `remember`.
    gone: (HashSet<ModelRef>, HashSet<u64>),
    /// What a person picked, as the last layout was asked to tint it.
    picked: Option<Tinted>,
    /// What the last layout was asked to draw what was picked through, with the rows of the instances it moves.
    shift: Option<(Rows, glam::Mat4)>,
    /// A world a session feeds through the seam, drawn in the plain pass.
    pub(super) plain: plain::Plain,
    /// What the day and the install's settings give the lights of a Shaded world; none while it has no day.
    pub(super) lit_by: Option<super::world_lights::LitBy>,
    /// What the last Shaded frame of the world was lit by.
    pub(super) lights_drawn: super::world_lights::LightsDrawn,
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
    /// The mode a person chose for a world: Material until one is chosen.
    pub fn world_mode(&self) -> ShadingMode {
        self.world.mode.unwrap_or(ShadingMode::Material)
    }

    /// The plain mode a world is drawn in where it is not drawn in Shaded: the one chosen, and Material where Shaded was.
    pub(super) fn world_plain_mode(&self) -> ShadingMode {
        match self.world_mode() {
            ShadingMode::Shaded => ShadingMode::Material,
            plain => plain,
        }
    }

    /// Draw a world in `mode` from the next frame on; a mode a world has no drawing for is not taken, and Shaded only where the world on screen is offered it.
    pub fn set_world_mode(&mut self, mode: ShadingMode) {
        let plain = matches!(mode, ShadingMode::Solid | ShadingMode::Material);
        let shaded = mode == ShadingMode::Shaded && self.world_shaded_drawable();
        if plain || shaded || (mode == ShadingMode::Wireframe && self.world_wireframes()) {
            self.world.mode = Some(mode);
        }
    }

    /// Say whether the world on screen may be drawn in Shaded, which its panel knows by its title: asked each frame, and forgotten by the next.
    pub fn offer_world_shaded(&mut self, offered: bool) {
        self.world.shaded_offered = offered;
    }

    /// Whether a frame of the world on screen can be drawn by the game's own programs: its panel offers it and a pack of them is read.
    pub fn world_shaded_drawable(&self) -> bool {
        self.world.shaded_offered && self.game_scene.pack.is_some()
    }

    /// Whether the world is drawn in Shaded this frame: a person chose it and it can be.
    pub fn world_shaded(&self) -> bool {
        self.world.mode == Some(ShadingMode::Shaded) && self.world_shaded_drawable()
    }

    /// Mark, over a Shaded frame of the world, what the game's default shader drew in place of its own and what was not drawn, or mark nothing.
    pub fn mark_world_refusals(&mut self, marked: bool) {
        self.renderer.set_world_refusals_marked(marked);
        self.world.marks_refused = marked;
    }

    /// Whether the overlay marks what its own shader does not draw of a Shaded world.
    pub fn world_refusals_marked(&self) -> bool {
        self.world.marks_refused
    }

    /// How many pipelines the Shaded frames of the world still wait for: what one of them draws is left out until it comes.
    pub fn world_shaded_waiting(&self) -> usize {
        let report = self
            .renderer
            .world_fed_report()
            .filter(|_| self.world_shaded());
        report.map_or(0, |report| report.pipelines.building())
    }

    /// What the last Shaded frame of the world drew by the game's own programs and left out; none where it is not drawn by them.
    pub fn world_shaded_report(&self) -> Option<or_renderer::world::FedReport> {
        let report = self
            .renderer
            .world_fed_report()
            .filter(|_| self.world_shaded());
        report.cloned()
    }

    /// Make the frame of the game's own programs ready for a world where `shaded`, with no drawable's surfaces in it, and give it back to a drawable's viewport where not.
    pub(super) fn frame_world_shaded(&mut self, shaded: bool) {
        let pack = self.game_scene.pack.clone().filter(|_| shaded);
        let Some(pack) = pack else {
            if self.world.shaded_for.take().is_some() {
                self.renderer.set_world_pack(&self.device, None);
                self.renderer.clear_deferred();
            }
            return;
        };
        // ⚠ A drawable's viewport drawn in the same frame prepares its own surfaces into the one frame of the game's programs: they are no part of a world, and the frame is made empty again.
        let of_a_drawable = self.game_scene.key.is_some() || self.dressed.held.game_key.is_some();
        let made = self.world.shaded_for == Some(self.game_scene.pack_epoch);
        if made && self.renderer.has_deferred() && !of_a_drawable {
            return;
        }
        // What a drawable's viewport prepared is not the world's: its own path makes it again when it is shown.
        self.drop_game_scene();
        let made = self
            .renderer
            .prepare_deferred(&self.device, &self.queue, &pack, &[]);
        match made {
            Ok(_) => {
                self.renderer.set_world_pack(&self.device, Some(pack));
                self.world.shaded_for = Some(self.game_scene.pack_epoch);
            }
            Err(error) => {
                tracing::warn!(%error, "the frame of the game's programs did not prepare, so the world is drawn in Material");
                self.world.shaded_for = None;
                self.world.mode = Some(ShadingMode::Material);
            }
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
    pub fn refresh_world(&mut self, world_session: &crate::state::gta6::world::WorldSession) {
        let started = Instant::now();
        (self.world.cost.laid, self.world.cost.uploaded) = (false, (0, 0));
        self.lay_world(world_session);
        self.world.cost.refresh = started.elapsed();
    }

    fn lay_world(&mut self, world_session: &crate::state::gta6::world::WorldSession) {
        self.world.shown = true;
        self.world.frame += 1;
        // No program of GTA VI draws its world yet.
        self.frame_world_shaded(false);
        self.frame.mode = self.world_plain_mode();
        let bc = (self.device.features()).contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
        let budgets = self.world_budgets();
        let mut viewer = crate::state::gta6_world::worldview::viewer(world_session);
        let eye = viewer.camera.position;
        let now = Instant::now();
        let lead = self.world.was.map_or(eye, |(then, was)| {
            ahead(eye, was, now.duration_since(then).as_secs_f32())
        });
        let (time, more) = budget::taking(self.world.was.map(|(then, _)| now.duration_since(then)));
        self.world.was = Some((now, eye));

        viewer.order_reads();
        // The textures first, for half the time: one completes a model already on the device, where a model asks for more.
        let taking = Instant::now();
        self.upload_world_textures(&mut viewer, (&budgets, bc), (taking, time, more), eye);
        self.upload_world_models(&mut viewer, &budgets, (taking, time, more), eye);
        // ⚠ What a model will sample is asked for as its read ends, not once a frame has room to put it on the device: a frame lays out again to ask.
        let mut noted = false;
        viewer.each_read(|model, read| noted |= self.world.note_read(*model, read));
        self.world.changes += u64::from(noted);
        self.world.release_whole(viewer.reads_textures());
        self.world.cost.taking = taking.elapsed();

        let (width, height) = self.frame.desired_size;
        let aspect = width.max(1) as f32 / height.max(1) as f32;
        viewer.aspect = aspect;
        let selected = viewer.selected(&mut self.world.told);
        let (picked, shift) = (viewer.picked, viewer.picked_shift);
        let view_proj = viewer.camera.view_proj(aspect);
        let (lod_scale, fov_y) = (viewer.lod_scale, viewer.camera.fov_y);
        drop(viewer);
        let Some(selected) = selected else {
            host::hand_nothing((&mut self.renderer, &*self.device, &*self.queue));
            self.world.laid_for = None;
            self.world.drawn = WorldDrawn::default();
            return;
        };
        // ⚠ What is picked is marked from the layout: a pick made or let go lays the frame out again.
        // ⚠ So is the shift of a drag: each step of the drag lays what is picked out again.
        if (self.world.picked, self.world.shift) != (picked, shift) {
            (self.world.picked, self.world.shift) = (picked, shift);
            self.world.changes += 1;
        }
        // A swap opens the frame its last model is ready in: a model on the device and told, or one that never comes.
        let ready = |model: &ModelRef| match self.world.models.get(model) {
            Some(Slot::Ready { .. }) => !self.world.pending.contains_key(model),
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
            self.world.changes,
            lod_scale.to_bits(),
            height,
            open.iter().filter(|open| **open).count(),
        );
        if self.world.laid_for == Some(key) {
            return;
        }
        self.world.laid_for = Some(key);
        let laying = Instant::now();

        let view = View {
            frustum: Frustum::of(view_proj),
            view_proj,
            eye,
            lod_scale,
        };
        let (occluded, culled) = self
            .world
            .cull_and_place(&selected, open, &view, (picked, shift));
        let per_metre = textures::per_metre(height, fov_y);
        let (runs, touched) = self.world.collect_runs_and_touch_materials(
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
        let world = &mut self.world;
        let frame = world.frame;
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
    }

    /// Put arrived models from `viewer` into the store within this frame's time and byte budget.
    fn upload_world_models(
        &mut self,
        viewer: &mut Viewer,
        budgets: &Budgets,
        (taking, time, more): (Instant, Duration, u64),
        eye: Vec3,
    ) {
        let world = &mut self.world;
        let frame = world.frame;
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
                    let slot = world.put(&self.device, &self.queue, budgets, &read, (frame, eye));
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
        let world = &mut self.world;
        let frame = world.frame;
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
            // A colour map that is not on the device is a mid grey, never the white of no map.
            let colour = (material.colour).map(|key| world.textures.of(key).1.unwrap_or(&grey));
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
        let mut viewer = crate::state::gta6_world::worldview::viewer(world_session);
        viewer.see_models(in_view);
        viewer.want_textures(wanted);
    }

    /// Gather one draw for each mesh of each visible run and hand them to the renderer.
    fn emit_world_draws(&mut self, selected: &Selected, runs: &[Run]) -> usize {
        let world = &mut self.world;
        let mut gathered = host::Gathered::with_room(runs.len());
        for run in runs {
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
                let with = (made, material.making);
                let Some(drawn) =
                    host::drawn_mesh(&world.store, &mesh.place, &mut mesh.drawn, with, &None)
                else {
                    continue;
                };
                gathered.draw(
                    drawn,
                    (material.bucket, made.key()),
                    &mesh.place,
                    (world.layout.run(run.slot), run.away),
                    &world.layout.picked_laid,
                );
            }
        }
        let on = (&mut self.renderer, &*self.device, &*self.queue);
        gathered.hand(on, &world.layout.laid, &world.layout.picked_laid)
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
        let world = &mut self.world;
        let frame = world.frame;
        let (pages, page_bytes) = world.store.held();
        let (textures, textures_unread) = world.textures.counts();
        world.drawn = WorldDrawn {
            selected: selected.instances.len(),
            seen: world.layout.seen.len(),
            draws,
            models: world.models.len(),
            textures,
            textures_unread,
            bytes: page_bytes + world.textures.bytes,
            pages,
        };
        world.evict(budgets, frame, eye);
        world.compact((&self.device, &self.queue), budgets);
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
        if !self.world.shown {
            self.frame_world_shaded(false);
        }
        if !self.world.shown && self.renderer.has_world() {
            host::hand_nothing((&mut self.renderer, &*self.device, &*self.queue));
            self.world.laid_for = None;
            self.world.plain.forget_layout();
        }
    }
}

impl WorldGpu {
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
