//! A world drawn through the seam in the renderer's plain pass, in Material: whatever session
//! feeds it, each model's levels go to the store as their file lays their vertices, and each mesh
//! draws with one surface of a colour map, under the key light and over the background the
//! viewport has.
//!
//! ⚠ No texture of GTA V states its colour space, so the space is the slot's: a map a surface asks
//! for as its colour is read as sRGB, as the game's own programs read a diffuse map.
//!
//! ⚠ No normal map is bound: how a title packs one is its programs' to say, and a map read the
//! wrong way lights every surface wrongly, where the vertex normal lights it plainly.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{Mat4, Vec3};
use or_renderer::{Frustum, WorldBucket, WorldInstance, WorldMesh};
use or_world::model::{Alpha, AssetKey, Instances, Surface, Texture, TextureAsk, TextureFormat};
use or_world::streaming::{NodeId, NodeState};

use super::budget::{may_take, taking, Budgets};
use super::host;
use super::layout::level;
use super::textures::upload;
use super::{RenderBridge, WorldDrawn};
use crate::render::viewport::world_lights;
use crate::state::gta6_world::worldview::CpuTexture;
use crate::state::world_session::{ArrivedModel, Selection, WorldFeed};
use or_renderer::game_shaders::gta5::Shader;
use or_renderer::game_shaders::store::{Store, Stored};
use or_renderer::world::{shadow::CasterTiles, FedEntity, FedMaterial, WorldBatch};
use or_renderer::ShadingMode;
use or_world_gta5::grass::{GrassList, RAW_INSTANCE};
use or_world_gta5::lights::ModelLight;
use or_world_gta5::profile::{self, EntityWord};

/// How many frames a model or a texture goes unused before it may be let go.
const IDLE_FRAMES: u64 = 180;
/// The radius an instance that states none is culled by, in metres.
const LEAST_RADIUS: f32 = 1.0;
/// The longest side a colour map is asked for at, by how far the nearest thing it draws stands: under each distance in metres, that many pixels.
const PIXELS_BY_DISTANCE: [(f32, u32); 4] = [(30.0, 1024), (90.0, 512), (300.0, 256), (900.0, 128)];
/// The longest side asked for past the last of those distances.
const FAR_PIXELS: u32 = 64;

/// A texture by its scope and its name.
type MapKey = (AssetKey, u64);

struct Mesh {
    place: Stored,
    material: u32,
    /// Every map its material binds, each by the hash of its sampler's name.
    bound: Arc<[(u32, MapKey)]>,
    /// The mesh as the renderer draws it, and the makings of its materials it was built with.
    drawn: Option<(Arc<WorldMesh>, (u64, u64))>,
    /// Its shader as its file states it, which a game's own programs draw it with.
    shader: Option<Arc<Shader>>,
    /// What a Shaded frame draws it with, and the maps it was made of by their stamps.
    fed: host::Fed,
}

struct Lod {
    until: f32,
    meshes: Vec<Mesh>,
}

enum Slot {
    Ready {
        lods: Vec<Lod>,
        bytes: u64,
        /// The frame a selection last held it in.
        held: u64,
        /// The lights the model carries, and the box they are matched against a map's far lights by.
        lights: Arc<[ModelLight]>,
        light_box: Option<(Vec3, Vec3)>,
    },
    Missing,
}

struct Map {
    /// On the device; `None` for one that did not read or did not go there.
    view: Option<wgpu::TextureView>,
    /// The same texels read as the file stores them, which a game's own program samples.
    stored: Option<wgpu::TextureView>,
    bytes: u64,
    /// The size it was asked for at, and whether what came is the largest there is.
    got: u32,
    top: bool,
    used: u64,
    /// Counted up each time it comes to the device.
    stamp: u64,
}

struct Material {
    colour: Option<MapKey>,
    bucket: WorldBucket,
    /// What it draws with, and the stamp of its colour map when it was made.
    made: host::Made,
    making: u64,
    /// The frame a run last drew with it, and how near the nearest of that frame stood.
    touched: u64,
    away: f32,
}

/// What a layout was made for: the session, the selection, the camera, what is on the device, the height of the screen, and for a Shaded frame the tiles its shadow is cast into.
type LaidFor = (u64, u64, [u32; 16], u64, u32, Option<u64>);

/// A world fed through the seam, on the device.
#[derive(Default)]
pub(in crate::render::viewport) struct Plain {
    /// The session whose models and textures are held.
    of: Option<u64>,
    /// Whether a session asked for this path this frame.
    pub(in crate::render::viewport) shown: bool,
    models: HashMap<AssetKey, Slot>,
    model_bytes: u64,
    store: Store,
    maps: HashMap<MapKey, Map>,
    map_bytes: u64,
    /// The size each map is waited for at.
    asked: HashMap<MapKey, u32>,
    stamps: u64,
    materials: Vec<Material>,
    material_of: HashMap<(Option<MapKey>, WorldBucket), u32>,
    /// A mid grey of one pixel, made at the first layout; the inner `None` on a device that made none.
    grey: Option<Option<wgpu::TextureView>>,
    frame: u64,
    changes: u64,
    laid_for: Option<LaidFor>,
    laid: Vec<WorldInstance>,
    spheres: Vec<[f32; 4]>,
    /// What the game sets for a draw of each instance laid, for a Shaded frame.
    entities: Vec<FedEntity>,
    /// How many of the instances laid hand their ambient scales over to the time cycle, and are drawn at one.
    asking: usize,
    /// The node the session's person picked, marked over the frame.
    picked: Option<NodeId>,
    /// Where what is picked stands among `laid`.
    picked_laid: Vec<u32>,
    /// What the picked node is drawn through, over where the selection stands it: a drag not yet applied.
    shift: Option<Mat4>,
    was: Option<Instant>,
    /// The instances of each grass list a Shaded frame drew as a batch, on the device.
    batch_buffers: BatchBuffers,
    layouts: u64,
}

fn bucket_of(alpha: Alpha) -> WorldBucket {
    match alpha {
        Alpha::Opaque => WorldBucket::Opaque,
        Alpha::Cutout(_) => WorldBucket::Cutout,
        Alpha::Blend => WorldBucket::Blend,
    }
}

/// The format the device reads a texture of `format` in, as sRGB where it is a colour.
fn device_format(format: TextureFormat) -> wgpu::TextureFormat {
    use wgpu::TextureFormat as F;
    match format {
        // ⚠ Coverage alone is spread to four channels before it goes: see `on_device`.
        TextureFormat::Rgba8 | TextureFormat::A8 => F::Rgba8UnormSrgb,
        TextureFormat::Bc1 => F::Bc1RgbaUnormSrgb,
        TextureFormat::Bc2 => F::Bc2RgbaUnormSrgb,
        TextureFormat::Bc3 => F::Bc3RgbaUnormSrgb,
        // One and two channels have no sRGB form: a colour stored so is read as it is.
        TextureFormat::Bc4 => F::Bc4RUnorm,
        TextureFormat::Bc5 => F::Bc5RgUnorm,
        TextureFormat::Bc7 => F::Bc7RgbaUnormSrgb,
    }
}

/// `texture` as the device takes it: its levels as they are, but for coverage alone, which a sampler reads as black under that coverage.
fn on_device(texture: &Texture) -> CpuTexture {
    let levels = match texture.format {
        TextureFormat::A8 => (texture.levels.iter())
            .map(|level| level.iter().flat_map(|a| [0, 0, 0, *a]).collect())
            .collect(),
        _ => texture.levels.clone(),
    };
    CpuTexture {
        width: texture.width,
        height: texture.height,
        format: device_format(texture.format),
        levels,
    }
}

