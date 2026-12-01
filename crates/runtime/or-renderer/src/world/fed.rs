//! A world of GTA V drawn by the game's own programs: each mesh of each entity by one indexed draw of the technique the game's rule gives its material in a step of the frame, with the buffers the game sets for a draw written for it.
//!
//! ⚠ Host code: it picks, orders and feeds, and decides no pixel's colour. A material whose pass cannot be picked or built is listed with the reason.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use glam::Mat4;
use or_io::gta5::shaders::render_state::RenderState;
use or_io::gta5::shaders::spirv_pack::{Effect, Pass, Technique};
use or_world::model::VertexLayout;
use or_world_gta5::profile::{self, EntityFacts, MaterialFacts, Step};

use super::{Placed, WorldDraw};
use crate::game_shaders::deferred::{gbuffer_target, GBUFFER_TARGETS};
use crate::game_shaders::fed::{
    self, bind_groups, Asked, Bound, Entity, FedPass, Feed, Given, PerDraw, View, Wrote,
};
use crate::game_shaders::pack::GamePack;
use crate::game_shaders::pipeline::{DrawState, Target};
use crate::game_shaders::quad::pair_of;
use crate::game_shaders::states::stated_over;

/// What a mesh of GTA V is drawn with by the game's programs: its shader as its file states it, with each map on the device.
#[derive(Debug)]
pub struct FedMaterial {
    /// The hash of the shader's name.
    pub effect: u32,
    /// The file's draw bucket byte.
    pub bucket: u8,
    pub skinned: bool,
    /// Each parameter by the hash of its name.
    pub parameters: Vec<(u32, Vec<f32>)>,
    /// Each map on the device by the hash of its sampler's name, read as its file stores it.
    pub textures: Vec<(u32, wgpu::TextureView)>,
}

/// The variables GTA V's profile says the game sets for a draw.
pub fn per_draw() -> Vec<PerDraw> {
    let listed = profile::PER_DRAW.iter();
    listed.map(|set| (set.name, set.of_view)).collect()
}

/// A pipeline is one for each pair of programs, the states its pass states, the step it is drawn in and the layout of the meshes it reads.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct PassKey {
    vertex: String,
    pixel: Option<String>,
    states: Vec<RenderState>,
    step: Step,
    layout: VertexLayout,
}

enum Built {
    Ready(u32),
    Refused(Arc<str>),
}

/// What draws one material's meshes of one layout in one step.
#[derive(Clone)]
struct Ready {
    pass: u32,
    bound: u32,
    reference: u32,
    effect: Arc<str>,
    technique: Arc<str>,
}

/// A material met in a frame, kept while a mesh holds it, with what draws it for each layout and step it was drawn in.
struct Known {
    material: Arc<FedMaterial>,
    ready: Vec<(Arc<VertexLayout>, Step, Ready)>,
}

/// One indexed draw of one mesh of one entity in one view.
struct Item {
    key: u64,
    draw: u32,
    pass: u32,
    bound: u32,
    offsets: u32,
    reference: u32,
}

/// What a frame of a fed world drew and left out, a mesh of a draw counted once however many entities it draws.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FedReport {
    /// Draws issued in each view of the frame: the camera's, then each cascade's.
    pub draws: Vec<usize>,
    /// Meshes drawn by their own effect.
    pub own: usize,
    /// Meshes left out because their material's pass could not be picked or built, by effect and reason.
    pub refused: BTreeMap<(String, String), usize>,
    /// Meshes of a draw bucket no step of the frame draws yet, by effect.
    pub not_drawn_yet: BTreeMap<String, usize>,
    /// Pipelines asked for since the pack was given, and how many of them built.
    pub pipelines: (usize, usize),
    pub wrote: Wrote,
}

/// A world's draws by the game's programs, on the device.
pub(crate) struct FedWorld {
    pack: Arc<GamePack>,
    feed: Feed,
    /// Each effect of the pack by the hash of its name.
    effects: HashMap<u32, usize>,
    passes: Vec<FedPass>,
    built: HashMap<PassKey, Built>,
    known: HashMap<usize, Known>,
    bounds: Vec<Option<(Bound, u32, usize)>>,
    free: Vec<u32>,
    /// The frame's draws, view by view, in the order they are issued.
    items: Vec<Vec<Item>>,
    offsets: Vec<u32>,
    /// What the items were made for: the world's set and the views.
    made_for: Option<(u64, Vec<View>)>,
    report: FedReport,
    frames: u64,
}

/// The matrix the three rows of an instance stand for.
fn matrix_of(rows: &[[f32; 4]; 3]) -> Mat4 {
    Mat4::from_cols_array_2d(&[rows[0], rows[1], rows[2], [0.0, 0.0, 0.0, 1.0]]).transpose()
}

