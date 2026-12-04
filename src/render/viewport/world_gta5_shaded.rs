//! GTA V Shaded-mode helpers for a fed world: shader material bindings, instanced grass batches,
//! model and map far lights, and per-entity profile values. Keeping these here leaves
//! `world_plain.rs` free of GTA V concrete types.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{Mat4, Vec3};
use or_renderer::game_shaders::gta5::Shader;
use or_renderer::world::{FedEntity, FedMaterial, WorldBatch, WorldLights};
use or_renderer::{Frustum, WorldMesh};
use or_world::model::Instances;
use or_world::streaming::NodeId;
use or_world_gta5::grass::{GrassList, RAW_INSTANCE};
use or_world_gta5::profile::{self, EntityWord};

use super::host;
use super::plain::MapKey;
use crate::render::viewport::world_lights;
use crate::state::world_session::mesh::{Gta5ShadedMesh, Gta5ShadedModel};
use crate::state::world_session::Selection;

/// Per-mesh GTA V shader state held on the device alongside the neutral mesh slot.
pub(super) struct ShadedMesh {
    /// Every map its material binds, each by the hash of its sampler's name.
    bound: Arc<[(u32, MapKey)]>,
    /// Its shader as its file states it, which the game's own programs draw it with.
    shader: Option<Arc<Shader>>,
    /// What a Shaded frame draws it with, and the maps it was made of by their stamps.
    fed: host::Fed,
}

impl ShadedMesh {
    pub(super) fn from_arrived(shaded: Option<&Gta5ShadedMesh>) -> Self {
        match shaded {
            Some(shaded) => Self {
                bound: shaded
                    .maps
                    .iter()
                    .map(|(sampler, ask)| (*sampler, (ask.scope, ask.name)))
                    .collect(),
                shader: shaded.shader.clone(),
                fed: None,
            },
            None => Self {
                bound: Arc::from([]),
                shader: None,
                fed: None,
            },
        }
    }

    /// Every texture key bound by this mesh's GTA V material.
    pub(super) fn bound_keys(&self) -> impl Iterator<Item = MapKey> + '_ {
        self.bound.iter().map(|(_, key)| *key)
    }

    /// Update and borrow what the game's own programs draw this mesh with.
    pub(super) fn fed_for<'a, 'b>(
        &'a mut self,
        shaded: bool,
        on_device: impl Fn(&MapKey) -> Option<(&'b wgpu::TextureView, u64)>,
    ) -> &'a host::Fed {
        if !shaded {
            self.fed = None;
            return &self.fed;
        }
        let Some(shader) = &self.shader else {
            self.fed = None;
            return &self.fed;
        };
        // One past the stamps of its maps, so that a material of no map on the device is counted too.
        let stamps = self.bound.iter().filter_map(|(_, key)| on_device(key));
        let making = stamps.fold(1u64, |sum, (_, stamp)| {
            sum.wrapping_mul(1_000_003).wrapping_add(stamp)
        });
        if self.fed.as_ref().is_some_and(|(_, of)| *of == making) {
            return &self.fed;
        }
        let textures = self.bound.iter().filter_map(|(sampler, key)| {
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
        self.fed = Some((Arc::new(fed), making));
        &self.fed
    }
}

/// A grass list a Shaded frame draws as one batch by the game's instanced programs.
pub(super) struct BatchRun {
    pub node: NodeId,
    /// Its model among the selection's, and the level it is drawn at.
    pub model: u32,
    pub level: u32,
    pub fade: f32,
    /// How near its box stands.
    pub away: f32,
}

/// The grass lists of a selection's GTA V bodies by their nodes, for a Shaded frame.
#[derive(Default)]
pub(super) struct Grass<'a>(HashMap<NodeId, &'a GrassList>);

impl<'a> Grass<'a> {
    /// Collect a Shaded frame's grass lists from any GTA V bodies in `selection`.
    pub(super) fn gather(selection: &'a Selection, shaded: bool) -> Self {
        let mut grass = HashMap::new();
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
        Self(grass)
    }