/// The longest side a colour map is asked for at where the nearest thing it draws stands `away` metres off.
fn pixels_at(away: f32) -> u32 {
    let near = PIXELS_BY_DISTANCE.iter().find(|(under, _)| away < *under);
    near.map_or(FAR_PIXELS, |(_, pixels)| *pixels)
}

impl Plain {
    /// Have the next frame lay the world out again: the renderer no longer holds what the last layout gave it.
    pub(in crate::render::viewport) fn forget_layout(&mut self) {
        self.laid_for = None;
    }

    /// Let go of everything held of the session before, and hold `id`'s from here on.
    fn begin(&mut self, id: u64) {
        if self.of == Some(id) {
            return;
        }
        *self = Self {
            of: Some(id),
            frame: self.frame,
            changes: self.changes + 1,
            ..Self::default()
        };
    }

    fn material(&mut self, surface: &Surface) -> u32 {
        let colour = surface.colour.map(|ask| (ask.scope, ask.name));
        let key = (colour, bucket_of(surface.alpha));
        if let Some(found) = self.material_of.get(&key) {
            return *found;
        }
        let at = self.materials.len() as u32;
        self.materials.push(Material {
            colour,
            bucket: key.1,
            made: None,
            making: 0,
            touched: 0,
            away: f32::INFINITY,
        });
        self.material_of.insert(key, at);
        at
    }

    /// Put `model` in the pages; `None` where none of its meshes found room.
    fn put(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        budgets: &Budgets,
        model: &ArrivedModel,
    ) -> Option<Slot> {
        let (mut lods, mut bytes) = (Vec::with_capacity(model.lods.len()), 0);
        for lod in &model.lods {
            let mut meshes = Vec::with_capacity(lod.meshes.len());
            for mesh in &lod.meshes {
                let put = (self.store).put_bytes(
                    device,
                    queue,
                    &budgets.sizes(),
                    &mesh.layout,
                    &mesh.vertices,
                    &mesh.indices,
                );
                let Ok(place) = put else {
                    continue;
                };
                bytes += self.store.bytes(&place);
                let bound = mesh.maps.iter();
                meshes.push(Mesh {
                    place,
                    material: self.material(&mesh.surface),
                    bound: (bound.map(|(sampler, ask)| (*sampler, (ask.scope, ask.name))))
                        .collect(),
                    drawn: None,
                    shader: mesh.shader.clone(),
                    fed: None,
                });
            }
            lods.push(Lod {
                until: lod.until,
                meshes,
            });
        }
        if bytes == 0 {
            return None;
        }
        self.model_bytes += bytes;
        Some(Slot::Ready {
            lods,
            bytes,
            held: self.frame,
            lights: Arc::clone(&model.lights),
            light_box: model.light_box,
        })
    }

    /// Hold what came for `ask`, its view with its bytes and its longest side, or that nothing came; the bytes that went to the device.
    fn took_map(&mut self, ask: &TextureAsk, made: Option<(wgpu::TextureView, u64, u32)>) -> u64 {
        let key = (ask.scope, ask.name);
        if self.asked.get(&key) == Some(&ask.pixels) {
            self.asked.remove(&key);
        }
        self.stamps += 1;
        let map = match made {
            Some((view, bytes, longest)) => Map {
                stored: Some(super::textures::as_stored(&view)),
                view: Some(view),
                bytes,
                got: ask.pixels,
                top: longest < ask.pixels,
                used: self.frame,
                stamp: self.stamps,
            },
            None => {
                // ⚠ A larger answer that did not come leaves the smaller one in place, for good: its bytes are counted already.
                if let Some(held) = self.maps.get_mut(&key).filter(|held| held.view.is_some()) {
                    held.top = true;
                    return 0;
                }
                Map {
                    view: None,
                    stored: None,
                    bytes: 0,
                    got: ask.pixels,
                    top: true,
                    used: self.frame,
                    stamp: self.stamps,
                }
            }
        };
        let bytes = map.bytes;
        self.map_bytes += bytes;
        if let Some(old) = self.maps.insert(key, map) {
            self.map_bytes -= old.bytes;
        }
        bytes
    }

    fn free(&mut self, model: AssetKey) {
        if let Some(Slot::Ready { lods, bytes, .. }) = self.models.remove(&model) {
            for mesh in lods.into_iter().flat_map(|lod| lod.meshes) {
                self.store.free(mesh.place);
            }
            self.model_bytes -= bytes;
        }
    }

    /// Let the models no selection held for a while go until the rest fit `budget`, the longest unheld first; those that went.
    fn evict_models(&mut self, budget: u64) -> Vec<AssetKey> {
        if self.model_bytes <= budget {
            return Vec::new();
        }
        let before = self.frame.saturating_sub(IDLE_FRAMES);
        let mut idle: Vec<(u64, AssetKey)> = (self.models.iter())
            .filter_map(|(key, slot)| match slot {
                Slot::Ready { held, .. } if *held < before => Some((*held, *key)),
                _ => None,
            })
            .collect();
        idle.sort_unstable();
        let mut gone = Vec::new();
        for (_, key) in idle {
            if self.model_bytes <= budget {
                break;
            }
            self.free(key);
            gone.push(key);
        }
        gone
    }

    /// Let the maps no material sampled for a while go until the rest fit `budget`, the longest unused first.
    fn evict_maps(&mut self, budget: u64) -> usize {
        if self.map_bytes <= budget {
            return 0;
        }
        let before = self.frame.saturating_sub(IDLE_FRAMES);
        let mut idle: Vec<(u64, MapKey)> = (self.maps.iter())
            .filter(|(_, map)| map.view.is_some() && map.used < before)
            .map(|(key, map)| (map.used, *key))
            .collect();
        idle.sort_unstable();
        let mut gone = 0;
        for (_, key) in idle {
            if self.map_bytes <= budget {
                break;
            }
            if let Some(map) = self.maps.remove(&key) {
                self.map_bytes -= map.bytes;
                gone += 1;
            }
        }
        gone
    }
}

/// Make what a game's own programs draw `mesh` with again where a map it binds came to the device, left it or came again since: its shader as its file states it, with each of its maps that is on the device read as the file stores it.
fn fed_again(mesh: &mut Mesh, maps: &HashMap<MapKey, Map>) {
    let Some(shader) = &mesh.shader else {
        mesh.fed = None;
        return;
    };
    let on_device = |key: &MapKey| {
        maps.get(key)
            .and_then(|map| Some((map.stored.as_ref()?, map)))
    };
    // One past the stamps of its maps, so that a material of no map on the device is counted too.
    let stamps = mesh.bound.iter().filter_map(|(_, key)| on_device(key));
    let making = stamps.fold(1u64, |sum, (_, map)| {
        sum.wrapping_mul(1_000_003).wrapping_add(map.stamp)
    });
    if mesh.fed.as_ref().is_some_and(|(_, of)| *of == making) {
        return;
    }
    let textures = mesh.bound.iter().filter_map(|(sampler, key)| {
        let (stored, _) = on_device(key)?;
        Some((*sampler, stored.clone()))
    });
    let fed = FedMaterial {
        effect: shader.effect,
        bucket: shader.bucket,
        skinned: shader.skinned,
        parameters: shader.parameters.clone(),
        textures: textures.collect(),
    };
    mesh.fed = Some((Arc::new(fed), making));
}

/// What one frame laid out of a selection: the instances seen, in runs a model and level.
struct Runs {
    /// Each run's model among the selection's, its level, where its instances start and end in the layout, and how near its nearest stands.
    runs: Vec<(u32, u32, std::ops::Range<u32>, f32)>,
    seen: usize,
    /// The grass lists a Shaded frame draws each as one batch.
    batches: Vec<BatchRun>,
}

/// A grass list a Shaded frame draws as one batch by the game's instanced programs.
struct BatchRun {
    node: NodeId,
    /// Its model among the selection's, and the level it is drawn at.
    model: u32,
    level: u32,
    fade: f32,
    /// How near its box stands.
    away: f32,
}