/// The target and the draw a pass of `step` is built for before what the profile and the pass state.
fn base_of(step: Step) -> (Target, DrawState) {
    match step {
        Step::GBuffer => (
            Target {
                colour_attachments: Some(GBUFFER_TARGETS),
                ..gbuffer_target()
            },
            DrawState::default(),
        ),
        Step::Cascade => (
            Target {
                colour: crate::game_shaders::deferred::GBUFFER_FORMAT,
                depth: crate::game_shaders::shadow::MAP_FORMAT,
                depth_compare: wgpu::CompareFunction::Less,
                blend: None,
                colour_attachments: Some(0),
            },
            DrawState {
                // ⚠ The host's: a caster is held back by how steeply it meets the light, as the frame of one drawable holds it, so that it does not shade itself.
                depth_bias: wgpu::DepthBiasState {
                    constant: 4,
                    slope_scale: 2.5,
                    clamp: 0.0,
                },
                ..DrawState::default()
            },
        ),
    }
}

impl FedWorld {
    pub(crate) fn new(device: &wgpu::Device, pack: Arc<GamePack>) -> Self {
        let named =
            |effect: &Effect| or_io::string_hash(effect.name.to_ascii_lowercase().as_bytes());
        let effects = (pack.manifest().effects.iter().enumerate())
            .map(|(at, effect)| (named(effect), at))
            .collect();
        Self {
            feed: Feed::new(device, &per_draw()),
            pack,
            effects,
            passes: Vec::new(),
            built: HashMap::new(),
            known: HashMap::new(),
            bounds: Vec::new(),
            free: Vec::new(),
            items: Vec::new(),
            offsets: Vec::new(),
            made_for: None,
            report: FedReport::default(),
            frames: 0,
        }
    }

    pub(crate) fn report(&self) -> &FedReport {
        &self.report
    }

