//! A world drawn through the seam in the renderer's plain pass: whatever session feeds it, each
//! model's levels go to pages of the kind the GTA VI world's do, each mesh draws with one surface
//! of a colour map, and the frame is lit by one sun the session's look states. Where the look
//! states a sky the frame is cleared to it, the far lights of the maps streamed are drawn as
//! points, and a surface that glows is drawn at its own colour whatever the sun.
//!
//! ⚠ No texture of GTA V states its colour space, so the space is the slot's: a map a surface asks
//! for as its colour is read as sRGB, as the game's own programs read a diffuse map.
//!
//! ⚠ No normal map is bound: how a title packs one is its programs' to say, and a map read the
//! wrong way lights every surface wrongly, where the vertex normal lights it plainly.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use glam::{Mat4, Vec3};
use or_renderer::world::plain_sky::{PlainLight, PlainSky};
use or_renderer::world::{WorldConstants, WorldFamily, WorldSurface, WORLD_MAPS};
use or_renderer::{
    Frustum, MeshVertex, ShadingMode, WorldBucket, WorldDraw, WorldInstance, WorldMaterial,
    WorldMesh,
};
use or_world::model::{
    Alpha, AssetKey, FrameFacts, Glow, Light, SkyFacts, Surface, Texture, TextureAsk,
    TextureFormat, WaterQuad,
};
use or_world::streaming::{NodeId, NodeState};

use super::budget::{may_take, taking, Budgets};
use super::layout::{level, order};
use super::pages::{Pages, Place};
use super::textures::upload;
use super::{RenderBridge, WorldDrawn};
use crate::state::gta6_world::worldview::CpuTexture;
use crate::state::world_session::{ArrivedModel, WorldFeed};

/// How many frames a model or a texture goes unused before it may be let go.
const IDLE_FRAMES: u64 = 180;
/// The radius an instance that states none is culled by, in metres.
const LEAST_RADIUS: f32 = 1.0;
/// The longest side a colour map is asked for at, by how far the nearest thing it draws stands: under each distance in metres, that many pixels.
const PIXELS_BY_DISTANCE: [(f32, u32); 4] = [(30.0, 1024), (90.0, 512), (300.0, 256), (900.0, 128)];
/// The longest side asked for past the last of those distances.
const FAR_PIXELS: u32 = 64;

use or_renderer::world::PICKED_TINT;

/// A texture by its scope and its name.
type MapKey = (AssetKey, u64);

struct Mesh {
    place: Place,
    material: u32,
    /// The mesh as the renderer draws it, and the making of its material it was built with.
    drawn: Option<(Arc<WorldMesh>, u64)>,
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
    },
    Missing,
}

struct Map {
    /// On the device; `None` for one that did not read or did not go there.
    view: Option<wgpu::TextureView>,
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
    glow: Glow,
    /// Whether it was last made to show its own colour unlit, and the bucket it was made for.
    glowing: bool,
    drawn_in: WorldBucket,
    /// What it draws with, and the stamp of its colour map when it was made, doubled, and one more where it glows.
    made: Option<(WorldMaterial, u64)>,
    making: u64,
    /// The frame a run last drew with it, and how near the nearest of that frame stood.
    touched: u64,
    away: f32,
}

/// What a layout was made for: the session, the selection, the camera, what is on the device, the height of the screen and the tint of the day.
type LaidFor = (u64, u64, [u32; 16], u64, u32, u32);

/// A world fed through the seam, on the device.
#[derive(Default)]
pub(in crate::render::viewport) struct Plain {
    /// The session whose models and textures are held.
    of: Option<u64>,
    /// Whether a session asked for this path this frame.
    pub(in crate::render::viewport) shown: bool,
    models: HashMap<AssetKey, Slot>,
    model_bytes: u64,
    pages: Pages,
    maps: HashMap<MapKey, Map>,
    map_bytes: u64,
    /// The size each map is waited for at.
    asked: HashMap<MapKey, u32>,
    stamps: u64,
    materials: Vec<Material>,
    material_of: HashMap<(Option<MapKey>, WorldBucket, Glow), u32>,
    /// A mid grey of one pixel, made at the first layout; the inner `None` on a device that made none.
    grey: Option<Option<wgpu::TextureView>>,
    frame: u64,
    changes: u64,
    laid_for: Option<LaidFor>,
    laid: Vec<WorldInstance>,
    spheres: Vec<[f32; 4]>,
    /// The node the session's person picked, drawn apart from the rest.
    picked: Option<NodeId>,
    /// What the picked node is drawn through, over where the selection stands it: a drag not yet applied.
    shift: Option<Mat4>,
    /// The sun, the exposure and the clear colour of the session's look, for the frame's end.
    look: Option<(Vec3, f32, f32, [f32; 4])>,
    /// The sky of the session's look, where it states one.
    sky: Option<PlainSky>,
    /// Whether the surfaces that glow by night alone glow now.
    night: bool,
    /// The number of the far lights the renderer holds, and how many of them the camera sees.
    lit: Option<u64>,
    far_lights: Vec<Vec3>,
    far_lights_seen: usize,
    /// How many draws of the last layout show their own colour unlit.
    glow_draws: usize,
    /// What every instance's colour is multiplied by: the look's ambient light over the pass's own.
    tint: f32,
    /// The session's water as one mesh, made when its sheets first come; the inner `None` where they hold no triangle.
    water: Option<Option<Arc<WorldMesh>>>,
    was: Option<Instant>,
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

/// How strongly a white sun lights a face turned to it, as a multiple of the face's colour: a world's colour maps are made for a sun several times a model preview's key.
const SUN_STRENGTH: f32 = 1.5;
/// The ambient light the plain pass adds to every face, which no caller sets.
const PASS_AMBIENT: f32 = 0.15;
/// The least an instance's colour is multiplied by, so that a look with no ambient light divides nothing by nought.
const LEAST_TINT: f32 = 0.05;
/// The colour of a sheet of water before it is lit, linear.
const WATER: [f32; 3] = [0.02, 0.11, 0.19];
/// How far the lights of the night are on for a surface that glows by night alone to glow.
const NIGHT_GLOWS_ABOVE: f32 = 0.5;
/// The radius of the point a far light is drawn as, as a share of how far it lights, and the least and the most of it, in metres.
const LIGHT_RADIUS: (f32, f32, f32) = (0.05, 0.3, 1.5);
/// What a far light's colour is multiplied by at no intensity and what a full intensity adds to it.
// ⚠ Chosen by eye: what the game makes of a far light's intensity byte is its programs'.
const LIGHT_GAIN: (f32, f32) = (0.35, 0.65);

/// A far light of a map as the point the plain pass draws: its colour by its intensity, as a screen holds it.
fn point_of(light: &Light) -> PlainLight {
    let gain = LIGHT_GAIN.0 + LIGHT_GAIN.1 * light.intensity.clamp(0.0, 1.0);
    let [r, g, b, _] = shown(light.colour.map(|c| c * gain));
    PlainLight {
        position: light.position.to_array(),
        radius: (light.range * LIGHT_RADIUS.0).clamp(LIGHT_RADIUS.1, LIGHT_RADIUS.2),
        colour: [r, g, b],
        pad: 0.0,
    }
}

/// The sky `sky` states with the sun at `sun`, as the plain pass draws it: each colour as a screen holds it.
fn sky_of(sky: &SkyFacts, sun: Vec3) -> PlainSky {
    let held = |colour: [f32; 3]| {
        let [r, g, b, _] = shown(colour);
        [r, g, b]
    };
    PlainSky {
        zenith: held(sky.zenith),
        horizon: held(sky.horizon),
        sun,
        disc: held(sky.sun_disc),
        disc_radius: sky.sun_radius,
    }
}

/// Whether a surface of the glow `glow` shows its own colour unlit, by night or by day.
fn glows(glow: Glow, night: bool) -> bool {
    match glow {
        Glow::None => false,
        Glow::Always => true,
        Glow::Night => night,
    }
}

fn luminance(colour: [f32; 3]) -> f32 {
    0.2126 * colour[0] + 0.7152 * colour[1] + 0.0722 * colour[2]
}

/// How the plain pass is lit for `facts`: the strength its key light is given, and what every instance's colour is multiplied by.
// ⚠ The pass's ambient light is its own and fixed, so the look's reaches a face as a tint of its
// instance, and the key is divided by that tint to stay the sun's: a face turned to the sun takes
// `SUN_STRENGTH` of a white sun and a face turned from it the look's ambient light.
fn lit_by(facts: &FrameFacts) -> (f32, f32) {
    let tint = (luminance(facts.ambient) / PASS_AMBIENT).clamp(LEAST_TINT, 8.0);
    let key = SUN_STRENGTH * luminance(facts.key).clamp(0.0, 2.0);
    (key / tint, tint)
}

/// The vertices and indices of `quads` as one mesh facing up.
fn water_mesh(quads: &[WaterQuad]) -> (Vec<MeshVertex>, Vec<u32>) {
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for corner in quads.iter().flat_map(WaterQuad::triangles).flatten() {
        indices.push(vertices.len() as u32);
        vertices.push(MeshVertex::new(
            corner.to_array(),
            [0.0, 0.0, 1.0],
            [0.0; 2],
        ));
    }
    (vertices, indices)
}

/// A linear colour as the bytes of a screen hold it, which is what the renderer's background is stated in.
fn shown(linear: [f32; 3]) -> [f32; 4] {
    let encode = |c: f32| match c.clamp(0.0, 1.0) {
        c if c <= 0.003_130_8 => c * 12.92,
        c => 1.055 * c.powf(1.0 / 2.4) - 0.055,
    };
    let [r, g, b] = linear.map(encode);
    [r, g, b, 1.0]
}

impl Plain {
    /// Have the next frame lay the world out again: the renderer no longer holds what the last layout gave it.
    pub(in crate::render::viewport) fn forget_layout(&mut self) {
        self.laid_for = None;
    }