/// The grass lists of a selection's bodies by their nodes, for a frame the game's programs draw.
type GrassLists<'a> = HashMap<NodeId, &'a GrassList>;

/// The buffer of a batch's instances as the game's programs read them, how many it holds, and the layout that last drew it.
type BatchBuffers = HashMap<u64, (wgpu::Buffer, u32, u64)>;

/// Look up the ready LOD of `model` at `level` in `models` and mark it held in `frame`.
fn hold_lod<'a>(
    models: &'a mut HashMap<AssetKey, Slot>,
    instances: &Instances,
    (model, level, frame): (u32, u32, u64),
) -> Option<&'a mut Lod> {
    let named = instances.models.get(model as usize)?;
    let Slot::Ready { lods, held, .. } = models.get_mut(named)? else {
        return None;
    };
    *held = frame;
    lods.get_mut(level as usize)
}

/// Build or reuse the drawn mesh for `mesh` when its material is ready, updating shader bindings if `shaded`.
fn drawn_for(
    mesh: &mut Mesh,
    (store, materials, maps): (&Store, &[Material], &HashMap<MapKey, Map>),
    shaded: bool,
) -> Option<(Arc<WorldMesh>, WorldBucket, usize)> {
    let material = &materials[mesh.material as usize];
    let (made, _) = material.made.as_ref()?;
    match shaded {
        true => fed_again(mesh, maps),
        false => mesh.fed = None,
    }
    let with = (made, material.making);
    let drawn = host::drawn_mesh(store, &mesh.place, &mut mesh.drawn, with, &mesh.fed)?;
    Some((drawn, material.bucket, made.key()))
}

impl RenderBridge {
    /// Draw the world `feed` hands this frame in the plain pass: put what arrived on the device, and lay out the instances of its last selection the camera sees.
    pub fn refresh_world_feed(&mut self, feed: &mut dyn WorldFeed) {
        let started = Instant::now();
        self.world.shown = true;
        let shaded = self.world_shaded();
        self.frame_world_shaded(shaded);
        // ⚠ Asked again: a frame that did not prepare is drawn in Material.
        let shaded = self.world_shaded();
        self.frame.mode = if shaded {
            ShadingMode::Shaded
        } else {
            self.world_plain_mode()
        };
        let bc = (self.device.features()).contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
        let budgets = self.world_budgets();
        self.world.plain.begin(feed.id());
        let plain = &mut self.world.plain;
        plain.shown = true;
        plain.frame += 1;
        let now = Instant::now();
        let (time, more) = taking(plain.was.map(|then| now.duration_since(then)));
        plain.was = Some(now);

        // The textures first, for half the time: one completes a model already drawn.
        let taken = Instant::now();
        self.upload_arrived_textures(feed, (&budgets, bc), (taken, time, more));
        self.upload_arrived_models(feed, &budgets, (taken, time, more));

        let camera = feed.camera();
        let (width, height) = self.frame.desired_size;
        let aspect = width.max(1) as f32 / height.max(1) as f32;
        let view_proj = camera.view_proj(aspect);
        // What is picked is laid out again with its tint, as anything that changed on the device is.
        let (picked, shift) = (feed.picked_node(), feed.picked_shift());
        let plain = &mut self.world.plain;
        if (plain.picked, plain.shift) != (picked, shift) {
            (plain.picked, plain.shift) = (picked, shift);
            plain.changes += 1;
        }
        let Some(selection) = feed.selection() else {
            host::hand_nothing((&mut self.renderer, &*self.device, &*self.queue));
            self.renderer.set_world_batches(Vec::new());
            self.renderer.set_world_lights(Default::default());
            self.world.plain.laid_for = None;
            self.world.drawn = WorldDrawn::default();
            return;
        };
        // A Shaded frame is handed what casts the sun's shadow into its view from out of sight as well.
        let casters = shaded
            .then(|| self.renderer.world_caster_tiles(&camera.as_orbit()))
            .flatten();
        // Nothing moved, arrived or left: the device holds this frame's instances already.
        let key = (
            feed.id(),
            selection.version,
            view_proj.to_cols_array().map(f32::to_bits),
            self.world.plain.changes,
            height,
            shaded.then(|| {
                let lit = self.world.lit_by.map_or(0, |lit_by| lit_by.stamp());
                casters.as_ref().map_or(0, CasterTiles::stamp) ^ lit
            }),
        );
        if self.world.plain.laid_for == Some(key) {
            self.world.cost.refresh = started.elapsed();
            return;
        }
        self.world.plain.laid_for = Some(key);

        let instances = &selection.instances;
        let seen = (view_proj, camera.position);
        let grass = self.gather_grass_and_lights(&selection, shaded, seen);
        let runs = (self.world.plain).lay(instances, seen, casters.as_ref(), (shaded, &grass));
        self.schedule_texture_asks(feed, instances, &runs, (&budgets, bc));
        let gathered = (self.world.plain).gather_draws(instances, &runs, shaded);
        self.emit_batches(instances, &runs, &grass);

        let on = (&mut self.renderer, &*self.device, &*self.queue);
        let draws = gathered.hand(on, &self.world.plain.laid, &self.world.plain.picked_laid);
        // What the cascades of the sun's shadow cull an entity by, and what the game sets for a draw of each.
        self.renderer.set_world_spheres(&self.world.plain.spheres);
        self.renderer.set_world_entities(&self.world.plain.entities);
        self.record_and_evict_idle(feed, instances, (runs.seen, draws), &budgets);
        self.world.cost.refresh = started.elapsed();
    }

    /// Put arrived textures onto the device within this frame's time and byte budget.
    fn upload_arrived_textures(
        &mut self,
        feed: &mut dyn WorldFeed,
        (budgets, bc): (&Budgets, bool),
        (taken, time, more): (Instant, Duration, u64),
    ) {
        let plain = &mut self.world.plain;
        let mut uploaded = 0u64;
        while uploaded < budgets.textures_a_frame * more && may_take(taken, uploaded, time / 2) {
            let Some((ask, read)) = feed.take_texture() else {
                break;
            };
            let made = read.as_ref().and_then(|texture| {
                let cpu = on_device(texture);
                let (view, bytes) = upload(&self.device, &self.queue, &cpu, bc, budgets.most_side)?;
                Some((view, bytes, texture.width.max(texture.height)))
            });
            uploaded += plain.took_map(&ask, made);
            plain.changes += 1;
        }
    }

    /// Put arrived models into the store within this frame's time and byte budget.
    fn upload_arrived_models(
        &mut self,
        feed: &mut dyn WorldFeed,
        budgets: &Budgets,
        (taken, time, more): (Instant, Duration, u64),
    ) {
        let plain = &mut self.world.plain;
        let mut uploaded = 0u64;
        while uploaded < budgets.models_a_frame * more && may_take(taken, uploaded, time) {
            let Some((model, read)) = feed.take_model() else {
                break;
            };
            plain.free(model);
            let before = plain.model_bytes;
            let put = |r| plain.put(&self.device, &self.queue, budgets, r);
            let slot = read.as_ref().and_then(put);
            uploaded += plain.model_bytes - before;
            let state = slot.is_some().then_some(NodeState::Ready);
            feed.tell(model, state.unwrap_or(NodeState::Absent));
            plain.models.insert(model, slot.unwrap_or(Slot::Missing));
            plain.changes += 1;
        }
    }