    /// Bounding sphere of the grass list at `node`, if this node is drawn as a grass batch.
    pub(super) fn sphere_of(&self, node: NodeId, least_radius: f32) -> Option<(Vec3, f32)> {
        let list = self.0.get(&node)?;
        let centre = (list.min + list.max) / 2.0;
        let radius = ((list.max - list.min).length() / 2.0).max(least_radius);
        Some((centre, radius))
    }
}

/// The device buffers for instanced grass batches drawn in Shaded mode.
#[derive(Default)]
pub(super) struct BatchBuffers {
    /// The buffer of a batch's instances as the game's programs read them, how many it holds, and the layout that last drew it.
    buffers: HashMap<u64, (wgpu::Buffer, u32, u64)>,
    layouts: u64,
}

impl BatchBuffers {
    /// Build instanced grass batches for `runs`, evicting buffers unused in this layout.
    pub(super) fn emit(
        &mut self,
        device: &wgpu::Device,
        runs: &[BatchRun],
        grass: &Grass<'_>,
        least_radius: f32,
        mut meshes_for: impl FnMut(u32, u32) -> Option<Vec<Arc<WorldMesh>>>,
    ) -> Vec<WorldBatch> {
        self.layouts += 1;
        let mut batches = Vec::with_capacity(runs.len());
        for run in runs {
            let Some(list) = grass.0.get(&run.node) else {
                continue;
            };
            let Some(meshes) = meshes_for(run.model, run.level) else {
                continue;
            };
            // ⚠ By where the list's records lie and what it states of itself: a body read again lays them elsewhere, and its buffer is then made again.
            let id = {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                let at = std::ptr::from_ref::<GrassList>(list) as usize;
                (at, run.node, list.archetype, list.instances.len()).hash(&mut hasher);
                list.min.to_array().map(f32::to_bits).hash(&mut hasher);
                hasher.finish()
            };
            let (buffer, count, used) = self.buffers.entry(id).or_insert_with(|| {
                let raw = list.raw_instances();
                let contents = (!raw.is_empty()).then_some(raw.as_slice());
                let desc = wgpu::util::BufferInitDescriptor {
                    label: Some("world-grass-batch"),
                    // A list of no instance still binds a record.
                    contents: contents.unwrap_or(&[0; RAW_INSTANCE]),
                    usage: wgpu::BufferUsages::STORAGE,
                };
                let buffer = wgpu::util::DeviceExt::create_buffer_init(device, &desc);
                (buffer, list.instances.len() as u32, 0)
            });
            *used = self.layouts;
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
                sphere: [centre.x, centre.y, centre.z, radius.max(least_radius)],
                entity: values.into(),
            });
        }
        let layouts = self.layouts;
        self.buffers.retain(|_, (_, _, used)| *used == layouts);
        batches
    }
}

/// Gather the lights of a Shaded GTA V frame from model lights and the selection's far lights.
pub(super) fn gather_lights<'a>(
    selection: &Selection,
    lit_by: Option<world_lights::LitBy>,
    shaded: bool,
    (view_proj, eye): (Mat4, Vec3),
    model_of: &dyn Fn(u32) -> Option<&'a Gta5ShadedModel>,
) -> (WorldLights, world_lights::LightsDrawn) {
    let Some(lit_by) = lit_by.filter(|_| shaded) else {
        return Default::default();
    };
    let carried = |model: u32| {
        let gta5 = model_of(model)?;
        Some((&gta5.lights[..], gta5.light_box))
    };
    let mut far = selection.bodies.iter().map(|body| body.lights());
    let seen = (&Frustum::of(view_proj), eye);
    world_lights::gathered(&selection.instances, &carried, &mut far, &lit_by, seen)
}

/// What GTA V's profile makes of the word its body gave instance `at` for a Shaded frame, and whether it asks the time cycle for ambient scales.
pub(super) fn entity_values(instances: &Instances, at: usize, shaded: bool) -> (FedEntity, bool) {
    let width = instances.width();
    let word = instances.words.get(at * width + or_world_gta5::WORDS - 1);
    let stated = word.filter(|_| shaded && width >= or_world_gta5::WORDS);
    let values = stated.map(|word| profile::draw_values(EntityWord::of(*word), instances.fade[at]));
    let asks = values.is_some_and(|values| values.asks_the_cycle);
    (
        values.map_or_else(FedEntity::default, FedEntity::from),
        asks,
    )
}