    /// The technique and the pass the game's rule gives `material` in `step`, or why there is none; `Ok(None)` where the step draws no material of its bucket.
    fn asked<'p>(
        pack: &'p GamePack,
        effects: &HashMap<u32, usize>,
        material: &FedMaterial,
        step: Step,
    ) -> Result<Option<(&'p Effect, &'p Technique, &'p Pass)>, String> {
        let Some(effect) = effects.get(&material.effect) else {
            return Err(format!(
                "the pack has no effect of the hash {:#010x}",
                material.effect
            ));
        };
        let effect = &pack.manifest().effects[*effect];
        let has = |name: &str| effect.techniques.iter().find(|t| t.name == name);
        let facts = MaterialFacts {
            skinned: material.skinned,
            casts_by_a_map: has(profile::cascade_by_a_map(material.skinned)).is_some(),
        };
        let Some(name) = profile::technique(step, material.bucket, EntityFacts::default(), facts)
        else {
            return Ok(None);
        };
        let technique = has(name).ok_or_else(|| format!("no technique {name}"))?;
        let pass = (technique.passes.first()).ok_or_else(|| format!("{name} has no pass"))?;
        pair_of(pass).ok_or_else(|| format!("{name} is no vertex and pixel stage"))?;
        Ok(Some((effect, technique, pass)))
    }

    /// What draws the meshes laid out as `layout` of `material` in `step`: found, or built and bound now.
    fn ready(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        material: &Arc<FedMaterial>,
        layout: &Arc<VertexLayout>,
        step: Step,
    ) -> Result<Option<Ready>, String> {
        let at = Arc::as_ptr(material) as usize;
        if let Some(known) = self.known.get(&at) {
            let found = (known.ready.iter())
                .find(|(of, in_step, _)| Arc::ptr_eq(of, layout) && *in_step == step);
            if let Some((_, _, ready)) = found {
                return Ok(Some(ready.clone()));
            }
        }
        let pack = Arc::clone(&self.pack);
        let Some((effect, technique, pass)) = Self::asked(&pack, &self.effects, material, step)?
        else {
            return Ok(None);
        };
        let (vertex, pixel) = pair_of(pass).ok_or("no pair of stages")?;
        let key = PassKey {
            vertex: vertex.clone(),
            pixel: pixel.cloned(),
            states: pass.states.clone(),
            step,
            layout: (**layout).clone(),
        };
        let (target, draw) = base_of(step);
        let (draw, target, reference) =
            stated_over(profile::default_states(step), &pass.states, &draw, &target);
        if !self.built.contains_key(&key) {
            let asked = Asked {
                effect,
                technique,
                pass,
            };
            let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let per_draw = self.feed.per_draw().to_vec();
            let made = fed::build(device, &pack, asked, layout, (&target, &draw), &per_draw);
            let refused = pollster::block_on(scope.pop());
            self.report.pipelines.0 += 1;
            let built = match (made, refused) {
                (Ok(pass), None) => {
                    self.passes.push(pass);
                    self.report.pipelines.1 += 1;
                    Built::Ready(self.passes.len() as u32 - 1)
                }
                (Err(error), _) => Built::Refused(error.to_string().into()),
                (_, Some(error)) => Built::Refused(error.to_string().replace('\n', " ").into()),
            };
            self.built.insert(key.clone(), built);
        }
        let pass = match &self.built[&key] {
            Built::Ready(pass) => *pass,
            Built::Refused(why) => return Err(why.to_string()),
        };
        let given = Given {
            effect,
            parameters: &material.parameters,
            textures: &material.textures,
        };
        let bound = self
            .feed
            .bind(device, queue, &self.passes[pass as usize], &given);
        let slot = match self.free.pop() {
            Some(slot) => {
                self.bounds[slot as usize] = Some((bound, pass, at));
                slot
            }
            None => {
                self.bounds.push(Some((bound, pass, at)));
                self.bounds.len() as u32 - 1
            }
        };
        let ready = Ready {
            pass,
            bound: slot,
            reference,
            effect: effect.name.as_str().into(),
            technique: technique.name.as_str().into(),
        };
        let known = self.known.entry(at).or_insert_with(|| Known {
            material: Arc::clone(material),
            ready: Vec::new(),
        });
        (known.ready).push((Arc::clone(layout), step, ready.clone()));
        Ok(Some(ready))
    }

    /// Let go of what was made for the materials no mesh holds any longer.
    fn prune(&mut self) {
        let gone: Vec<usize> = (self.known.iter())
            .filter(|(_, known)| Arc::strong_count(&known.material) == 1)
            .map(|(at, _)| *at)
            .collect();
        if gone.is_empty() {
            return;
        }
        for at in &gone {
            self.known.remove(at);
        }
        for (slot, held) in self.bounds.iter_mut().enumerate() {
            if held.as_ref().is_some_and(|(_, _, of)| gone.contains(of)) {
                *held = None;
                self.free.push(slot as u32);
            }
        }
    }

    /// Make the frame's draws: for each view of `views`, the camera's first and then each cascade's, one draw for each mesh of each entity of `draws` the view takes, with what the game sets for it written. `set` counts the sets of the world, `origin` names the entity of each of `given`, and `takes` says whether a view after the first draws an entity.
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        (draws, given, origin, set): (&[WorldDraw], &[Placed], &[u32], u64),
        views: Vec<View>,
        takes: &dyn Fn(usize, u32) -> bool,
    ) {
        if (self.made_for.as_ref()).is_some_and(|(of, seen)| *of == set && *seen == views) {
            return;
        }
        self.frames += 1;
        if self.frames.is_multiple_of(64) {
            self.prune();
        }
        let steps = |view: usize| match view {
            0 => Step::GBuffer,
            _ => Step::Cascade,
        };
        let pipelines = self.report.pipelines;
        self.report = FedReport {
            pipelines,
            ..FedReport::default()
        };
        // What draws each mesh in each step, worked out once a draw.
        let mut of_draw: Vec<[Option<Ready>; 2]> = Vec::with_capacity(draws.len());
        for draw in draws {
            let mut both = [None, None];
            let Some(material) = &draw.mesh.fed else {
                of_draw.push(both);
                continue;
            };
            for (at, step) in [Step::GBuffer, Step::Cascade].into_iter().enumerate() {
                if at > 0 && views.len() < 2 {
                    continue;
                }
                match self.ready(device, queue, material, &draw.mesh.layout, step) {
                    Ok(Some(ready)) => {
                        if step == Step::GBuffer {
                            self.report.own += 1;
                        }
                        both[at] = Some(ready);
                    }
                    Ok(None) => {
                        if step == Step::GBuffer {
                            let effect = self.effect_name(material.effect);
                            *self.report.not_drawn_yet.entry(effect).or_default() += 1;
                        }
                    }
                    Err(why) => {
                        if step == Step::GBuffer {
                            let effect = self.effect_name(material.effect);
                            *self.report.refused.entry((effect, why)).or_default() += 1;
                        }
                    }
                }
            }
            of_draw.push(both);
        }
        // Entity by entity, so that what the game sets once an entity is written once for all its meshes and views.
        let mut order: Vec<(u32, u32, u32)> = Vec::with_capacity(given.len());
        for (at, draw) in draws.iter().enumerate() {
            for placed in draw.instances.clone() {
                let entity = origin.get(placed as usize).copied().unwrap_or(placed);
                order.push((entity, at as u32, placed));
            }
        }
        order.sort_unstable();
        self.feed.begin(views.clone());
        self.offsets.clear();
        self.items.clear();
        self.items.resize_with(views.len(), Vec::new);
        let mut entity_now = None;
        for (entity, at, placed) in order {
            let Some(instance) = given.get(placed as usize) else {
                continue;
            };
            if entity_now != Some(entity) {
                self.feed.entity();
                entity_now = Some(entity);
            }
            let fed = Entity::at(matrix_of(&instance.instance.rows));
            let page = draws[at as usize].mesh.page;
            for view in 0..views.len() {
                let Some(ready) = &of_draw[at as usize][steps(view) as usize] else {
                    continue;
                };
                if view > 0 && !takes(view, placed) {
                    continue;
                }
                let Some((bound, _, _)) = &self.bounds[ready.bound as usize] else {
                    continue;
                };
                let offsets = self.offsets.len() as u32;
                self.feed
                    .offsets(bound, view as u32, &fed, &mut self.offsets);
                self.items[view].push(Item {
                    // The pipeline, then the material's groups, then the page's buffers change least.
                    key: (u64::from(ready.pass) << 44)
                        | (u64::from(ready.bound & 0xff_ffff) << 20)
                        | u64::from(page & 0xf_ffff),
                    draw: at,
                    pass: ready.pass,
                    bound: ready.bound,
                    offsets,
                    reference: ready.reference,
                });
            }
        }
        let (_, wrote) = self.feed.end(device, queue);
        self.bind_again(device, queue);
        for items in &mut self.items {
            items.sort_by_key(|item| item.key);
        }
        self.report.draws = self.items.iter().map(Vec::len).collect();
        self.report.wrote = wrote;
        self.made_for = Some((set, views));
    }

    fn effect_name(&self, hash: u32) -> String {
        match self.effects.get(&hash) {
            Some(at) => self.pack.manifest().effects[*at].name.clone(),
            None => format!("{hash:#010x}"),
        }
    }

    /// Make each group again that binds an arena made again since.
    fn bind_again(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        for held in self.bounds.iter_mut().flatten() {
            let (bound, pass, at) = held;
            if !self.feed.is_stale(bound) {
                continue;
            }
            let Some(known) = self.known.get(at) else {
                continue;
            };
            let Some(effect) = self.effects.get(&known.material.effect) else {
                continue;
            };
            let given = Given {
                effect: &self.pack.manifest().effects[*effect],
                parameters: &known.material.parameters,
                textures: &known.material.textures,
            };
            *bound = (self.feed).bind(device, queue, &self.passes[*pass as usize], &given);
        }
    }

    /// Issue the draws of the view `view` of the frame into `pass`.
    pub(crate) fn record(&self, pass: &mut wgpu::RenderPass<'_>, view: usize, draws: &[WorldDraw]) {
        let Some(items) = self.items.get(view) else {
            return;
        };
        let (mut pipeline, mut vertices, mut indices) = (u32::MAX, None, None);
        for item in items {
            let (Some(fed), Some(Some((bound, _, _)))) = (
                self.passes.get(item.pass as usize),
                self.bounds.get(item.bound as usize),
            ) else {
                continue;
            };
            let Some(mesh) = draws.get(item.draw as usize).map(|draw| &*draw.mesh) else {
                continue;
            };
            if pipeline != item.pass {
                pass.set_pipeline(&fed.built.pipeline);
                if let Some(defaults) = &fed.defaults {
                    pass.set_vertex_buffer(1, defaults.slice(..));
                }
                pipeline = item.pass;
            }
            if vertices != Some(&mesh.vertices) {
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                vertices = Some(&mesh.vertices);
            }
            if indices != Some(&mesh.indices) {
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                indices = Some(&mesh.indices);
            }
            pass.set_stencil_reference(item.reference);
            let from = item.offsets as usize;
            let set = self.offsets.get(from..from + bound.offsets());
            bind_groups(pass, bound, set.unwrap_or(&[]));
            if let Some(material) = mesh.fed.as_ref().filter(|_| crate::recorder::on()) {
                if let Some((_, _, ready)) = (self.known.get(&(Arc::as_ptr(material) as usize)))
                    .and_then(|known| known.ready.iter().find(|(_, _, r)| r.bound == item.bound))
                {
                    crate::recorder::draw(&ready.effect, &ready.technique, 1);
                }
            }
            pass.draw_indexed(
                mesh.first_index..mesh.first_index + mesh.index_count,
                mesh.base_vertex,
                0..1,
            );
        }
    }
}