    /// Collect a Shaded frame's grass lists and world lights from `selection`.
    fn gather_grass_and_lights<'a>(
        &mut self,
        selection: &'a Selection,
        shaded: bool,
        (view_proj, eye): (Mat4, Vec3),
    ) -> GrassLists<'a> {
        // A Shaded frame draws a grass list of a GTA V body as the game does, every instance by one draw.
        let mut grass = GrassLists::new();
        let keyed = selection.body_keys.iter().zip(&selection.bodies);
        for (key, body) in keyed.filter(|_| shaded) {
            let Some(body) = or_world_gta5::Body::of_gta5(&**body) else {
                continue;
            };
            let (first, lists) = body.grass();
            for (node, list) in (first..).zip(lists) {
                grass.insert((*key, node), list);
            }
        }
        // The lights of the models on the device and of the maps the selection stands on, where the game's programs draw the frame under a day.
        let plain = &self.world.plain;
        let instances = &selection.instances;
        let (lights, lit) = match self.world.lit_by.filter(|_| shaded) {
            Some(lit_by) => {
                let carried =
                    |model: u32| match plain.models.get(instances.models.get(model as usize)?)? {
                        Slot::Ready {
                            lights, light_box, ..
                        } => Some((&lights[..], *light_box)),
                        Slot::Missing => None,
                    };
                let mut far = selection.bodies.iter().map(|body| body.lights());
                let seen = (&Frustum::of(view_proj), eye);
                world_lights::gathered(instances, &carried, &mut far, &lit_by, seen)
            }
            None => Default::default(),
        };
        self.renderer.set_world_lights(lights);
        self.world.lights_drawn = lit;
        grass
    }

    /// Touch materials for `runs`, rebuild changed surfaces, and send wanted texture asks to `feed`.
    fn schedule_texture_asks(
        &mut self,
        feed: &mut dyn WorldFeed,
        instances: &Instances,
        runs: &Runs,
        (budgets, bc): (&Budgets, bool),
    ) {
        let plain = &mut self.world.plain;
        let frame = plain.frame;
        // Each material a run draws with, with how near it is seen; and, where the budgets say every map is taken, each map a mesh of a run binds.
        let mut bound_near: HashMap<MapKey, f32> = HashMap::new();
        let of_runs = (runs.runs.iter()).map(|(model, level, _, away)| (model, level, away));
        let of_batches = (runs.batches.iter()).map(|run| (&run.model, &run.level, &run.away));
        for (model, level, away) in of_runs.chain(of_batches) {
            let Some(Slot::Ready { lods, .. }) =
                (instances.models.get(*model as usize)).and_then(|key| plain.models.get(key))
            else {
                continue;
            };
            let Some(lod) = lods.get(*level as usize) else {
                continue;
            };
            for mesh in &lod.meshes {
                let m = &mut plain.materials[mesh.material as usize];
                if m.touched != frame {
                    m.away = *away;
                }
                (m.touched, m.away) = (frame, m.away.min(*away));
                if budgets.every_map {
                    for (_, key) in mesh.bound.iter() {
                        let near = bound_near.entry(*key).or_insert(*away);
                        *near = near.min(*away);
                    }
                }
            }
        }
        // ⚠ Made once: a device that takes no texture of one pixel draws what has no map as white.
        let grey = plain
            .grey
            .get_or_insert_with(|| {
                let grey = CpuTexture {
                    width: 1,
                    height: 1,
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    levels: vec![vec![128, 128, 128, 255]],
                };
                upload(&self.device, &self.queue, &grey, bc, budgets.most_side).map(|(v, _)| v)
            })
            .clone();
        let mut wanted: Vec<(f32, TextureAsk)> = Vec::new();
        let mut asked_now: HashSet<MapKey> = HashSet::new();
        let asked = &plain.asked;
        let mut want = |key: MapKey, away: f32, pixels: u32| {
            // ⚠ Held to the size it is waited for at: an ask that grew with every step of the camera would be read once a step.
            let pixels = asked.get(&key).copied().unwrap_or(pixels);
            if asked_now.insert(key) {
                let ask = TextureAsk {
                    scope: key.0,
                    name: key.1,
                    pixels,
                };
                wanted.push((away, ask));
            }
        };
        for material in &mut plain.materials {
            if material.touched != frame {
                continue;
            }
            let pixels = pixels_at(material.away);
            let (mut stamp, mut view) = (0, None);
            if let Some(key) = material.colour {
                match plain.maps.get_mut(&key) {
                    Some(map) => {
                        map.used = frame;
                        (stamp, view) = (map.stamp, map.view.clone());
                        if map.view.is_some() && !map.top && pixels > map.got {
                            want(key, material.away, pixels);
                        }
                    }
                    None => want(key, material.away, pixels),
                }
            }
            // A colour map that is not on the device is a mid grey, never the white of no map.
            let colour = material.colour.and(view.as_ref().or(grey.as_ref()));
            host::make_again(
                (&self.renderer, &*self.device),
                (&mut material.made, &mut material.making),
                material.bucket,
                colour,
                stamp,
            );
        }
        // The maps a material binds beside its colour are sized and kept as its colour map is: nothing of a plain mode samples them, and a game's programs will.
        for (key, away) in bound_near {
            let pixels = pixels_at(away);
            let held = plain.maps.get_mut(&key).map(|map| {
                map.used = frame;
                map.view.is_none() || map.top || pixels <= map.got
            });
            // Asked for where it is not on the device, or is there smaller than it is seen at.
            if held != Some(true) {
                want(key, away, pixels);
            }
        }
        plain.asked = (wanted.iter())
            .map(|(_, a)| ((a.scope, a.name), a.pixels))
            .collect();
        feed.want_textures(wanted);
    }

    /// Build instanced grass batches for `runs` and hand them to the renderer.
    fn emit_batches(&mut self, instances: &Instances, runs: &Runs, grass: &GrassLists<'_>) {
        let plain = &mut self.world.plain;
        plain.layouts += 1;
        let mut batches = Vec::with_capacity(runs.batches.len());
        for run in &runs.batches {
            let Some(list) = grass.get(&run.node) else {
                continue;
            };
            let key = (run.model, run.level, plain.frame);
            let Some(lod) = hold_lod(&mut plain.models, instances, key) else {
                continue;
            };
            let ctx = (&plain.store, plain.materials.as_slice(), &plain.maps);
            let meshes = (lod.meshes.iter_mut())
                .filter_map(|mesh| drawn_for(mesh, ctx, true).map(|(drawn, _, _)| drawn))
                .collect();
            // ⚠ By where the list's records lie and what it states of itself: a body read again lays them elsewhere, and its buffer is then made again.
            let id = {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                let at = std::ptr::from_ref::<GrassList>(list) as usize;
                (at, run.node, list.archetype, list.instances.len()).hash(&mut hasher);
                list.min.to_array().map(f32::to_bits).hash(&mut hasher);
                hasher.finish()
            };
            let (buffer, count, used) = plain.batch_buffers.entry(id).or_insert_with(|| {
                let raw = list.raw_instances();
                let contents = (!raw.is_empty()).then_some(raw.as_slice());
                let desc = wgpu::util::BufferInitDescriptor {
                    label: Some("world-grass-batch"),
                    // A list of no instance still binds a record.
                    contents: contents.unwrap_or(&[0; RAW_INSTANCE]),
                    usage: wgpu::BufferUsages::STORAGE,
                };
                let buffer = wgpu::util::DeviceExt::create_buffer_init(&*self.device, &desc);
                (buffer, list.instances.len() as u32, 0)
            });
            *used = plain.layouts;
            let centre = (list.min + list.max) / 2.0;
            let radius = (list.max - list.min).length() / 2.0;
            let values = profile::draw_values(EntityWord::UNSTATED, run.fade);
            batches.push(WorldBatch {
                id,
                meshes,
                raw: buffer.clone(),
                count: *count,
                parameters: (list.draw_parameters().into_iter())
                    .map(|(name, numbers)| (or_io::hash::string_hash_str(name), numbers))
                    .collect(),
                sphere: [centre.x, centre.y, centre.z, radius.max(LEAST_RADIUS)],
                entity: values.into(),
            });
        }
        let layouts = plain.layouts;
        (plain.batch_buffers).retain(|_, (_, _, used)| *used == layouts);
        self.renderer.set_world_batches(batches);
    }

    /// Hold models named by `instances`, record drawn counts, and evict idle models and maps past `budgets`.
    fn record_and_evict_idle(
        &mut self,
        feed: &mut dyn WorldFeed,
        instances: &Instances,
        (seen, draws): (usize, usize),
        budgets: &Budgets,
    ) {
        let plain = &mut self.world.plain;
        let frame = plain.frame;
        // A model the selection names is held though the camera looks away from it.
        for named in &instances.models {
            if let Some(Slot::Ready { held, .. }) = plain.models.get_mut(named) {
                *held = frame;
            }
        }
        let (pages, page_bytes) = plain.store.held();
        let on_device = plain.maps.values().filter(|map| map.view.is_some()).count();
        self.world.drawn = WorldDrawn {
            selected: instances.len(),
            seen,
            draws,
            models: plain.models.len(),
            textures: on_device,
            textures_unread: plain.maps.len() - on_device,
            bytes: page_bytes + plain.map_bytes,
            pages,
        };
        for model in plain.evict_models(budgets.models_kept) {
            feed.tell(model, NodeState::Loading);
            plain.changes += 1;
        }
        if plain.evict_maps(budgets.textures_kept) > 0 {
            plain.changes += 1;
        }
    }

    /// How many of the entities the last Shaded frame was handed ask the time cycle for their ambient scales, a rule that is not read: they are drawn at one.
    pub fn world_asking_the_cycle(&self) -> usize {
        self.world.plain.asking
    }

    /// Have the next frame lay a fed world out again, as though the camera had moved.
    pub fn relay_world_feed(&mut self) {
        self.world.plain.forget_layout();
    }

    /// How many times a model or a texture of a fed world came to the device or left it.
    pub fn world_feed_changes(&self) -> u64 {
        self.world.plain.changes
    }
}