    /// Let go of everything held of the session before, and hold `id`'s from here on; whether another session's was held or none.
    fn begin(&mut self, id: u64) -> bool {
        if self.of == Some(id) {
            return false;
        }
        *self = Self {
            of: Some(id),
            frame: self.frame,
            changes: self.changes + 1,
            ..Self::default()
        };
        true
    }

    fn material(&mut self, surface: &Surface) -> u32 {
        let colour = surface.colour.map(|ask| (ask.scope, ask.name));
        let key = (colour, bucket_of(surface.alpha), surface.glow);
        if let Some(found) = self.material_of.get(&key) {
            return *found;
        }
        let at = self.materials.len() as u32;
        self.materials.push(Material {
            colour,
            bucket: key.1,
            glow: key.2,
            glowing: false,
            drawn_in: key.1,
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
                let put = (self.pages).put(device, queue, budgets, &mesh.vertices, &mesh.indices);
                let Some(place) = put else {
                    continue;
                };
                bytes += place.bytes();
                meshes.push(Mesh {
                    place,
                    material: self.material(&mesh.surface),
                    drawn: None,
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
                self.pages.free(mesh.place);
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

/// What one frame laid out of a selection: the instances seen, in runs a model and level.
struct Runs {
    /// Each run's model among the selection's, its level, where its instances start and end in the layout, and how near its nearest stands.
    runs: Vec<(u32, u32, std::ops::Range<u32>, f32)>,
    seen: usize,
}

impl RenderBridge {
    /// Draw the world `feed` hands this frame in the plain pass: put what arrived on the device, and lay out the instances of its last selection the camera sees.
    pub fn refresh_world_feed(&mut self, feed: &mut dyn WorldFeed) {
        let started = Instant::now();
        self.world.shown = true;
        self.mode = ShadingMode::Material;
        let bc = (self.device.features()).contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
        let budgets = *(self.world.budgets).get_or_insert_with(|| {
            let set = std::env::var(super::budget::MEMORY_VARIABLE).ok();
            Budgets::of(
                &self.device.limits(),
                super::budget::memory_set(set.as_deref()),
            )
        });
        if self.world.plain.begin(feed.id()) {
            // ⚠ What GTA VI's world left on the renderer is no part of this one: its far stand-ins and its water draw in the plain pass too.
            self.world.hide_cards(&mut self.renderer);
            (self.world.water).refresh(&mut self.renderer, &self.device, None, Vec3::ZERO);
        }
        let plain = &mut self.world.plain;
        plain.shown = true;
        plain.frame += 1;
        let frame = plain.frame;
        let facts = feed.facts();
        let (key, tint) = lit_by(&facts);
        plain.look = Some((facts.sun, key, facts.exposure, shown(facts.clear)));
        plain.tint = tint;
        let sky = feed.sky();
        plain.sky = sky.as_ref().map(|sky| sky_of(sky, facts.sun));
        let night = sky.is_some_and(|sky| sky.night > NIGHT_GLOWS_ABOVE);
        if plain.night != night {
            plain.night = night;
            plain.changes += 1;
        }
        // ⚠ A session that states no far lights draws none: the renderer may hold another session's still.
        let lights = feed.lights().unwrap_or_else(|| (0, Arc::from(Vec::new())));
        let held = plain.far_lights.len() as u32 == self.renderer.plain_lights();
        if plain.lit != Some(lights.0) || !held {
            plain.lit = Some(lights.0);
            let points: Vec<PlainLight> = lights.1.iter().map(point_of).collect();
            plain.far_lights = lights.1.iter().map(|light| light.position).collect();
            (self.renderer).set_plain_lights(&self.device, &self.queue, &points);
            plain.changes += 1;
        }
        if plain.water.is_none() {
            if let Some(quads) = feed.water() {
                let (vertices, indices) = water_mesh(&quads);
                plain.water = Some((!indices.is_empty()).then(|| {
                    let blend = WorldBucket::Blend;
                    let material =
                        (self.renderer).world_material(&self.device, None, None, None, blend);
                    Arc::new(WorldMesh::new(&self.device, &vertices, &indices, material))
                }));
                plain.changes += 1;
            }
        }
        let now = Instant::now();
        let (time, more) = taking(plain.was.map(|then| now.duration_since(then)));
        plain.was = Some(now);

        // The textures first, for half the time: one completes a model already drawn.
        let taken = Instant::now();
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
        let mut uploaded = 0u64;
        while uploaded < budgets.models_a_frame * more && may_take(taken, uploaded, time) {
            let Some((model, read)) = feed.take_model() else {
                break;
            };
            plain.free(model);
            let before = plain.model_bytes;
            let slot = read
                .as_ref()
                .and_then(|read| plain.put(&self.device, &self.queue, &budgets, read));
            uploaded += plain.model_bytes - before;
            feed.tell(
                model,
                match slot {
                    Some(_) => NodeState::Ready,
                    None => NodeState::Absent,
                },
            );
            plain.models.insert(model, slot.unwrap_or(Slot::Missing));
            plain.changes += 1;
        }

        let camera = feed.camera();
        let (width, height) = self.desired_size;
        let aspect = width.max(1) as f32 / height.max(1) as f32;
        let view_proj = camera.view_proj(aspect);
        // What is picked is laid out again with its tint, as anything that changed on the device is.
        let (picked, shift) = (feed.picked_node(), feed.picked_shift());
        if (plain.picked, plain.shift) != (picked, shift) {
            (plain.picked, plain.shift) = (picked, shift);
            plain.changes += 1;
        }
        let Some(selection) = feed.selection() else {
            if self.renderer.has_world() {
                (self.renderer).set_world(&self.device, &self.queue, &[], Vec::new());
            }
            plain.laid_for = None;
            self.world.drawn = WorldDrawn::default();
            return;
        };
        // Nothing moved, arrived or left: the device holds this frame's instances already.
        let key = (
            feed.id(),
            selection.version,
            view_proj.to_cols_array().map(f32::to_bits),
            plain.changes,
            height,
            tint.to_bits(),
        );
        if plain.laid_for == Some(key) {
            self.world.cost.refresh = started.elapsed();
            return;
        }
        plain.laid_for = Some(key);
        let instances = &selection.instances;
        let runs = plain.lay(instances, view_proj, camera.position);
        let frustum = Frustum::of(view_proj);
        plain.far_lights_seen = (plain.far_lights.iter())
            .filter(|at| frustum.sees_sphere(**at, LIGHT_RADIUS.2))
            .count();

        // Each material a run draws with, with how near it is seen.
        for (model, level, _, away) in &runs.runs {
            let Some(Slot::Ready { lods, .. }) =
                (instances.models.get(*model as usize)).and_then(|key| plain.models.get(key))
            else {
                continue;
            };
            let Some(lod) = lods.get(*level as usize) else {
                continue;
            };
            for mesh in &lod.meshes {
                let material = &mut plain.materials[mesh.material as usize];
                if material.touched != frame {
                    (material.touched, material.away) = (frame, *away);
                } else {
                    material.away = material.away.min(*away);
                }
            }
        }
        let grey = plain
            .grey
            .get_or_insert_with(|| {
                let grey = CpuTexture {
                    width: 1,
                    height: 1,
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    levels: vec![vec![128, 128, 128, 255]],
                };
                upload(&self.device, &self.queue, &grey, bc, budgets.most_side)
                    .map(|(view, _)| view)
            })
            .clone();
        // ⚠ Made once: a device that takes no texture of one pixel draws what has no map as white.
        let mut wanted: Vec<(f32, TextureAsk)> = Vec::new();
        let mut asked_now: HashSet<MapKey> = HashSet::new();
        let night = plain.night;
        for material in &mut plain.materials {
            if material.touched != frame {
                continue;
            }
            let pixels = pixels_at(material.away);
            let glowing = glows(material.glow, night);
            let (mut stamp, mut view) = (0, None);
            if let Some(key) = material.colour {
                let mut ask = |pixels: u32| {
                    // ⚠ Held to the size it is waited for at: an ask that grew with every step of the camera would be read once a step.
                    let pixels = plain.asked.get(&key).copied().unwrap_or(pixels);
                    if asked_now.insert(key) {
                        wanted.push((
                            material.away,
                            TextureAsk {
                                scope: key.0,
                                name: key.1,
                                pixels,
                            },
                        ));
                    }
                };
                match plain.maps.get_mut(&key) {
                    Some(map) => {
                        map.used = frame;
                        (stamp, view) = (map.stamp, map.view.clone());
                        if map.view.is_some() && !map.top && pixels > map.got {
                            ask(pixels);
                        }
                    }
                    None => ask(pixels),
                }
            }
            let stamp = stamp * 2 + u64::from(glowing);
            if (material.made.as_ref()).is_none_or(|(_, made_with)| *made_with != stamp) {
                // A colour map that is not on the device is a mid grey, never the white of no map.
                let colour = match material.colour {
                    Some(_) => view.as_ref().or(grey.as_ref()),
                    None => None,
                };
                let mut maps = [None; WORLD_MAPS];
                maps[or_renderer::world::slot::colour(0)] = colour;
                // ⚠ What glows and writes depth is drawn in the bucket that shows its colour unlit; what blends stays blended.
                (material.glowing, material.drawn_in) = match (glowing, material.bucket) {
                    (true, WorldBucket::Opaque | WorldBucket::Cutout) => {
                        (true, WorldBucket::Emissive)
                    }
                    (glowing, bucket) => (glowing, bucket),
                };
                let surface = WorldSurface {
                    family: match glowing {
                        true => WorldFamily::Emissive,
                        false => WorldFamily::Standard,
                    },
                    bucket: material.drawn_in,
                    maps,
                    constants: WorldConstants::default(),
                };
                let made = (self.renderer).world_surface(&self.device, &surface);
                material.made = Some((made, stamp));
                material.making += 1;
            }
        }
        plain.asked = (wanted.iter())
            .map(|(_, ask)| ((ask.scope, ask.name), ask.pixels))
            .collect();
        feed.want_textures(wanted);

        // A draw for each mesh of each run, in the order the renderer sends most of them together.
        let mut keyed = Vec::with_capacity(runs.runs.len());
        // The instances of each run a mesh that glows draws with, laid again past the rest with no tint of the day.
        let mut unlit: HashMap<(u32, u32), std::ops::Range<u32>> = HashMap::new();
        plain.glow_draws = 0;
        for (model, level, range, away) in &runs.runs {
            let Some(named) = instances.models.get(*model as usize) else {
                continue;
            };
            let Some(Slot::Ready { lods, held, .. }) = plain.models.get_mut(named) else {
                continue;
            };
            *held = frame;
            let Some(lod) = lods.get_mut(*level as usize) else {
                continue;
            };
            for mesh in &mut lod.meshes {
                let material = &plain.materials[mesh.material as usize];
                let Some((made, _)) = &material.made else {
                    continue;
                };
                if (mesh.drawn.as_ref()).is_none_or(|(_, making)| *making != material.making) {
                    let Some((vertices, indices)) = plain.pages.buffers(mesh.place.page) else {
                        continue;
                    };
                    let shared = WorldMesh::shared(
                        vertices.clone(),
                        indices.clone(),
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
                let instances = match material.glowing {
                    false => range.clone(),
                    true => {
                        plain.glow_draws += 1;
                        let (laid, spheres) = (&mut plain.laid, &mut plain.spheres);
                        let again = unlit.entry((range.start, range.end)).or_insert_with(|| {
                            let start = laid.len() as u32;
                            for at in range.start as usize..range.end as usize {
                                let (Some(mut copy), Some(sphere)) =
                                    (laid.get(at).copied(), spheres.get(at).copied())
                                else {
                                    continue;
                                };
                                copy.tint = [1.0, 1.0, 1.0, copy.tint[3]];
                                laid.push(copy);
                                spheres.push(sphere);
                            }
                            start..laid.len() as u32
                        });
                        again.clone()
                    }
                };
                keyed.push((
                    order(material.drawn_in, *away, mesh.place.page, made.key()),
                    WorldDraw {
                        mesh: Arc::clone(drawn),
                        instances,
                    },
                ));
            }
        }
        keyed.sort_unstable_by_key(|(key, _)| *key);
        let mut draws: Vec<WorldDraw> = keyed.into_iter().map(|(_, draw)| draw).collect();
        // A model the selection names is held though the camera looks away from it.
        for named in &instances.models {
            if let Some(Slot::Ready { held, .. }) = plain.models.get_mut(named) {
                *held = frame;
            }
        }

        let (pages, page_bytes) = plain.pages.held();
        let on_device = plain.maps.values().filter(|map| map.view.is_some()).count();
        self.world.drawn = WorldDrawn {
            selected: instances.len(),
            seen: runs.seen,
            draws: draws.len(),
            models: plain.models.len(),
            textures: on_device,
            textures_unread: plain.maps.len() - on_device,
            bytes: page_bytes + plain.map_bytes,
            pages,
            lit_by_the_game: false,
        };
        // The water after everything laid out, with no sphere: it blends over what stands under it.
        let laid = plain.laid.len();
        if let Some(Some(water)) = &plain.water {
            let [r, g, b] = WATER.map(|c| c * tint);
            (plain.laid).push(WorldInstance::of(Mat4::IDENTITY, [r, g, b, 1.0]));
            draws.push(WorldDraw {
                mesh: Arc::clone(water),
                instances: laid as u32..laid as u32 + 1,
            });
        }
        (self.renderer).set_world(&self.device, &self.queue, &plain.laid, draws);
        self.renderer.set_world_spheres(&plain.spheres);
        plain.laid.truncate(laid);
        for model in plain.evict_models(budgets.models_kept) {
            feed.tell(model, NodeState::Loading);
            plain.changes += 1;
        }
        if plain.evict_maps(budgets.textures_kept) > 0 {
            plain.changes += 1;
        }
        self.world.cost.refresh = started.elapsed();
    }

    /// Light the plain pass by the session's sun and clear to its sky's colour, where a session drew through the seam this frame.
    pub(in crate::render::viewport) fn light_world_feed(&mut self) {
        let fed = (self.world.plain.shown)
            .then_some(self.world.plain.look)
            .flatten();
        // ⚠ Set every frame: a frame no session feeds draws at the exposure the renderer began with.
        let exposure = fed.map_or(or_renderer::viewport::PLAIN_EXPOSURE, |look| look.2);
        self.renderer.set_plain_exposure(exposure);
        if let Some((sun, strength, _, clear)) = fed {
            self.renderer.set_key_light(sun, strength);
            self.renderer.set_background(clear);
            self.renderer.set_sky_background(false);
        }
        // ⚠ Set every frame as the exposure is: a frame no session feeds draws no sky and no far light of a fed world.
        let sky = fed.and(self.world.plain.sky);
        self.renderer.set_plain_sky(&self.device, sky);
        if fed.is_none() && self.renderer.plain_lights() > 0 {
            (self.renderer).set_plain_lights(&self.device, &self.queue, &[]);
            self.world.plain.lit = None;
        }
    }

    /// How many far lights of a fed world the camera sees of how many the plain pass holds, and how many draws of its last layout show their own colour unlit.
    pub fn world_feed_lit(&self) -> (usize, usize, usize) {
        let plain = &self.world.plain;
        (
            plain.far_lights_seen,
            plain.far_lights.len(),
            plain.glow_draws,
        )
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
    /// Cull `instances` to what `view_proj` sees from `eye`, each at the level its distance draws, laid a run a model and level.
    fn lay(&mut self, instances: &or_world::model::Instances, view_proj: Mat4, eye: Vec3) -> Runs {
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
        for (at, (model, sphere)) in instances.model.iter().zip(&instances.sphere).enumerate() {
            let Some(Some(untils)) = untils.get(*model as usize) else {
                continue;
            };
            let mut centre = Vec3::new(sphere[0], sphere[1], sphere[2]);
            if let Some((_, shift)) = shifted.filter(|(moved, _)| *moved == at) {
                centre = shift.transform_point3(centre);
            }
            let radius = sphere[3].max(LEAST_RADIUS);
            if !frustum.sees_sphere(centre, radius) {
                continue;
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
        self.spheres.clear();
        let mut runs: Vec<(u32, u32, std::ops::Range<u32>, f32)> = Vec::new();
        for (key, away, at) in &seen {
            let (model, level) = ((key >> 8) as u32, (key & 255) as u32);
            let here = self.laid.len() as u32;
            match runs.last_mut() {
                Some((m, l, range, _)) if (*m, *l) == (model, level) => range.end = here + 1,
                _ => runs.push((model, level, here..here + 1, *away)),
            }
            let at = *at as usize;
            let [r, g, b] = match picked == Some((instances.model[at], instances.rows[at])) {
                true => PICKED_TINT,
                false => instances.tint.get(at).copied().unwrap_or([1.0; 3]),
            };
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
                tint: [
                    r * self.tint,
                    g * self.tint,
                    b * self.tint,
                    instances.fade[at],
                ],
                ambient: or_renderer::world::OUTDOORS,
                cast_only: 0.0,
            });
            self.spheres.push(sphere);
        }
        Runs {
            runs,
            seen: seen.len(),
        }
    }
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn coverage_alone_goes_to_the_device_as_black_under_that_coverage_and_a_block_format_as_it_is()
    {
        let coverage = Texture {
            width: 2,
            height: 1,
            format: TextureFormat::A8,
            srgb: false,
            levels: vec![vec![0, 200], vec![77]],
        };
        assert_eq!(
            TextureFormat::A8.level_bytes(2, 1),
            coverage.levels[0].len()
        );
        let cpu = on_device(&coverage);
        assert_eq!(cpu.format, wgpu::TextureFormat::Rgba8UnormSrgb);
        assert_eq!(
            cpu.levels,
            [vec![0, 0, 0, 0, 0, 0, 0, 200], vec![0, 0, 0, 77]]
        );
        let block: Vec<u8> = (0..16).collect();
        assert_eq!(TextureFormat::Bc2.level_bytes(4, 4), block.len());
        let blocks = Texture {
            width: 4,
            height: 4,
            format: TextureFormat::Bc2,
            srgb: true,
            levels: vec![block.clone()],
        };
        let cpu = on_device(&blocks);
        assert_eq!(cpu.format, wgpu::TextureFormat::Bc2RgbaUnormSrgb);
        assert_eq!((cpu.width, cpu.height, cpu.levels), (4, 4, vec![block]));
    }

    #[test]
    fn the_sheets_of_water_are_one_mesh_that_faces_up_each_at_its_height() {
        use or_world::model::Corner;
        let quads = [
            WaterQuad {
                min: [-8.0, 0.0],
                max: [8.0, 4.0],
                height: 3.0,
                half: None,
            },
            WaterQuad {
                min: [10.0, -4.0],
                max: [20.0, 6.0],
                height: 30.25,
                half: Some(Corner::SouthEast),
            },
        ];
        let (vertices, indices) = water_mesh(&quads);
        assert_eq!(indices, (0..9).collect::<Vec<u32>>());
        let heights: Vec<f32> = vertices.iter().map(|vertex| vertex.position[2]).collect();
        assert_eq!(heights, [3.0, 3.0, 3.0, 3.0, 3.0, 3.0, 30.25, 30.25, 30.25]);
        assert!(vertices
            .iter()
            .all(|vertex| vertex.normal == [0.0, 0.0, 1.0]));
        // Each triangle turns counter-clockwise seen from above, as its normal says.
        for triangle in vertices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.each_ref().map(|v| Vec3::from_array(v.position));
            assert!((b - a).cross(c - a).z > 0.0, "{a} {b} {c}");
        }
        // The half keeps its south-east corner and not its north-west.
        let half: Vec<[f32; 3]> = vertices[6..].iter().map(|v| v.position).collect();
        assert!(half.contains(&[20.0, -4.0, 30.25]) && !half.contains(&[10.0, 6.0, 30.25]));
        assert!(water_mesh(&[]).1.is_empty());
    }

    #[test]
    fn at_noon_the_ground_and_every_wall_are_lit_above_a_floor_by_the_sun_and_the_looks_sky() {
        // A day as a look states it: the sun 0.6 of a radian south of overhead.
        let (lean, up) = 0.6f32.sin_cos();
        let facts = FrameFacts {
            sun: Vec3::new(0.0, -lean, up),
            key: [1.0; 3],
            ambient: [0.3; 3],
            exposure: 1.6,
            clear: [0.1, 0.2, 0.4],
        };
        let (key, tint) = lit_by(&facts);
        // What the pass sums for a face of that normal, its head light left out: a multiple of the face's colour.
        let lit = |normal: Vec3| tint * (key * normal.dot(facts.sun).max(0.0) + PASS_AMBIENT);
        assert!(lit(Vec3::Z) >= 1.4, "the ground: {}", lit(Vec3::Z));
        assert!(
            lit(Vec3::NEG_Y) >= 1.0,
            "a wall in the sun: {}",
            lit(Vec3::NEG_Y)
        );
        for wall in [Vec3::Y, Vec3::X, Vec3::NEG_X] {
            assert!(lit(wall) >= 0.29, "a wall in shade, {wall}: {}", lit(wall));
        }
        assert!(lit(Vec3::Z) > lit(Vec3::NEG_Y) && lit(Vec3::NEG_Y) > lit(Vec3::Y));
    }

    /// A feed of `selection`, or of an empty one, under `facts`, with `water`, a sky, far lights and the models that arrive.
    #[derive(Default)]
    struct Fed {
        facts: Option<FrameFacts>,
        water: Option<Arc<[WaterQuad]>>,
        sky: Option<SkyFacts>,
        lights: Option<(u64, Arc<[Light]>)>,
        selection: Option<Arc<crate::state::world_session::Selection>>,
        models: Vec<(AssetKey, Option<ArrivedModel>)>,
        session: u64,
    }

    /// A noon of a white sun overhead, cleared to a blue.
    fn noon() -> FrameFacts {
        FrameFacts {
            sun: Vec3::Z,
            key: [1.0; 3],
            ambient: [0.3; 3],
            exposure: 1.6,
            clear: [0.1, 0.2, 0.4],
        }
    }

    impl WorldFeed for Fed {
        fn id(&self) -> u64 {
            1 + self.session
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
        fn facts(&self) -> FrameFacts {
            self.facts.unwrap_or_else(noon)
        }
        fn selection(&self) -> Option<Arc<crate::state::world_session::Selection>> {
            Some(self.selection.clone().unwrap_or_default())
        }
        fn take_model(&mut self) -> Option<(AssetKey, Option<ArrivedModel>)> {
            self.models.pop()
        }
        fn sky(&self) -> Option<SkyFacts> {
            self.sky
        }
        fn lights(&self) -> Option<(u64, Arc<[Light]>)> {
            self.lights.clone()
        }
        fn take_texture(&mut self) -> Option<(TextureAsk, Option<Texture>)> {
            None
        }
        fn tell(&mut self, _: AssetKey, _: NodeState) {}
        fn want_textures(&mut self, _: Vec<(f32, TextureAsk)>) {}
        fn water(&self) -> Option<Arc<[WaterQuad]>> {
            self.water.clone()
        }
    }

    #[test]
    fn a_fed_frame_takes_its_looks_exposure_and_draws_its_water_and_a_frame_no_session_feeds_is_exposed_no_more(
    ) {
        const WHAT: &str = "a_fed_frame_takes_its_looks_exposure_and_draws_its_water";
        let Some((device, queue)) = crate::render::test_device(WHAT) else {
            return;
        };
        let mut bridge = RenderBridge::new(
            Arc::new(device),
            Arc::new(queue),
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        let sheet = WaterQuad {
            min: [-50.0, 10.0],
            max: [50.0, 90.0],
            height: -2.0,
            half: None,
        };
        let mut fed = Fed::default();
        let plain_exposure = or_renderer::viewport::PLAIN_EXPOSURE;
        assert_eq!(bridge.renderer.plain_exposure(), plain_exposure);

        // No water yet, and nothing selected: nothing is drawn, under the look's exposure.
        bridge.begin_frame();
        bridge.refresh_world_feed(&mut fed);
        bridge.light_world_feed();
        assert_eq!(bridge.renderer.plain_exposure(), 1.6);
        assert_eq!(bridge.renderer.world_instances(), 0);

        // The water comes: it is the one instance drawn, though the selection and the camera stand.
        fed.water = Some(Arc::from(vec![sheet]));
        bridge.begin_frame();
        bridge.refresh_world_feed(&mut fed);
        bridge.light_world_feed();
        assert_eq!(bridge.renderer.world_instances(), 1);
        assert!(
            bridge.world.plain.laid.is_empty(),
            "it is no instance of the selection"
        );

        // A darker sky is another tint, so what was laid out is laid out again.
        let laid_for = bridge.world.plain.laid_for;
        fed.facts = Some(FrameFacts {
            ambient: [0.1; 3],
            ..noon()
        });
        bridge.begin_frame();
        bridge.refresh_world_feed(&mut fed);
        assert_ne!(bridge.world.plain.laid_for, laid_for);
        assert_eq!(bridge.renderer.world_instances(), 1);

        // A frame no session feeds: whatever draws in the plain pass then is exposed no more.
        bridge.begin_frame();
        bridge.light_world_feed();
        assert_eq!(bridge.renderer.plain_exposure(), plain_exposure);
    }

    /// Draw a frame of the plain pass on the device, which refuses a program or a binding it cannot take.
    fn draw(bridge: &RenderBridge) {
        let mut encoder = (bridge.device).create_command_encoder(&Default::default());
        let (camera, mode) = (bridge.camera(), ShadingMode::Material);
        (bridge.renderer).render(&mut encoder, &bridge.queue, camera, mode);
        bridge.queue.submit([encoder.finish()]);
    }

    /// A far light at `at` of an orange, lit at full intensity as far as `range` metres.
    fn lamp(at: Vec3, intensity: f32, range: f32) -> Light {
        Light {
            kind: or_world::model::LightKind::Point,
            position: at,
            direction: Vec3::ZERO,
            colour: [1.0, 0.5, 0.0],
            intensity,
            range,
            fade: (f32::MAX, f32::MAX),
            hours: 1,
        }
    }

    #[test]
    fn a_far_light_is_a_point_of_its_colour_by_its_intensity_and_of_a_size_by_how_far_it_lights() {
        let full = point_of(&lamp(Vec3::new(1.0, 2.0, 3.0), 1.0, 20.0));
        assert_eq!((full.position, full.radius), ([1.0, 2.0, 3.0], 1.0));
        let [r, g, _, _] = shown([1.0, 0.5, 0.0]);
        assert!((full.colour[0] - r).abs() < 1e-4 && (full.colour[1] - g).abs() < 1e-4);
        assert!(full.colour[0] > full.colour[1] && full.colour[2] == 0.0);
        // Dimmer at no intensity and never gone; no smaller than the least and no larger than the most.
        let dim = point_of(&lamp(Vec3::ZERO, 0.0, 1.0));
        assert!(dim.colour[0] < full.colour[0] && dim.colour[0] > 0.3);
        assert_eq!(dim.radius, LIGHT_RADIUS.1);
        assert_eq!(
            point_of(&lamp(Vec3::ZERO, 1.0, 500.0)).radius,
            LIGHT_RADIUS.2
        );
        // What glows by night alone glows then, and what always glows whatever the hour.
        assert_eq!(
            [Glow::None, Glow::Always, Glow::Night]
                .map(|glow| (glows(glow, false), glows(glow, true))),
            [(false, false), (true, true), (false, true)]
        );
    }

    #[test]
    fn a_fed_frame_draws_its_looks_sky_and_its_far_lights_and_a_frame_no_session_feeds_draws_neither(
    ) {
        const WHAT: &str = "a_fed_frame_draws_its_looks_sky_and_its_far_lights";
        let Some((device, queue)) = crate::render::test_device(WHAT) else {
            return;
        };
        let mut bridge = RenderBridge::new(
            Arc::new(device),
            Arc::new(queue),
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        let frame = |bridge: &mut RenderBridge, fed: &mut Fed| {
            bridge.begin_frame();
            bridge.refresh_world_feed(fed);
            bridge.light_world_feed();
        };
        // A look that states no sky: the frame is cleared to one colour, and nothing is made for a sky.
        let mut fed = Fed::default();
        frame(&mut bridge, &mut fed);
        assert_eq!(bridge.renderer.plain_sky(), None);
        assert_eq!(bridge.renderer.plain_lights(), 0);

        let sky = SkyFacts {
            zenith: [0.1, 0.2, 0.6],
            horizon: [0.5, 0.6, 0.8],
            sun_disc: [1.0, 0.9, 0.7],
            sun_radius: 0.02,
            night: 0.0,
        };
        // One far light ahead of the camera, which looks along +Y, and one behind it.
        let (ahead, behind) = (Vec3::new(0.0, 80.0, 0.0), Vec3::new(0.0, -80.0, 0.0));
        let lamps: Arc<[Light]> = Arc::from(vec![lamp(ahead, 1.0, 20.0), lamp(behind, 1.0, 20.0)]);
        fed.sky = Some(sky);
        fed.lights = Some((1, Arc::clone(&lamps)));
        frame(&mut bridge, &mut fed);
        let drawn = bridge
            .renderer
            .plain_sky()
            .expect("the look's sky is drawn");
        assert_eq!(drawn, sky_of(&sky, Vec3::Z));
        assert_ne!(drawn.zenith, drawn.horizon);
        assert_eq!(drawn.sun, Vec3::Z);
        assert_eq!(bridge.renderer.plain_lights(), 2);
        assert_eq!(bridge.world_feed_lit(), (1, 2, 0), "one of the two is seen");
        // The frame is drawn: the programs of the sky and of the lights are ones the device takes.
        draw(&bridge);

        // An hour that lights none of them.
        fed.lights = Some((2, Arc::from(Vec::new())));
        frame(&mut bridge, &mut fed);
        assert_eq!(bridge.renderer.plain_lights(), 0);
        fed.lights = Some((3, lamps));
        frame(&mut bridge, &mut fed);
        assert_eq!(bridge.renderer.plain_lights(), 2);

        // A frame no session feeds: whatever draws in the plain pass then has no sky and no far light of this world.
        bridge.begin_frame();
        bridge.light_world_feed();
        assert_eq!(bridge.renderer.plain_sky(), None);
        assert_eq!(bridge.renderer.plain_lights(), 0);

        // Fed again it draws them again, and a session that states no far light draws none of the one before it.
        frame(&mut bridge, &mut fed);
        assert_eq!(bridge.renderer.plain_lights(), 2);
        let mut other = Fed {
            session: 1,
            sky: Some(sky),
            ..Fed::default()
        };
        frame(&mut bridge, &mut other);
        assert_eq!(bridge.renderer.plain_lights(), 0);
        assert_eq!(bridge.world_feed_lit(), (0, 0, 0));
        // Nor does the same session once it states none.
        frame(&mut bridge, &mut fed);
        assert_eq!(bridge.renderer.plain_lights(), 2);
        fed.lights = None;
        frame(&mut bridge, &mut fed);
        assert_eq!(bridge.renderer.plain_lights(), 0);
    }

    /// The frame the renderer draws for `camera` in `mode`, as the target holds it.
    fn frame_of(
        bridge: &RenderBridge,
        camera: &or_renderer::OrbitCamera,
        mode: ShadingMode,
    ) -> image::RgbaImage {
        let mut encoder = (bridge.device).create_command_encoder(&Default::default());
        (bridge.renderer).render(&mut encoder, &bridge.queue, camera, mode);
        bridge.queue.submit([encoder.finish()]);
        let (w, h) = bridge.renderer.size();
        let texture = bridge.renderer.colour_texture();
        crate::render::read_back::rgba(&bridge.device, &bridge.queue, texture, w, h)
            .expect("a frame")
    }

    #[test]
    fn the_sky_and_a_far_light_reach_the_frame_at_the_colours_stated_and_a_wireframe_draws_neither()
    {
        use or_renderer::world::plain_sky::{light_drawn, LEAST_SHARE};
        const WHAT: &str = "the_sky_and_a_far_light_reach_the_frame_at_the_colours_stated";
        let Some((device, queue)) = crate::render::test_device(WHAT) else {
            return;
        };
        // ⚠ A target that holds what a program writes as it writes it, so that a pixel is the colour stated.
        let mut bridge = RenderBridge::new(
            Arc::new(device),
            Arc::new(queue),
            wgpu::TextureFormat::Rgba8Unorm,
        );
        // The sun ahead of the camera, which looks along +Y, a little above the horizon.
        let sun = Vec3::new(0.0, 1.0, 0.25).normalize();
        let mut fed = Fed {
            facts: Some(FrameFacts { sun, ..noon() }),
            sky: Some(SkyFacts {
                zenith: [0.01, 0.03, 0.3],
                horizon: [0.02, 0.08, 0.12],
                sun_disc: [0.05, 0.04, 0.02],
                sun_radius: 0.04,
                night: 0.0,
            }),
            ..Fed::default()
        };
        let camera = fed.camera().as_orbit();
        let (w, h) = (640, 480);
        bridge.set_desired_size(w, h);
        bridge.renderer.resize(&bridge.device, w, h);
        let view_proj = camera.view_proj(w as f32 / h as f32);
        let eye = camera.eye();
        let rays = (view_proj * Mat4::from_translation(eye)).inverse();
        // The way the middle of pixel `x`, `y` looks.
        let ray = |x: u32, y: u32| {
            let across = (x as f32 + 0.5) / w as f32 * 2.0 - 1.0;
            let up = 1.0 - (y as f32 + 0.5) / h as f32 * 2.0;
            rays.project_point3(Vec3::new(across, up, 1e-3)).normalize()
        };
        // Two lamps under the horizon, each in the middle of a pixel: one near, and one so far that it is drawn at the least size and dimmer for it.
        let scale = 1.0 / (camera.fov_y / 2.0).tan();
        let far_away = scale * h as f32 / 2.0 / 1.2;
        let (near_at, far_at) = ((w / 2 + 40, h / 2 + 60), (w / 2 - 40, h / 2 + 60));
        let stands = |(x, y): (u32, u32), away: f32| eye + ray(x, y) * away;
        let lamps = [
            lamp(stands(near_at, 80.0), 0.0, 20.0),
            lamp(stands(far_at, far_away), 0.0, 20.0),
        ];
        fed.lights = Some((1, Arc::from(lamps.to_vec())));
        bridge.begin_frame();
        bridge.refresh_world_feed(&mut fed);
        bridge.light_world_feed();
        let sky = bridge.renderer.plain_sky().expect("the look's sky");

        let frame = frame_of(&bridge, &camera, ShadingMode::Material);
        let bytes = |colour: [f32; 3]| colour.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as i32);
        let held = |x: u32, y: u32| {
            let [r, g, b, _] = frame.get_pixel(x, y).0;
            [r, g, b].map(i32::from)
        };
        let alike = |a: [i32; 3], b: [i32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 2);
        // The sky is the horizon's colour at the horizon and under it, and nearer the zenith's the higher the view.
        let (top, low) = (held(w / 2 + 9, 1), held(w / 2 + 9, h - 2));
        assert!(alike(low, bytes(sky.horizon)), "{low:?}");
        assert!(
            top[2] > low[2] + 20 && top[2] < bytes(sky.zenith)[2],
            "{top:?} {low:?}"
        );
        // Every pixel is the colour the sky states for the way it looks.
        for (x, y) in [
            (3, 1),
            (w / 2 + 9, h / 8),
            (w - 4, h / 4),
            (w / 2 + 9, h / 2 - 3),
        ] {
            let (drawn, stated) = (held(x, y), bytes(sky.colour(ray(x, y))));
            assert!(
                alike(drawn, stated),
                "at {x}, {y}: {drawn:?} for {stated:?}"
            );
        }
        // The disc stands where the sun does, brighter than the sky beside it.
        let clip = view_proj * (eye + sun * 100.0).extend(1.0);
        let (sun_x, sun_y) = (
            ((clip.x / clip.w + 1.0) / 2.0 * w as f32) as u32,
            ((1.0 - clip.y / clip.w) / 2.0 * h as f32) as u32,
        );
        let (disc, beside) = (held(sun_x, sun_y), held(sun_x + w / 4, sun_y));
        assert!(
            alike(disc, bytes(sky.colour(ray(sun_x, sun_y)))),
            "{disc:?}"
        );
        assert!(disc[0] > beside[0] + 40, "{disc:?} {beside:?}");

        // A far light adds its colour over the sky behind it, by the share its distance leaves it.
        let mut shares = Vec::new();
        for (lamp, (x, y)) in lamps.iter().zip([near_at, far_at]) {
            let point = point_of(lamp);
            let away = (view_proj * lamp.position.extend(1.0)).w;
            let (_, share) = light_drawn(point.radius, away, scale, h as f32);
            let behind = sky.colour(ray(x, y));
            let stated = bytes(std::array::from_fn(|c| behind[c] + point.colour[c] * share));
            assert!(alike(held(x, y), stated), "{:?} for {stated:?}", held(x, y));
            assert!(stated[0] > bytes(behind)[0] + 40);
            shares.push(share);
        }
        assert!(
            shares[0] == 1.0 && shares[1] < 0.95 && shares[1] > LEAST_SHARE,
            "{shares:?}"
        );

        // A wireframe is drawn over the background alone.
        let wires = frame_of(&bridge, &camera, ShadingMode::Wireframe);
        let [r, g, b, _] = shown(noon().clear);
        for (x, y) in [(w / 2 + 9, 1), near_at, (sun_x, sun_y)] {
            let [red, green, blue, _] = wires.get_pixel(x, y).0;
            let drawn = [red, green, blue].map(i32::from);
            assert!(alike(drawn, bytes([r, g, b])), "at {x}, {y}: {drawn:?}");
        }
    }

    #[test]
    fn a_surface_that_glows_is_drawn_unlit_with_no_tint_of_the_day_and_one_of_the_night_only_by_night(
    ) {
        use crate::state::world_session::mesh::{ArrivedLod, ArrivedMesh};
        use or_world::model::{rows_at, Instance, Instances};
        const WHAT: &str = "a_surface_that_glows_is_drawn_unlit_with_no_tint_of_the_day";
        let Some((device, queue)) = crate::render::test_device(WHAT) else {
            return;
        };
        let mut bridge = RenderBridge::new(
            Arc::new(device),
            Arc::new(queue),
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        // A model of two triangles, one a window lit by night and one a wall, 50 m ahead of the camera.
        let mesh = |glow: Glow| ArrivedMesh {
            vertices: [[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 2.0]]
                .map(|at| MeshVertex::new(at, [0.0, -1.0, 0.0], [0.0; 2]))
                .to_vec(),
            indices: vec![0, 1, 2],
            surface: Surface {
                glow,
                ..Surface::default()
            },
        };
        // And a sign of glass that glows at every hour, which blends.
        let mut sign = mesh(Glow::Always);
        sign.surface.alpha = Alpha::Blend;
        let model = ArrivedModel {
            lods: vec![ArrivedLod {
                until: 1000.0,
                meshes: vec![mesh(Glow::Night), mesh(Glow::None), sign],
            }],
            shape: Arc::default(),
        };
        let mut instances = Instances::of_width(0);
        instances.push(Instance {
            node: (0, 0),
            model: AssetKey(7),
            rows: rows_at(Vec3::new(0.0, 50.0, 0.0)),
            sphere: [0.0, 50.0, 0.0, 3.0],
            fade: 1.0,
            words: &[],
        });
        let sky = |night: f32| SkyFacts {
            zenith: [0.0; 3],
            horizon: [0.1; 3],
            sun_disc: [0.0; 3],
            sun_radius: 0.0,
            night,
        };
        let mut fed = Fed {
            sky: Some(sky(1.0)),
            selection: Some(Arc::new(crate::state::world_session::Selection {
                version: 1,
                instances,
                fading: false,
            })),
            models: vec![(AssetKey(7), Some(model))],
            ..Fed::default()
        };
        // Frames until the model is on the device and laid out.
        for _ in 0..8 {
            bridge.begin_frame();
            bridge.refresh_world_feed(&mut fed);
            bridge.light_world_feed();
        }
        let day_tint = lit_by(&noon()).1;
        assert!(
            day_tint > 1.5,
            "the day's tint is no tint of one: {day_tint}"
        );
        let plain = &bridge.world.plain;
        assert_eq!(bridge.world_feed_lit().2, 2, "the window and the sign glow");
        let tints: Vec<[f32; 3]> = (plain.laid.iter())
            .map(|laid| [laid.tint[0], laid.tint[1], laid.tint[2]])
            .collect();
        // The instance as the wall takes it, then once again for the window and the sign with no tint of the day.
        assert_eq!(tints, [[day_tint; 3], [1.0; 3]]);
        let buckets = |plain: &Plain| -> Vec<(Glow, bool, WorldBucket)> {
            let made = plain.materials.iter();
            made.map(|material| (material.glow, material.glowing, material.drawn_in))
                .collect()
        };
        assert_eq!(
            buckets(plain),
            [
                (Glow::Night, true, WorldBucket::Emissive),
                (Glow::None, false, WorldBucket::Opaque),
                // What blends stays blended, or it would hide what stands behind it.
                (Glow::Always, true, WorldBucket::Blend)
            ]
        );
        draw(&bridge);

        // By day the window is a surface as any other: lit, tinted by the day, in its own bucket.
        fed.sky = Some(sky(0.0));
        for _ in 0..2 {
            bridge.begin_frame();
            bridge.refresh_world_feed(&mut fed);
            bridge.light_world_feed();
        }
        let plain = &bridge.world.plain;
        assert_eq!(bridge.world_feed_lit().2, 1, "the sign glows by day too");
        assert_eq!(plain.laid.len(), 2);
        assert_eq!(
            buckets(plain),
            [
                (Glow::Night, false, WorldBucket::Opaque),
                (Glow::None, false, WorldBucket::Opaque),
                (Glow::Always, true, WorldBucket::Blend)
            ]
        );
    }

    #[test]
    fn an_instance_takes_the_colour_its_body_states_over_the_days_tint() {
        use or_world::model::{rows_at, Instance, Instances};
        let mut plain = Plain::default();
        let slot = Slot::Ready {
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
        plain.tint = 2.0;
        plain.lay(&instances, camera.view_proj(1.0), Vec3::ZERO);
        let tints: Vec<[f32; 3]> = (plain.laid.iter())
            .map(|laid| [laid.tint[0], laid.tint[1], laid.tint[2]])
            .collect();
        assert_eq!(tints, [[0.5, 1.0, 0.25], [2.0; 3]]);
    }

    #[test]
    fn a_map_is_asked_for_smaller_the_farther_it_is_seen() {
        let sizes: Vec<u32> = [0.0, 29.9, 30.0, 299.0, 899.0, 5000.0]
            .into_iter()
            .map(pixels_at)
            .collect();
        assert_eq!(sizes, [1024, 1024, 512, 256, 128, FAR_PIXELS]);
    }

    #[test]
    fn a_white_sun_lights_at_the_worlds_strength_and_night_not_at_all() {
        let facts = |key: f32, ambient: f32| FrameFacts {
            sun: Vec3::Z,
            key: [key; 3],
            ambient: [ambient; 3],
            exposure: 1.0,
            clear: [0.0; 3],
        };
        // The key times the tint is the sun's own strength, whatever the ambient light.
        for ambient in [0.05, PASS_AMBIENT, 0.3] {
            let (key, tint) = lit_by(&facts(1.0, ambient));
            assert!((key * tint - SUN_STRENGTH).abs() < 1e-5, "{ambient}");
            assert!((tint * PASS_AMBIENT - ambient).abs() < 1e-5, "{ambient}");
        }
        assert_eq!(lit_by(&facts(0.0, 0.05)).0, 0.0);
        assert!(lit_by(&facts(1.0, 0.0)).0.is_finite());
        // A clear colour is stated to the renderer as a screen holds it: a linear mid grey is brighter than half there.
        let grey = shown([0.5; 3]);
        assert!((grey[0] - 0.7354).abs() < 1e-3, "{grey:?}");
        assert_eq!(
            (shown([0.0; 3]), shown([1.0; 3])[3]),
            ([0.0, 0.0, 0.0, 1.0], 1.0)
        );
    }

    #[test]
    fn the_picked_node_is_laid_through_the_shift_of_a_drag_and_a_twin_of_it_is_not() {
        use or_world::model::{rows_at, Instance, Instances};
        let mut plain = Plain::default();
        let whole = Slot::Ready {
            lods: vec![Lod {
                until: 9000.0,
                meshes: Vec::new(),
            }],
            bytes: 0,
            held: 0,
        };
        plain.models.insert(AssetKey(7), whole);
        plain.tint = 1.0;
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
        plain.lay(&instances, camera.view_proj(1.0), Vec3::ZERO);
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
        plain.lay(&instances, camera.view_proj(1.0), Vec3::ZERO);
        assert!(plain.laid.iter().all(|laid| laid.rows == rows_at(stood)));
    }

    #[test]
    fn instances_are_laid_a_run_a_model_and_level_and_what_the_camera_does_not_see_is_left_out() {
        use or_world::model::{rows_at, Instance, Instances};
        let mut plain = Plain::default();
        let lods = |untils: &[f32]| Slot::Ready {
            lods: (untils.iter())
                .map(|until| Lod {
                    until: *until,
                    meshes: Vec::new(),
                })
                .collect(),
            bytes: 0,
            held: 0,
        };
        plain.models.insert(AssetKey(7), lods(&[50.0, 500.0]));
        plain.models.insert(AssetKey(9), lods(&[9000.0]));
        let mut instances = Instances::of_width(0);
        // Along +Y ahead of a camera at the origin: near and far of one model, one of another, one behind, and one of a model not on the device.
        for (node, model, y) in [
            (0, 7, 20.0),
            (1, 9, 100.0),
            (2, 7, 200.0),
            (3, 7, -100.0),
            (4, 5, 30.0),
            (5, 7, 300.0),
        ] {
            instances.push(Instance {
                node: (0, node),
                model: AssetKey(model),
                rows: rows_at(Vec3::new(0.0, y, 0.0)),
                sphere: [0.0, y, 0.0, 2.0],
                fade: 1.0 - node as f32 * 0.1,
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
        plain.tint = 2.0;
        let runs = plain.lay(&instances, camera.view_proj(1.0), Vec3::ZERO);
        assert_eq!(
            runs.seen, 4,
            "the one behind and the one not on the device are left out"
        );
        let tinted = |laid: &WorldInstance| laid.tint[..3] == [2.0; 3];
        assert!(plain.laid.iter().all(tinted), "each takes the day's tint");
        let stated: Vec<(u32, u32, std::ops::Range<u32>)> = (runs.runs.iter())
            .map(|(model, level, range, _)| (*model, *level, range.clone()))
            .collect();
        // Model 7 is the first the selection names and 9 the second; 7 draws its near level once and its far level twice.
        assert_eq!(stated, [(0, 0, 0..1), (0, 1, 1..3), (1, 0, 3..4)]);
        let fades: Vec<f32> = plain.laid.iter().map(|laid| laid.tint[3]).collect();
        assert_eq!(
            fades,
            [1.0, 0.8, 0.5, 0.9],
            "each keeps its own fade, the nearer of a run first"
        );
        assert_eq!(plain.spheres.len(), plain.laid.len());
        // The node a person picked is laid with the tint of a pick over the day's, and no other is.
        let picked_by_day = PICKED_TINT.map(|c| c * 2.0);
        plain.picked = Some((0, 2));
        plain.lay(&instances, camera.view_proj(1.0), Vec3::ZERO);
        let tinted: Vec<bool> = (plain.laid.iter())
            .map(|laid| laid.tint[..3] == picked_by_day)
            .collect();
        assert_eq!(tinted, [false, true, false, false]);
        assert_eq!(plain.laid[1].tint[3], 0.8, "it keeps its fade");
        // An instance of its model laid exactly where it stands is tinted with it, and no other of that model.
        instances.push(Instance {
            node: (1, 0),
            model: AssetKey(7),
            rows: rows_at(Vec3::new(0.0, 200.0, 0.0)),
            sphere: [0.0, 200.0, 0.0, 2.0],
            fade: 1.0,
            words: &[],
        });
        plain.lay(&instances, camera.view_proj(1.0), Vec3::ZERO);
        let tinted = (plain.laid.iter()).filter(|laid| laid.tint[..3] == picked_by_day);
        assert_eq!(tinted.count(), 2);
        assert_eq!(plain.laid.len(), 5);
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

    #[test]
    fn the_models_longest_unheld_are_let_go_until_the_rest_fit_and_one_held_lately_stays() {
        let mut plain = Plain::default();
        let slot = |bytes, held| Slot::Ready {
            lods: Vec::new(),
            bytes,
            held,
        };
        plain.frame = 1000;
        for (key, held) in [(1, 10), (2, 5), (3, 990), (4, 700)] {
            plain.models.insert(AssetKey(key), slot(100, held));
            plain.model_bytes += 100;
        }
        plain.models.insert(AssetKey(9), Slot::Missing);
        assert_eq!(plain.evict_models(400), [], "what fits is kept");
        // The longest unheld first, and no more than the budget asks.
        assert_eq!(plain.evict_models(250), [AssetKey(2), AssetKey(1)]);
        assert_eq!(plain.model_bytes, 200);
        // The one a selection held inside the idle frames stays whatever the budget.
        assert_eq!(plain.evict_models(0), [AssetKey(4)]);
        assert!(plain.models.contains_key(&AssetKey(3)) && plain.model_bytes == 100);
        assert!(matches!(plain.models[&AssetKey(9)], Slot::Missing));
    }
}