/// The three rows of an instance drawn through `shift` over where `rows` stand it.
pub(super) fn shifted_rows(shift: Mat4, rows: &[[f32; 4]; 3]) -> [[f32; 4]; 3] {
    let stood = Mat4::from_cols_array_2d(&[rows[0], rows[1], rows[2], [0.0, 0.0, 0.0, 1.0]]);
    // Rows were read as columns, so the product is taken the other way round and read back as rows.
    let moved = (stood * shift.transpose()).to_cols_array_2d();
    [moved[0], moved[1], moved[2]]
}

impl Plain {
    /// Gather one draw for each mesh of each visible run in `runs`.
    fn gather_draws(&mut self, instances: &Instances, runs: &Runs, shaded: bool) -> host::Gathered {
        let mut gathered = host::Gathered::with_room(runs.runs.len());
        let ctx = (&self.store, self.materials.as_slice(), &self.maps);
        for (model, level, range, away) in &runs.runs {
            let Some(lod) = hold_lod(&mut self.models, instances, (*model, *level, self.frame))
            else {
                continue;
            };
            for mesh in &mut lod.meshes {
                let Some((drawn, bucket, key)) = drawn_for(mesh, ctx, shaded) else {
                    continue;
                };
                gathered.draw(
                    drawn,
                    (bucket, key),
                    &mesh.place,
                    (range.clone(), *away),
                    &self.picked_laid,
                );
            }
        }
        gathered
    }

    /// Cull `instances` to what `view_proj` sees from `eye` and what casts into `casters` from out of its sight, each at the level its distance draws, laid a run a model and level.
    fn lay(
        &mut self,
        instances: &Instances,
        (view_proj, eye): (Mat4, Vec3),
        casters: Option<&CasterTiles>,
        (shaded, grass): (bool, &GrassLists<'_>),
    ) -> Runs {
        let frustum = Frustum::of(view_proj);
        // The distances each model's levels draw under, for those on the device.
        let untils: Vec<Option<Vec<f32>>> = (instances.models.iter())
            .map(|key| match self.models.get(key) {
                Some(Slot::Ready { lods, .. }) => Some(lods.iter().map(|lod| lod.until).collect()),
                _ => None,
            })
            .collect();
        // ⚠ The node itself and no twin of it: a drag moves the one entity its edit will.
        let shifted = (self.picked.zip(self.shift)).and_then(|(picked, shift)| {
            let at = instances.node.iter().position(|node| *node == picked)?;
            Some((at, shift))
        });
        let mut seen: Vec<(u64, f32, u32)> = Vec::new();
        let mut in_view = 0;
        let mut batches: Vec<BatchRun> = Vec::new();
        for (at, (model, sphere)) in instances.model.iter().zip(&instances.sphere).enumerate() {
            let Some(Some(untils)) = untils.get(*model as usize) else {
                continue;
            };
            // An instance of a grass list is drawn with its list, which is laid once.
            if let Some(list) = grass.get(&instances.node[at]) {
                if batches
                    .last()
                    .is_some_and(|run| run.node == instances.node[at])
                {
                    continue;
                }
                let centre = (list.min + list.max) / 2.0;
                let radius = ((list.max - list.min).length() / 2.0).max(LEAST_RADIUS);
                let in_sight = frustum.sees_sphere(centre, radius);
                if !in_sight && !casters.is_some_and(|tiles| tiles.reach(centre, radius)) {
                    continue;
                }
                in_view += usize::from(in_sight);
                let away = (centre.distance(eye) - radius).max(0.0);
                batches.push(BatchRun {
                    node: instances.node[at],
                    model: *model,
                    level: level(untils, away, 1.0) as u32,
                    fade: instances.fade[at],
                    away,
                });
                continue;
            }
            let mut centre = Vec3::new(sphere[0], sphere[1], sphere[2]);
            if let Some((_, shift)) = shifted.filter(|(moved, _)| *moved == at) {
                centre = shift.transform_point3(centre);
            }
            let radius = sphere[3].max(LEAST_RADIUS);
            match frustum.sees_sphere(centre, radius) {
                true => in_view += 1,
                false if casters.is_some_and(|tiles| tiles.reach(centre, radius)) => {}
                false => continue,
            }
            let away = (centre.distance(eye) - radius).max(0.0);
            let level = level(untils, away, 1.0) as u64;
            seen.push((u64::from(*model) << 8 | level.min(255), away, at as u32));
        }
        seen.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        // ⚠ With every instance of its model that stands exactly where it does: a title's files may
        // place one thing twice, and which of the two the device shows is the order they are drawn in.
        let picked = self.picked.and_then(|picked| {
            let at = instances.node.iter().position(|node| *node == picked)?;
            Some((instances.model[at], instances.rows[at]))
        });
        self.laid.clear();
        self.picked_laid.clear();
        self.spheres.clear();
        self.entities.clear();
        self.asking = 0;
        // What GTA V's profile makes of the word its body gave an instance, where the frame is drawn by the game's programs.
        let width = instances.width();
        let drawn_as = |at: usize| {
            let word = instances.words.get(at * width + or_world_gta5::WORDS - 1);
            let stated = word.filter(|_| shaded && width >= or_world_gta5::WORDS);
            stated.map(|word| profile::draw_values(EntityWord::of(*word), instances.fade[at]))
        };
        let mut runs: Vec<(u32, u32, std::ops::Range<u32>, f32)> = Vec::new();
        for (key, away, at) in &seen {
            let (model, level) = ((key >> 8) as u32, (key & 255) as u32);
            let here = self.laid.len() as u32;
            match runs.last_mut() {
                Some((m, l, range, _)) if (*m, *l) == (model, level) => range.end = here + 1,
                _ => runs.push((model, level, here..here + 1, *away)),
            }
            let at = *at as usize;
            if picked == Some((instances.model[at], instances.rows[at])) {
                self.picked_laid.push(here);
            }
            let [r, g, b] = instances.tint.get(at).copied().unwrap_or([1.0; 3]);
            let moved = shifted.filter(|(moved, _)| *moved == at);
            let (rows, sphere) = match moved {
                Some((_, shift)) => {
                    let [x, y, z, radius] = instances.sphere[at];
                    let centre = shift.transform_point3(Vec3::new(x, y, z));
                    // A scale under the drag grows what the sphere must hold.
                    let grown = shift.to_scale_rotation_translation().0.max_element();
                    (
                        shifted_rows(shift, &instances.rows[at]),
                        [centre.x, centre.y, centre.z, radius * grown.max(1.0)],
                    )
                }
                None => (instances.rows[at], instances.sphere[at]),
            };
            self.laid.push(WorldInstance {
                rows,
                tint: [r, g, b, instances.fade[at]],
            });
            let values = drawn_as(at);
            self.asking += usize::from(values.is_some_and(|values| values.asks_the_cycle));
            (self.entities).push(values.map_or_else(FedEntity::default, FedEntity::from));
            // The sphere it was kept by, which a Shaded frame culls each of its views by again.
            let [x, y, z, radius] = sphere;
            self.spheres.push([x, y, z, radius.max(LEAST_RADIUS)]);
        }
        Runs {
            runs,
            seen: in_view,
            batches,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::host::marks;
    use super::*;

    #[test]
    fn a_colour_map_is_read_as_srgb_wherever_its_format_has_such_a_form() {
        for format in [
            TextureFormat::Rgba8,
            TextureFormat::A8,
            TextureFormat::Bc1,
            TextureFormat::Bc2,
            TextureFormat::Bc3,
            TextureFormat::Bc7,
        ] {
            assert!(device_format(format).is_srgb(), "{format:?}");
        }
        for format in [TextureFormat::Bc4, TextureFormat::Bc5] {
            assert!(!device_format(format).is_srgb(), "{format:?}");
        }
    }

    /// A feed of `selection`, or of an empty one, and the models that arrive.
    #[derive(Default)]
    struct Fed {
        selection: Option<Arc<crate::state::world_session::Selection>>,
        models: Vec<(AssetKey, Option<ArrivedModel>)>,
        picked: Option<NodeId>,
        /// The textures the last frame waited for, and those that arrive.
        wanted: Vec<TextureAsk>,
        textures: Vec<(TextureAsk, Option<Texture>)>,
    }

    impl WorldFeed for Fed {
        fn id(&self) -> u64 {
            1
        }
        fn picked_node(&self) -> Option<NodeId> {
            self.picked
        }
        fn camera(&self) -> or_renderer::FlyCamera {
            or_renderer::FlyCamera {
                position: Vec3::ZERO,
                yaw: 0.0,
                pitch: 0.0,
                speed: 1.0,
                fov_y: 60f32.to_radians(),
                near: 0.5,
                far: 5000.0,
            }
        }
        fn selection(&self) -> Option<Arc<crate::state::world_session::Selection>> {
            Some(self.selection.clone().unwrap_or_default())
        }
        fn take_model(&mut self) -> Option<(AssetKey, Option<ArrivedModel>)> {
            self.models.pop()
        }
        fn take_texture(&mut self) -> Option<(TextureAsk, Option<Texture>)> {
            self.textures.pop()
        }
        fn tell(&mut self, _: AssetKey, _: NodeState) {}
        fn want_textures(&mut self, asks: Vec<(f32, TextureAsk)>) {
            self.wanted = asks.into_iter().map(|(_, ask)| ask).collect();
        }
    }

    #[test]
    fn a_fed_frame_is_drawn_in_the_plain_mode_chosen_for_a_world_and_in_shaded_only_where_offered_with_a_pack(
    ) {
        use or_renderer::ShadingMode;
        const WHAT: &str = "a_fed_frame_is_drawn_in_the_plain_mode_chosen_for_a_world";
        let Some((device, queue)) = crate::render::test_device(WHAT) else {
            return;
        };
        let mut bridge = RenderBridge::new(
            Arc::new(device),
            Arc::new(queue),
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        let mut fed = Fed::default();
        let mut drawn_in = |bridge: &mut RenderBridge| {
            bridge.begin_frame();
            bridge.refresh_world_feed(&mut fed);
            bridge.mode()
        };
        assert_eq!(drawn_in(&mut bridge), ShadingMode::Material);
        bridge.set_world_mode(ShadingMode::Solid);
        assert_eq!(drawn_in(&mut bridge), ShadingMode::Solid);
        // Shaded is not taken where no panel offers it, whatever a drawable's viewport left set; nor where one offers it and no pack of the game's shaders is read.
        bridge.set_world_mode(ShadingMode::Shaded);
        bridge.set_mode(ShadingMode::Shaded);
        assert_eq!(drawn_in(&mut bridge), ShadingMode::Solid);
        bridge.offer_world_shaded(true);
        bridge.set_world_mode(ShadingMode::Shaded);
        assert!(!bridge.world_shaded());
        assert_eq!(bridge.world_mode(), ShadingMode::Solid);
        assert_eq!(drawn_in(&mut bridge), ShadingMode::Solid);
        bridge.set_world_mode(ShadingMode::Wireframe);
        let wire = match bridge.world_wireframes() {
            true => ShadingMode::Wireframe,
            false => ShadingMode::Solid,
        };
        assert_eq!(drawn_in(&mut bridge), wire);
    }

    #[test]
    #[ignore = "needs a GPU adapter: acquisition can hang, not just fail"]
    fn a_fed_world_is_drawn_in_shaded_where_offered_with_a_pack_and_in_material_with_the_pack_withheld(
    ) {
        use or_renderer::ShadingMode;
        const WHAT: &str = "a_fed_world_is_drawn_in_shaded_where_offered_with_a_pack";
        let Some((device, queue)) = crate::render::test_device(WHAT) else {
            return;
        };
        let Ok(pack) = std::env::var("OPENRAGE_GAME_PACK") else {
            or_test_support::skip_install(WHAT, format_args!("OPENRAGE_GAME_PACK names no pack"));
            return;
        };
        let (device, queue) = (Arc::new(device), Arc::new(queue));
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut bridge = RenderBridge::new(Arc::clone(&device), Arc::clone(&queue), format);
        let mut fed = Fed::default();
        let mut drawn_in = |bridge: &mut RenderBridge, offered: bool| {
            bridge.begin_frame();
            bridge.offer_world_shaded(offered);
            bridge.refresh_world_feed(&mut fed);
            bridge.mode()
        };
        // A world opens in Material, and stays there once a pack is read: a person's mode is not switched under them.
        assert_eq!(drawn_in(&mut bridge, true), ShadingMode::Material);
        assert!(bridge.set_game_pack_path(std::path::Path::new(&pack)));
        assert_eq!(drawn_in(&mut bridge, true), ShadingMode::Material);
        // Chosen where it is offered, Shaded is what the frame is drawn in, by a frame of the game's programs made for the world.
        bridge.set_world_mode(ShadingMode::Shaded);
        assert_eq!(drawn_in(&mut bridge, true), ShadingMode::Shaded);
        assert!(bridge.renderer.has_deferred() && bridge.renderer.has_world_pack());
        assert!(bridge.world_shaded_report().is_some());
        // A world that is not offered it, as the Enhanced game's is not, is drawn in Material though Shaded stays chosen, and says nothing was drawn by a game's programs.
        assert_eq!(drawn_in(&mut bridge, false), ShadingMode::Material);
        assert_eq!(bridge.world_mode(), ShadingMode::Shaded);
        assert!(bridge.world_shaded_report().is_none());
        assert!(!bridge.renderer.has_deferred() && !bridge.renderer.has_world_pack());
        // And with the pack withheld the frame is Material where it is offered too.
        let mut bare = RenderBridge::new(device, queue, format);
        bare.offer_world_shaded(true);
        bare.set_world_mode(ShadingMode::Shaded);
        assert_eq!(drawn_in(&mut bare, true), ShadingMode::Material);
        assert!(bare.world_shaded_report().is_none());
    }

    #[test]
    fn a_fed_frame_leaves_the_key_light_and_the_background_the_viewport_has() {
        use crate::state::world_session::mesh::{ArrivedLod, ArrivedMesh};
        use or_renderer::MeshVertex;
        use or_world::model::{rows_at, Instance, Instances};
        const WHAT: &str = "a_fed_frame_leaves_the_key_light_and_the_background_the_viewport_has";
        let Some((device, queue)) = crate::render::test_device(WHAT) else {
            return;
        };
        let mut bridge = RenderBridge::new(
            Arc::new(device),
            Arc::new(queue),
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        let key = (Vec3::new(0.0, -0.6, 0.8), 0.25);
        bridge.renderer.set_key_light(key.0, key.1);
        bridge.renderer.set_background([0.25, 0.5, 0.75, 1.0]);
        let background = bridge.renderer.background();

        // A triangle 50 m ahead of the camera.
        let corner = |x: f32, z: f32| MeshVertex::new([x, 0.0, z], [0.0, -1.0, 0.0], [0.0; 2]);
        let model = ArrivedModel {
            lods: vec![ArrivedLod {
                until: 1000.0,
                meshes: vec![ArrivedMesh {
                    maps: Vec::new(),
                    shader: None,
                    layout: MeshVertex::layout(),
                    vertices: bytemuck::cast_slice(&[
                        corner(-1.0, -1.0),
                        corner(1.0, -1.0),
                        corner(0.0, 1.0),
                    ])
                    .to_vec(),
                    indices: vec![0, 1, 2],
                    surface: Surface::default(),
                }],
            }],
            ..ArrivedModel::default()
        };
        let mut instances = Instances::of_width(0);
        instances.push(Instance {
            node: (0, 0),
            model: AssetKey(7),
            rows: rows_at(Vec3::new(0.0, 50.0, 0.0)),
            sphere: [0.0, 50.0, 0.0, 2.0],
            fade: 1.0,
            words: &[],
        });
        let mut fed = Fed {
            selection: Some(Arc::new(crate::state::world_session::Selection {
                instances,
                ..Default::default()
            })),
            models: vec![(AssetKey(7), Some(model))],
            ..Fed::default()
        };
        bridge.begin_frame();
        bridge.refresh_world_feed(&mut fed);
        assert_eq!(bridge.renderer.world_instances(), 1, "the world is drawn");
        assert_eq!(bridge.renderer.key_light(), key);
        assert_eq!(bridge.renderer.background(), background);

        // What is picked is marked by a draw of the overlay for each mesh of it, and by nothing once the pick is let go.
        assert_eq!(bridge.renderer.world_picked(), 0);
        fed.picked = Some((0, 0));
        bridge.begin_frame();
        bridge.refresh_world_feed(&mut fed);
        assert_eq!(bridge.renderer.world_picked(), 1);
        assert_eq!(
            bridge.renderer.world_instances(),
            1,
            "it is drawn as it was"
        );
        fed.picked = None;
        bridge.begin_frame();
        bridge.refresh_world_feed(&mut fed);
        assert_eq!(bridge.renderer.world_picked(), 0);
    }

    #[test]
    fn the_pool_takes_every_map_a_material_binds_where_the_budgets_say_so() {
        use crate::state::world_session::mesh::{ArrivedLod, ArrivedMesh};
        use or_renderer::MeshVertex;
        use or_world::model::{rows_at, Instance, Instances};
        const WHAT: &str = "the_pool_takes_every_map_a_material_binds_where_the_budgets_say_so";
        let Some((device, queue)) = crate::render::test_device(WHAT) else {
            return;
        };
        let mut bridge = RenderBridge::new(
            Arc::new(device),
            Arc::new(queue),
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        // A triangle 50 m ahead whose material binds a colour map, a bump map and a specular map by their samplers' names.
        let ask = |name: u64| TextureAsk {
            scope: AssetKey(3),
            name,
            pixels: u32::MAX,
        };
        let sampler = |name: &str| or_io::string_hash(name.as_bytes());
        let (colour, bump, specular) = (ask(5), ask(6), ask(7));
        let corner = |x: f32, z: f32| MeshVertex::new([x, 0.0, z], [0.0, -1.0, 0.0], [0.0; 2]);
        let corners = [corner(-1.0, -1.0), corner(1.0, -1.0), corner(0.0, 1.0)];
        let model = ArrivedModel {
            lods: vec![ArrivedLod {
                until: 1000.0,
                meshes: vec![ArrivedMesh {
                    layout: MeshVertex::layout(),
                    vertices: bytemuck::cast_slice(&corners).to_vec(),
                    indices: vec![0, 1, 2],
                    surface: Surface {
                        colour: Some(colour),
                        ..Surface::default()
                    },
                    maps: vec![
                        (sampler("BumpSampler"), bump),
                        (sampler("DiffuseSampler"), colour),
                        (sampler("SpecSampler"), specular),
                    ],
                    shader: None,
                }],
            }],
            ..ArrivedModel::default()
        };
        let mut instances = Instances::of_width(0);
        instances.push(Instance {
            node: (0, 0),
            model: AssetKey(7),
            rows: rows_at(Vec3::new(0.0, 50.0, 0.0)),
            sphere: [0.0, 50.0, 0.0, 2.0],
            fade: 1.0,
            words: &[],
        });
        let mut fed = Fed {
            selection: Some(Arc::new(crate::state::world_session::Selection {
                instances,
                ..Default::default()
            })),
            models: vec![(AssetKey(7), Some(model))],
            ..Fed::default()
        };
        let names = |fed: &Fed| {
            let mut names: Vec<u64> = fed.wanted.iter().map(|ask| ask.name).collect();
            names.sort_unstable();
            names
        };
        // Where the budgets leave the others out, the colour map alone is waited for.
        let stood = bridge.world_budgets();
        assert!(
            stood.every_map,
            "every map is taken unless a person says otherwise"
        );
        bridge.world.budgets = Some(Budgets {
            every_map: false,
            ..stood
        });
        bridge.begin_frame();
        bridge.refresh_world_feed(&mut fed);
        assert_eq!(names(&fed), [colour.name], "the colour map alone");
        // As the budgets stand, each map the material binds is waited for, once: the colour map is not asked for twice.
        bridge.world.budgets = Some(stood);
        bridge.relay_world_feed();
        bridge.begin_frame();
        bridge.refresh_world_feed(&mut fed);
        assert_eq!(names(&fed), [colour.name, bump.name, specular.name]);
        // Each comes to the device and is counted; one that does not read is held as nothing and not asked for again.
        let pixel = Texture {
            width: 1,
            height: 1,
            format: TextureFormat::Rgba8,
            srgb: false,
            levels: vec![vec![128, 128, 255, 255]],
        };
        let sized = |name: u64| {
            let asked = fed.wanted.iter().find(|ask| ask.name == name);
            *asked.expect("it is waited for")
        };
        fed.textures = vec![
            (sized(colour.name), Some(pixel.clone())),
            (sized(bump.name), Some(pixel.clone())),
            (sized(specular.name), None),
        ];
        bridge.begin_frame();
        bridge.refresh_world_feed(&mut fed);
        let plain = &bridge.world.plain;
        let on_device = |ask: &TextureAsk| {
            let map = plain.maps.get(&(ask.scope, ask.name));
            map.is_some_and(|map| map.view.is_some())
        };
        assert!(on_device(&colour) && on_device(&bump) && !on_device(&specular));
        let one = plain.maps[&(colour.scope, colour.name)].bytes;
        assert!(one > 0);
        assert_eq!(plain.map_bytes, 2 * one, "two maps are counted");
        assert_eq!(bridge.world_drawn().textures, 2);
        assert_eq!(names(&fed), [0u64; 0], "nothing is waited for");
        // A map no mesh in view binds any longer goes with the others once the budget is passed.
        let plain = &mut bridge.world.plain;
        plain.frame += IDLE_FRAMES + 2;
        assert_eq!(plain.evict_maps(0), 2);
        assert_eq!(plain.map_bytes, 0);
    }

    #[test]
    fn an_instance_takes_the_colour_its_body_states() {
        use or_world::model::{rows_at, Instance, Instances};
        let mut plain = Plain::default();
        let slot = Slot::Ready {
            lights: Default::default(),
            light_box: None,
            lods: vec![Lod {
                until: 1000.0,
                meshes: Vec::new(),
            }],
            bytes: 0,
            held: 0,
        };
        plain.models.insert(AssetKey(7), slot);
        let mut instances = Instances::of_width(0);
        let blade = |y: f32| Instance {
            node: (0, 0),
            model: AssetKey(7),
            rows: rows_at(Vec3::new(0.0, y, 0.0)),
            sphere: [0.0, y, 0.0, 1.0],
            fade: 1.0,
            words: &[],
        };
        instances.push_tinted(blade(20.0), [0.25, 0.5, 0.125]);
        instances.push(blade(30.0));
        let camera = or_renderer::FlyCamera {
            position: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            speed: 1.0,
            fov_y: 60f32.to_radians(),
            near: 0.5,
            far: 5000.0,
        };
        plain.lay(
            &instances,
            (camera.view_proj(1.0), Vec3::ZERO),
            None,
            (false, &GrassLists::new()),
        );
        let tints: Vec<[f32; 3]> = (plain.laid.iter())
            .map(|laid| [laid.tint[0], laid.tint[1], laid.tint[2]])
            .collect();
        assert_eq!(tints, [[0.25, 0.5, 0.125], [1.0; 3]]);
    }

    #[test]
    fn the_picked_node_is_laid_through_the_shift_of_a_drag_and_a_twin_of_it_is_not() {
        use or_world::model::{rows_at, Instance, Instances};
        let mut plain = Plain::default();
        let whole = Slot::Ready {
            lights: Default::default(),
            light_box: None,
            lods: vec![Lod {
                until: 9000.0,
                meshes: Vec::new(),
            }],
            bytes: 0,
            held: 0,
        };
        plain.models.insert(AssetKey(7), whole);
        let stood = Vec3::new(0.0, 100.0, 0.0);
        let mut instances = Instances::of_width(0);
        // Two files place the model at one place: the node picked, and its twin.
        for map in [0, 1] {
            instances.push(Instance {
                node: (map, 0),
                model: AssetKey(7),
                rows: rows_at(stood),
                sphere: [stood.x, stood.y, stood.z, 2.0],
                fade: 1.0,
                words: &[],
            });
        }
        let camera = or_renderer::FlyCamera {
            position: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            speed: 1.0,
            fov_y: 60f32.to_radians(),
            near: 0.5,
            far: 5000.0,
        };
        // Moved three metres up, turned a quarter about Z and doubled, about where it stands.
        let by = Vec3::new(0.0, 0.0, 3.0);
        let turned = glam::Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let to = Mat4::from_scale_rotation_translation(Vec3::splat(2.0), turned, stood + by);
        let shift = to * Mat4::from_translation(stood).inverse();
        (plain.picked, plain.shift) = (Some((0, 0)), Some(shift));
        plain.lay(
            &instances,
            (camera.view_proj(1.0), Vec3::ZERO),
            None,
            (false, &GrassLists::new()),
        );
        let at_rows = |rows: &[[f32; 4]; 3], point: Vec3| {
            let p = point.extend(1.0);
            Vec3::new(
                glam::Vec4::from_array(rows[0]).dot(p),
                glam::Vec4::from_array(rows[1]).dot(p),
                glam::Vec4::from_array(rows[2]).dot(p),
            )
        };
        let moved: Vec<&WorldInstance> = (plain.laid.iter())
            .filter(|laid| laid.rows != rows_at(stood))
            .collect();
        assert_eq!(moved.len(), 1, "the twin stands where its file places it");
        // Both are marked as picked, the node where the drag holds it, and no instance's tint says so.
        let (marked, _) = marks(&plain.laid, &plain.picked_laid, &[]);
        assert_eq!(marked.len(), 2);
        assert!(marked.iter().any(|mark| mark.rows == moved[0].rows));
        let tints = plain.laid.iter().map(|laid| laid.tint);
        assert!(tints.clone().all(|tint| Some(tint) == tints.clone().next()));
        // A point one metre along the model's X is drawn two metres along the world's Y from where the drag holds it.
        let drawn = at_rows(&moved[0].rows, Vec3::X);
        let wanted = stood + by + Vec3::new(0.0, 2.0, 0.0);
        assert!(drawn.distance(wanted) < 1e-4, "{drawn} is not {wanted}");
        let at = plain
            .laid
            .iter()
            .position(|laid| laid.rows == moved[0].rows);
        let sphere = plain.spheres[at.expect("it is laid")];
        assert_eq!(
            sphere,
            [wanted.x, stood.y, wanted.z, 4.0],
            "its sphere goes with it, grown as it is"
        );
        // With no drag it is laid as the selection stands it.
        plain.shift = None;
        plain.lay(
            &instances,
            (camera.view_proj(1.0), Vec3::ZERO),
            None,
            (false, &GrassLists::new()),
        );
        assert!(plain.laid.iter().all(|laid| laid.rows == rows_at(stood)));
    }

    #[test]
    fn a_larger_map_that_did_not_come_leaves_the_smaller_one_counted_once() {
        const WHAT: &str = "a_larger_map_that_did_not_come_leaves_the_smaller_one_counted_once";
        let Some((device, queue)) = crate::render::test_device(WHAT) else {
            return;
        };
        let pixel = CpuTexture {
            width: 1,
            height: 1,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            levels: vec![vec![128, 128, 128, 255]],
        };
        let (view, bytes) = upload(&device, &queue, &pixel, false, 4096).expect("one pixel");
        let ask = |pixels| TextureAsk {
            scope: AssetKey(3),
            name: 5,
            pixels,
        };
        let key = (AssetKey(3), 5);
        let mut plain = Plain::default();
        plain.asked.insert(key, 64);
        // Asked at 64 a side and come at 64: a larger one may exist.
        assert_eq!(plain.took_map(&ask(64), Some((view, bytes, 64))), bytes);
        assert!(bytes > 0 && plain.map_bytes == bytes && plain.asked.is_empty());
        assert!(!plain.maps[&key].top);
        // The larger did not read: the smaller stays, is the largest there will be, and weighs what it did.
        assert_eq!(plain.took_map(&ask(256), None), 0);
        let held = &plain.maps[&key];
        assert!(held.view.is_some() && held.top && held.got == 64);
        assert_eq!(plain.map_bytes, bytes);
        // One that never read is held as nothing, so that it is not asked for again.
        let other = TextureAsk { name: 6, ..ask(64) };
        assert_eq!(plain.took_map(&other, None), 0);
        let never = &plain.maps[&(AssetKey(3), 6)];
        assert!(never.view.is_none() && never.top);
        assert_eq!(plain.map_bytes, bytes);
        assert_eq!(plain.evict_maps(0), 0, "a map used this frame is kept");
        plain.frame += IDLE_FRAMES + 2;
        assert_eq!(plain.evict_maps(0), 1);
        assert_eq!(plain.map_bytes, 0);
    }
}
