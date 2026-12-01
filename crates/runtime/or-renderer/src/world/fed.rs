//! A world of GTA V drawn by the game's own programs: each mesh of each entity by one indexed draw of the technique the game's rule gives its material in a step of the frame, with the buffers the game sets for a draw written for it.
//!
//! ⚠ Host code: it picks, orders and feeds, and decides no pixel's colour. A material whose pass cannot be picked or built is listed with the reason.

use std::collections::{BTreeMap, HashMap};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use glam::Mat4;
use or_io::gta5::shaders::render_state::RenderState;
use or_io::gta5::shaders::spirv_pack::{Effect, Pass, Technique};
use or_world::model::VertexLayout;
use or_world_gta5::grass;
use or_world_gta5::profile::{self, EntityFacts, MaterialFacts, Step};
use or_world_gta5::wind::{tree_wind, WorldWind};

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

/// A batch of a world as the game's own instanced programs draw it: every instance of it by one draw of each of its meshes, read from a buffer of the batch's own.
pub struct WorldBatch {
    /// A number of its own, the same from one frame to the next.
    pub id: u64,
    /// The meshes of the model each of its instances is, at the level the batch is drawn at.
    pub meshes: Vec<Arc<super::WorldMesh>>,
    /// Its instances as the game's programs read them, a record each.
    pub raw: wgpu::Buffer,
    pub count: u32,
    /// What the game sets for a draw of it, each by the hash of its variable's name.
    pub parameters: Vec<(u32, Vec<f32>)>,
    /// The sphere about it, `[x, y, z, radius]`, which a view takes it by.
    pub sphere: [f32; 4],
    /// What the game sets for a draw of it as it does for an entity.
    pub entity: FedEntity,
}

/// The groups of one mesh of one batch for one pass, which bind the batch's own buffer of instances.
struct BatchBound {
    /// The batch, the pass, which of the batch's meshes, and the material that mesh was handed with: one whose maps came since is another.
    key: (u64, u32, u32, usize),
    bound: Bound,
    /// The effect that draws it, which is the default where its own cannot.
    effect: Arc<str>,
    technique: Arc<str>,
}

/// What the game sets for a draw of one entity of a world beside its matrices, as its title's profile works it out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FedEntity {
    /// The alpha, the artificial and the natural ambient scale, and the emissive scale.
    pub scalars: [f32; 4],
    /// How much of each pixel of a square of two by two it keeps.
    pub fade: [f32; 4],
    /// One where it stands in an interior.
    pub interior: f32,
    /// The row of its material's palette it is tinted by.
    pub tint_row: u8,
    /// Whether it fades, and is drawn into the G-buffer by the technique that clips.
    pub fading: bool,
    /// Its alpha, which what blends over the lit frame is blended by.
    pub alpha: f32,
}

impl Default for FedEntity {
    /// An entity that is whole, out of doors and tinted by the first row: what one drawable alone is drawn as.
    fn default() -> Self {
        Self {
            scalars: [1.0; 4],
            fade: [1.0; 4],
            interior: 0.0,
            tint_row: 0,
            fading: false,
            alpha: 1.0,
        }
    }
}

impl From<profile::DrawValues> for FedEntity {
    fn from(values: profile::DrawValues) -> Self {
        Self {
            scalars: values.scalars,
            fade: values.fade,
            interior: values.interior,
            tint_row: values.tint_row,
            fading: values.fading,
            alpha: values.alpha,
        }
    }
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
    /// A worker is building it: a draw by it is left out of the frames until it comes.
    Building,
    Ready(u32),
    Refused(Arc<str>),
}

/// A pipeline a worker built, or why it did not, and how long it took.
struct Done {
    key: PassKey,
    made: Result<FedPass, String>,
    took: Duration,
}

/// What a material's meshes of one layout are drawn with in a step.
enum Drawn {
    By(Ready),
    /// The step draws no material of its bucket.
    NotInThisStep,
    /// Its pipeline is being built.
    Waiting,
}

/// The pass the game's rule gives a material in a step, and where its effect and technique stand in the pack.
struct Picked<'p> {
    effect: &'p Effect,
    technique: &'p Technique,
    pass: &'p Pass,
    at: (usize, usize),
}

/// What draws one material's meshes of one layout in one step.
#[derive(Clone)]
struct Ready {
    pass: u32,
    bound: u32,
    reference: u32,
    effect: Arc<str>,
    technique: Arc<str>,
    /// Why its own effect does not draw it, where the game's default effect does in its place.
    stood_in_for: Option<Arc<str>>,
    /// How many rows the palette it is tinted by has, where it binds one.
    palette_rows: Option<u32>,
}

/// A material met in a frame, kept while a mesh holds it, with what draws it for each layout and step it was drawn in, an entity that fades apart from one that is whole.
struct Known {
    material: Arc<FedMaterial>,
    ready: Vec<(Arc<VertexLayout>, (Step, bool), Ready)>,
}

/// One indexed draw of one mesh of one entity in one view.
struct Item {
    key: u64,
    draw: u32,
    pass: u32,
    bound: u32,
    offsets: u32,
    reference: u32,
    /// The batch and the mesh of it this draws every instance of, where it is no draw of the world's own: `bound` is then one of the batches' groups, and `draw` nothing.
    batch: Option<(u32, u32)>,
    instances: u32,
}

/// What a frame of a fed world drew and left out, a mesh of a draw counted once however many entities it draws.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FedReport {
    /// Draws issued in each view of the frame: the camera's into the G-buffer, then each cascade's.
    pub draws: Vec<usize>,
    /// Draws of decals issued over the G-buffer, after its surfaces.
    pub decal_draws: usize,
    /// Meshes drawn by their own effect that are decals: counted in `own` as well.
    pub own_decals: usize,
    /// Draws of what blends issued over the lit frame, the farthest first.
    pub forward_draws: usize,
    /// Meshes drawn by their own effect that blend over the lit frame: counted in `own` as well.
    pub own_forward: usize,
    /// Draws of a map's water issued over the lit frame, with the sea.
    pub water_draws: usize,
    /// Meshes of a map's water drawn by their own effect: counted in `own` as well.
    pub own_water: usize,
    /// Draws of a batch issued in the camera's view, each of every instance of one mesh of one batch, and the instances they drew.
    pub batch_draws: usize,
    pub batch_instances: usize,
    /// Batches not drawn, by the effect of the mesh that is not and the reason.
    pub batches_not_drawn: BTreeMap<(String, String), usize>,
    /// Meshes drawn by their own effect.
    pub own: usize,
    /// Meshes drawn by the game's default effect, fed their own maps, because their own material's pass could not be picked or built: by their effect and the reason.
    pub by_default: BTreeMap<(String, String), usize>,
    /// Meshes not drawn because neither their own material's pass nor the default effect's could be picked or built, by effect and reason.
    pub refused: BTreeMap<(String, String), usize>,
    /// Meshes left out of every step because the frame lacks what cuts them in the game, by effect and reason.
    pub left_out: BTreeMap<(String, String), usize>,
    /// Meshes of a draw bucket no step of the frame draws yet, by effect; and a map's water where the frame lends it nothing to read behind itself.
    pub not_drawn_yet: BTreeMap<String, usize>,
    /// Meshes left out of this frame because the pipeline that draws them is still being built; every mesh of an entity waits with one of its own.
    pub waiting: usize,
    /// Pipelines asked for since the pack was given, and how many of them were built and refused since.
    pub pipelines: FedPipelines,
    pub wrote: Wrote,
}

/// The pipelines a world asked for since its pack was given.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FedPipelines {
    pub asked: usize,
    pub built: usize,
    pub refused: usize,
    /// The time the workers spent building those that came, added up, and the longest of them.
    pub build_time: Duration,
    pub longest: Duration,
    /// From the first ask to the last that came.
    pub waited: Duration,
}

impl FedPipelines {
    /// How many of them a worker is still building: a frame leaves out what one of them draws, and what casts by one casts nothing yet.
    pub fn building(&self) -> usize {
        self.asked - self.built - self.refused
    }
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
    /// The frame's draws in the order they are issued: a row for each view, the camera's surfaces of the G-buffer first and then each cascade's, and after them a row for the decals of the camera's view, one for what blends in it and one for its water.
    items: Vec<Vec<Item>>,
    /// What the frame gives a program beside its material's maps, by the hash of the sampler's name.
    frame: Vec<(u32, wgpu::TextureView)>,
    /// Whether the frame lends a copy of itself for a map's water to read behind itself: without one no water of a map is drawn.
    lends_water: bool,
    offsets: Vec<u32>,
    /// What the items were made for: the world's set and the views.
    made_for: Option<(u64, Vec<View>)>,
    report: FedReport,
    frames: u64,
    /// Where the workers hand back what they built.
    done: (mpsc::Sender<Done>, Mutex<mpsc::Receiver<Done>>),
    /// When the first pipeline was asked for.
    first_ask: Option<Instant>,
    /// The effect that draws a material whose own cannot, where the pack has it.
    default_effect: Option<usize>,
    /// The draws of the frame the game's default effect draws or nothing does, which the overlay marks.
    marked: Vec<u32>,
    /// The wind the frame's trees are bent by, where a host stated one.
    wind: Option<WorldWind>,
    /// The batches a host handed, and the groups made for those the last frame drew.
    batches: Vec<WorldBatch>,
    batch_bounds: Vec<BatchBound>,
    /// What stands where a grass program binds the instances a cull kept: no cull runs, and the program is told so.
    kept: wgpu::Buffer,
}

/// The variables of the engine's buffers a forward program of the Legacy install reads that a frame of a world gives no value, each with what the program reads in its place.
// ⚠ The buffers are those the programs of every material of a map share: the matrices', the clip planes', the two of the engine's scalars, the lights' and the shadow's. Every other variable of one of them that such a program reads is one a frame or a draw writes: `every_variable_a_forward_program_reads_of_the_engine_is_fed_or_listed` holds this list to the pack.
pub const FORWARD_NOT_FED: &[(&str, &str)] = &[
    ("ClipPlanes", "nought: no plane cuts a draw"),
    ("POMFlags", "nought"),
    ("colorize", "nought"),
    ("gCSMShadowParams", "nought"),
    (
        "gGlobalFogIntensity",
        "nought, at which what blends takes the day's fog as what is opaque does",
    ),
    (
        "gLightColourAndCapsuleExtent",
        "nought: no light of a model",
    ),
    ("gLightConeOffset", "nought: no light of a model"),
    ("gLightConeScale", "nought: no light of a model"),
    (
        "gLightDirectionAndFalloffExponent",
        "nought: no light of a model",
    ),
    ("gLightPositionAndInvDistSqr", "nought: no light of a model"),
    ("gNumForwardLights", "its effect's default, no light"),
    (
        "gUseFogRay",
        "its effect's default, off: the fog's rays have no map",
    ),
    ("globalHeightScale", "nought"),
];

/// The sampler a water program reads the copy of the lit frame behind itself by.
pub(crate) const WATER_COPY: &str = "RefractionSampler";

/// Whether a view of the frame, by its number, draws an instance, by its place among those given.
pub(crate) type Takes<'a> = &'a dyn Fn(usize, u32) -> bool;
/// How high the water stands at a place of the world, by its two coordinates across.
pub(crate) type WaterAt<'a> = &'a dyn Fn(f32, f32) -> f32;

/// Where, among what draws a mesh in each step, the G-buffer's pass for an entity that fades is kept.
const FADING: usize = 2;

/// The effect the game draws with where a material has none of its own.
const DEFAULT_EFFECT: &str = "default";

/// The matrix the three rows of an instance stand for.
fn matrix_of(rows: &[[f32; 4]; 3]) -> Mat4 {
    Mat4::from_cols_array_2d(&[rows[0], rows[1], rows[2], [0.0, 0.0, 0.0, 1.0]]).transpose()
}

/// The target and the draw a pass of `step` is built for before what the profile and the pass state.
fn base_of(step: Step) -> (Target, DrawState) {
    match step {
        Step::GBuffer | Step::Decal => (
            Target {
                colour_attachments: Some(GBUFFER_TARGETS),
                ..gbuffer_target()
            },
            DrawState::default(),
        ),
        // Over the lit frame, whose depth what blends reads and never writes, and a map's water writes.
        Step::Forward | Step::Water => (
            Target {
                colour: crate::game_shaders::deferred::HDR_FORMAT,
                colour_attachments: Some(1),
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
                // A caster is held back by how steeply it meets the light, by the slope the game holds its casters back by.
                // ⚠ The constant is the host's: the game's is a share of each cascade's own depth, and the tiles here share one depth.
                depth_bias: wgpu::DepthBiasState {
                    constant: 4,
                    slope_scale: profile::CASCADE_SLOPE_BIAS,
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
            effects,
            passes: Vec::new(),
            built: HashMap::new(),
            known: HashMap::new(),
            bounds: Vec::new(),
            free: Vec::new(),
            items: Vec::new(),
            frame: Vec::new(),
            lends_water: false,
            offsets: Vec::new(),
            made_for: None,
            report: FedReport::default(),
            frames: 0,
            done: {
                let (sender, receiver) = mpsc::channel();
                (sender, Mutex::new(receiver))
            },
            first_ask: None,
            default_effect: (pack.manifest().effects.iter())
                .position(|effect| effect.name.eq_ignore_ascii_case(DEFAULT_EFFECT)),
            marked: Vec::new(),
            wind: None,
            batches: Vec::new(),
            batch_bounds: Vec::new(),
            kept: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fed-batch-kept"),
                size: 16,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
            pack,
        }
    }

    /// Whether a host handed a batch to draw.
    pub(crate) fn has_batches(&self) -> bool {
        !self.batches.is_empty()
    }

    /// The batches the frames to come draw by the game's instanced programs.
    pub(crate) fn set_batches(&mut self, batches: Vec<WorldBatch>) {
        self.batches = batches;
        self.made_for = None;
    }

    /// The wind the trees of the frames to come are bent by; with none a tree's programs read their effect's own values.
    pub(crate) fn set_wind(&mut self, wind: Option<WorldWind>) {
        if self.wind != wind {
            self.wind = wind;
            self.made_for = None;
        }
    }

    /// Give the programs what the frame holds beside a material's maps, each by the hash of its sampler's name: the map of the sun's shadow, the map of what is reflected, and what the water reads. What was bound for the maps given before is bound again.
    pub(crate) fn set_frame_maps(&mut self, frame: Vec<(u32, wgpu::TextureView)>) {
        if frame == self.frame {
            return;
        }
        let copy = or_io::hash::string_hash_str(WATER_COPY);
        self.lends_water = frame.iter().any(|(name, _)| *name == copy);
        self.frame = frame;
        self.known.clear();
        self.bounds.clear();
        self.free.clear();
        self.made_for = None;
    }

    /// The draws of the last frame that the default effect drew in place of their own, or that nothing drew.
    pub(crate) fn marked(&self) -> &[u32] {
        &self.marked
    }

    /// Take what the workers built since the last frame.
    fn take_built(&mut self) {
        let receiver = self.done.1.lock().unwrap_or_else(|e| e.into_inner());
        let came: Vec<Done> = receiver.try_iter().collect();
        drop(receiver);
        let pipelines = &mut self.report.pipelines;
        for done in came {
            pipelines.build_time += done.took;
            pipelines.longest = pipelines.longest.max(done.took);
            pipelines.waited = self
                .first_ask
                .map_or(Duration::ZERO, |asked| asked.elapsed());
            let built = match done.made {
                Ok(pass) => {
                    self.passes.push(pass);
                    pipelines.built += 1;
                    Built::Ready(self.passes.len() as u32 - 1)
                }
                Err(why) => {
                    pipelines.refused += 1;
                    Built::Refused(why.into())
                }
            };
            self.built.insert(done.key, built);
        }
    }

    /// Have a worker build the pass `key` names, technique `technique` of effect `effect` of the pack, for meshes laid out as its layout: a frame never waits for the device's shader compiler.
    fn build(
        &mut self,
        device: &wgpu::Device,
        key: &PassKey,
        (effect, technique): (usize, usize),
        (target, draw): (Target, DrawState),
    ) {
        self.report.pipelines.asked += 1;
        self.first_ask.get_or_insert_with(Instant::now);
        self.built.insert(key.clone(), Built::Building);
        let (device, pack, sender) = (device.clone(), Arc::clone(&self.pack), self.done.0.clone());
        let (key, per_draw) = (key.clone(), self.feed.per_draw().to_vec());
        rayon::spawn(move || {
            let started = Instant::now();
            let build = || {
                let effect = pack.manifest().effects.get(effect);
                let technique = effect.and_then(|effect| effect.techniques.get(technique));
                let pass = technique.and_then(|technique| technique.passes.first());
                let (Some(effect), Some(technique), Some(pass)) = (effect, technique, pass) else {
                    return Err("the pack no longer holds the pass".to_string());
                };
                let asked = Asked {
                    effect,
                    technique,
                    pass,
                };
                // ⚠ An error scope is its thread's own: what the device refuses of this build is caught here and nowhere else.
                let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
                let of = (&target, &draw);
                let made = fed::build(&device, &pack, asked, &key.layout, of, &per_draw);
                match (made, pollster::block_on(scope.pop())) {
                    (Ok(pass), None) => Ok(pass),
                    (Err(error), _) => Err(error.to_string()),
                    (_, Some(error)) => Err(error.to_string().replace('\n', " ")),
                }
            };
            let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(build))
                .unwrap_or_else(|_| Err("the build of the pipeline panicked".to_string()));
            let took = started.elapsed();
            // A world let go before its pipeline came has no use for it.
            let _ = sender.send(Done { key, made, took });
        });
    }

    /// The pack its programs are of.
    pub(crate) fn pack(&self) -> &Arc<GamePack> {
        &self.pack
    }

    pub(crate) fn report(&self) -> &FedReport {
        &self.report
    }

    /// Why `material` is left out of every step of a frame, where the profile leaves it out.
    fn left_out(&self, material: &FedMaterial) -> Option<&'static str> {
        let effect = &self.pack.manifest().effects[*self.effects.get(&material.effect)?];
        let named = or_io::hash::string_hash_str(profile::ALPHA_TEST);
        let stated = material.parameters.iter().find(|(name, _)| *name == named);
        let stated = stated.and_then(|(_, numbers)| numbers.first().copied());
        // What its material does not state is its effect's own.
        let default = effect.defaults.get(profile::ALPHA_TEST);
        let default = default.and_then(|words| words.first().copied().map(f32::from_bits));
        profile::left_out(&effect.name, stated.or(default).unwrap_or(0.0))
    }

    /// The technique and the pass the game's rule gives `material` in `step` by the effect at `effect_at` of the pack, or why there is none; `Ok(None)` where the step draws no material of its bucket.
    fn asked<'p>(
        pack: &'p GamePack,
        effect_at: Option<usize>,
        material: &FedMaterial,
        (step, fading): (Step, bool),
    ) -> Result<Option<Picked<'p>>, String> {
        let Some(effect_at) = effect_at else {
            return Err("the pack has no effect of that name".to_string());
        };
        let effect = &pack.manifest().effects[effect_at];
        let has = |name: &str| effect.techniques.iter().find(|t| t.name == name);
        let facts = MaterialFacts {
            skinned: material.skinned,
            casts_by_a_map: has(profile::cascade_by_a_map(material.skinned)).is_some(),
        };
        let entity = EntityFacts { fading };
        let Some(name) = profile::technique(step, material.bucket, entity, facts) else {
            return Ok(None);
        };
        // What blends takes the first of the forward techniques its effect has, and a map's water the first of the water's.
        let name = match step {
            Step::Forward => {
                let tried = profile::forward_techniques(material.skinned);
                tried.into_iter().find(|name| has(name).is_some())
            }
            Step::Water => {
                let tried = profile::WATER_TECHNIQUES.into_iter();
                tried.into_iter().find(|name| has(name).is_some())
            }
            _ => None,
        }
        .unwrap_or(name);
        let technique_at = effect.techniques.iter().position(|t| t.name == name);
        let technique_at = technique_at.ok_or_else(|| format!("no technique {name}"))?;
        let technique = &effect.techniques[technique_at];
        let pass = (technique.passes.first()).ok_or_else(|| format!("{name} has no pass"))?;
        pair_of(pass).ok_or_else(|| format!("{name} is no vertex and pixel stage"))?;
        Ok(Some(Picked {
            effect,
            technique,
            pass,
            at: (effect_at, technique_at),
        }))
    }

    /// What draws the meshes laid out as `layout` of `material` in `step`: its own effect's pass, or, where that cannot be picked or built, the default effect's fed the material's own maps and parameters; `Err` where neither can.
    fn ready(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        material: &Arc<FedMaterial>,
        layout: &Arc<VertexLayout>,
        step: (Step, bool),
    ) -> Result<Drawn, String> {
        let at = Arc::as_ptr(material) as usize;
        if let Some(known) = self.known.get(&at) {
            let found = (known.ready.iter())
                .find(|(of, in_step, _)| Arc::ptr_eq(of, layout) && *in_step == step);
            if let Some((_, _, ready)) = found {
                return Ok(Drawn::By(ready.clone()));
            }
        }
        let own = self.effects.get(&material.effect).copied();
        // An effect whose programs read what no pass makes yet is not drawn by them.
        let unfed =
            own.and_then(|at| profile::unfed_effect(&self.pack.manifest().effects[at].name));
        let by_its_own = match unfed {
            Some(why) => Err(why.to_string()),
            None => self.ready_by(device, queue, (material, layout), step, own),
        };
        let why = match by_its_own {
            Err(why) => why,
            drawn => return drawn,
        };
        let stood_in = self.default_effect.filter(|default| Some(*default) != own);
        match self.ready_by(device, queue, (material, layout), step, stood_in) {
            Ok(Drawn::By(mut ready)) => {
                ready.stood_in_for = Some(why.as_str().into());
                // Kept as what draws it, so that it is found with its reason.
                let known = self.known.get_mut(&at);
                let kept = known.and_then(|known| {
                    let of = |(of, in_step, _): &&mut (Arc<VertexLayout>, (Step, bool), Ready)| {
                        Arc::ptr_eq(of, layout) && *in_step == step
                    };
                    known.ready.iter_mut().find(of)
                });
                if let Some((_, _, kept)) = kept {
                    kept.stood_in_for = ready.stood_in_for.clone();
                }
                Ok(Drawn::By(ready))
            }
            Ok(Drawn::Waiting) => Ok(Drawn::Waiting),
            Ok(Drawn::NotInThisStep) | Err(_) => Err(why),
        }
    }

    /// What draws the meshes laid out as `layout` of `material` in `step` by the effect at `effect` of the pack: bound now where its pipeline is built, or asked of a worker.
    fn ready_by(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        (material, layout): (&Arc<FedMaterial>, &Arc<VertexLayout>),
        of: (Step, bool),
        effect: Option<usize>,
    ) -> Result<Drawn, String> {
        let at = Arc::as_ptr(material) as usize;
        let pack = Arc::clone(&self.pack);
        let Some(picked) = Self::asked(&pack, effect, material, of)? else {
            return Ok(Drawn::NotInThisStep);
        };
        let step = of.0;
        let (effect, technique, pass) = (picked.effect, picked.technique, picked.pass);
        let (vertex, pixel) = pair_of(pass).ok_or("no pair of stages")?;
        let key = PassKey {
            vertex: vertex.clone(),
            pixel: pixel.cloned(),
            states: pass.states.clone(),
            step,
            layout: (**layout).clone(),
        };
        let (target, draw) = base_of(step);
        let (mut draw, target, reference) =
            stated_over(profile::default_states(step), &pass.states, &draw, &target);
        if step == Step::Forward {
            // ⚠ The pass over the lit frame only reads the depth, whatever a pass of an effect states.
            draw.depth_write = Some(false);
        }
        if !self.built.contains_key(&key) {
            self.build(device, &key, picked.at, (target, draw));
        }
        let pass = match &self.built[&key] {
            Built::Ready(pass) => *pass,
            Built::Building => return Ok(Drawn::Waiting),
            Built::Refused(why) => return Err(why.to_string()),
        };
        let given = Given {
            effect,
            parameters: &material.parameters,
            textures: &material.textures,
            frame: &self.frame,
            buffers: &[],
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
            stood_in_for: None,
            palette_rows: {
                let palette = or_io::hash::string_hash_str(profile::TINT_PALETTE);
                let bound = material.textures.iter().find(|(name, _)| *name == palette);
                bound.map(|(_, view)| view.texture().height())
            },
        };
        let known = self.known.entry(at).or_insert_with(|| Known {
            material: Arc::clone(material),
            ready: Vec::new(),
        });
        (known.ready).push((Arc::clone(layout), of, ready.clone()));
        Ok(Drawn::By(ready))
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

    /// Make the frame's draws: for each view of `views`, the camera's first and then each cascade's, one draw for each mesh of each entity of `draws` the view takes, with what the game sets for it written. `set` counts the sets of the world, `origin` names the entity of each of `given`, `takes` says whether a view draws an entity, `water_at` how high the water stands at a place, and `takes_sphere` whether a view draws what a sphere holds.
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        (draws, given, origin, set): (&[WorldDraw], &[Placed], &[u32], u64),
        entities: &[FedEntity],
        views: Vec<View>,
        (takes, water_at): (Takes<'_>, WaterAt<'_>),
        takes_sphere: &dyn Fn(usize, [f32; 4]) -> bool,
    ) {
        self.take_built();
        if (self.made_for.as_ref()).is_some_and(|(of, seen)| *of == set && *seen == views) {
            return;
        }
        // What the game sets for a draw of the entity an instance is of: whole where the host says nothing of it.
        let entity_of = |placed: u32| {
            let entity = origin.get(placed as usize).copied().unwrap_or(placed);
            entities.get(entity as usize).copied().unwrap_or_default()
        };
        self.frames += 1;
        if self.frames.is_multiple_of(64) {
            self.prune();
        }
        // The decals of the camera's view are a row of their own, after the rows of the views, what blends in it is the row after, and its water the last.
        let (decal_row, forward_row, water_row) = (views.len(), views.len() + 1, views.len() + 2);
        let camera = views.first().map_or(Mat4::IDENTITY, |view| view.view);
        let pipelines = self.report.pipelines;
        self.report = FedReport {
            pipelines,
            ..FedReport::default()
        };
        // What draws each mesh in the step of the camera's view its bucket is drawn in and in a cascade, worked out once a draw, and in the camera's view for an entity that fades where one of its does; the row of that step; and whether the mesh waits for its pipeline of the camera's view.
        let mut of_draw: Vec<[Option<Ready>; 3]> = Vec::with_capacity(draws.len());
        let mut camera_row = vec![0; draws.len()];
        let mut waits = vec![false; draws.len()];
        self.marked.clear();
        for (index, draw) in draws.iter().enumerate() {
            let mut both = [None, None, None];
            let Some(material) = &draw.mesh.fed else {
                of_draw.push(both);
                continue;
            };
            if let Some(why) = self.left_out(material) {
                let key = (self.effect_name(material.effect), why.to_string());
                *self.report.left_out.entry(key).or_default() += 1;
                of_draw.push(both);
                continue;
            }
            // A map's water reads a copy of the frame behind itself: where the frame lends none, it is not drawn.
            let in_camera = (profile::camera_step(material.bucket))
                .filter(|step| *step != Step::Water || self.lends_water);
            camera_row[index] = match in_camera {
                Some(Step::Decal) => decal_row,
                Some(Step::Forward) => forward_row,
                Some(Step::Water) => water_row,
                _ => 0,
            };
            let fades = (draw.instances.clone()).any(|placed| entity_of(placed).fading);
            if let Some(fading) = in_camera.filter(|_| fades).map(|step| (step, true)) {
                match self.ready(device, queue, material, &draw.mesh.layout, fading) {
                    Ok(Drawn::By(ready)) => both[FADING] = Some(ready),
                    Ok(Drawn::Waiting) => waits[index] = true,
                    // ⚠ A material with no technique that clips is drawn whole while its entity fades.
                    Ok(Drawn::NotInThisStep) | Err(_) => {}
                }
            }
            let Some(in_camera) = in_camera else {
                let effect = self.effect_name(material.effect);
                *self.report.not_drawn_yet.entry(effect).or_default() += 1;
                of_draw.push(both);
                continue;
            };
            for (at, step) in [in_camera, Step::Cascade].into_iter().enumerate() {
                if at > 0 && views.len() < 2 {
                    continue;
                }
                let of_camera = at == 0;
                let whole = (step, false);
                match self.ready(device, queue, material, &draw.mesh.layout, whole) {
                    Ok(Drawn::By(ready)) => {
                        match (&ready.stood_in_for, of_camera) {
                            (None, true) => {
                                self.report.own += 1;
                                self.report.own_decals += usize::from(step == Step::Decal);
                                self.report.own_forward += usize::from(step == Step::Forward);
                                self.report.own_water += usize::from(step == Step::Water);
                            }
                            (Some(why), true) => {
                                let key = (self.effect_name(material.effect), why.to_string());
                                *self.report.by_default.entry(key).or_default() += 1;
                                self.marked.push(index as u32);
                            }
                            (_, false) => {}
                        }
                        both[at] = Some(ready);
                    }
                    Ok(Drawn::Waiting) => {
                        if of_camera {
                            waits[index] = true;
                            self.report.waiting += 1;
                        }
                    }
                    // A cascade casts nothing of what the camera's view lays over a surface.
                    Ok(Drawn::NotInThisStep) => {}
                    Err(why) => {
                        if of_camera {
                            let effect = self.effect_name(material.effect);
                            *self.report.refused.entry((effect, why)).or_default() += 1;
                            self.marked.push(index as u32);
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
        self.items.resize_with(views.len() + 3, Vec::new);
        let mut entity_now = None;
        let mut whole = true;
        for (index, (entity, at, placed)) in order.iter().copied().enumerate() {
            let Some(instance) = given.get(placed as usize) else {
                continue;
            };
            if entity_now != Some(entity) {
                self.feed.entity();
                entity_now = Some(entity);
                // ⚠ An entity is drawn whole or not at all: while one of its meshes waits for its pipeline, none of them is drawn.
                let its = order[index..].iter().take_while(|(of, _, _)| *of == entity);
                whole = !its.into_iter().any(|(_, at, _)| waits[*at as usize]);
            }
            if !whole {
                continue;
            }
            let world = matrix_of(&instance.instance.rows);
            let values = entity_of(placed);
            let wind = self.wind.as_ref().map(|wind| {
                let water = water_at(world.w_axis.x, world.w_axis.y);
                tree_wind(wind, &world, water)
            });
            let page = draws[at as usize].mesh.page;
            for view in 0..views.len() {
                let of_step = &of_draw[at as usize];
                // An entity that fades fills the G-buffer by the technique that clips, where its material has one.
                let fading = (view == 0 && values.fading).then_some(&of_step[FADING]);
                let whole = &of_step[usize::from(view > 0)];
                let Some(ready) = fading.and_then(Option::as_ref).or(whole.as_ref()) else {
                    continue;
                };
                let row = match view {
                    0 => camera_row[at as usize],
                    cascade => cascade,
                };
                // What blends is drawn with its alpha and every pixel; the rest whole, with its stipple.
                let (scalars, fade) = match row == forward_row {
                    true => profile::forward_values(values.scalars, values.alpha),
                    false => (values.scalars, values.fade),
                };
                let fed = Entity {
                    scalars,
                    fade,
                    interior: values.interior,
                    tint: match ready.palette_rows {
                        Some(rows) => profile::tint_selector(values.tint_row, rows),
                        None => [0.0; 2],
                    },
                    scale: profile::entity_scale(&world),
                    wind,
                    ..Entity::at(world)
                };
                if !takes(view, placed) {
                    continue;
                }
                let Some((bound, _, _)) = &self.bounds[ready.bound as usize] else {
                    continue;
                };
                let offsets = self.offsets.len() as u32;
                self.feed
                    .offsets(bound, view as u32, &fed, &mut self.offsets);
                let key = match row == forward_row {
                    // The farthest from the camera first, by where the entity stands.
                    true => {
                        let depth = (camera * world).w_axis.z.to_bits();
                        u64::from(match depth >> 31 {
                            0 => depth | 1 << 31,
                            _ => !depth,
                        })
                    }
                    // The pipeline, then the material's groups, then the page's buffers change least.
                    false => {
                        (u64::from(ready.pass) << 44)
                            | (u64::from(ready.bound & 0xff_ffff) << 20)
                            | u64::from(page & 0xf_ffff)
                    }
                };
                self.items[row].push(Item {
                    key,
                    draw: at,
                    pass: ready.pass,
                    bound: ready.bound,
                    offsets,
                    reference: ready.reference,
                    batch: None,
                    instances: 1,
                });
            }
        }
        self.lay_batches(device, queue, views.len(), takes_sphere);
        let (_, wrote) = self.feed.end(device, queue);
        self.bind_again(device, queue);
        for items in &mut self.items {
            items.sort_by_key(|item| item.key);
        }
        let rows = self.items.iter().map(Vec::len);
        self.report.draws = rows.take(views.len()).collect();
        self.report.decal_draws = self.items[decal_row].len();
        self.report.forward_draws = self.items[forward_row].len();
        self.report.water_draws = self.items[water_row].len();
        self.report.wrote = wrote;
        // A frame that left something out for a pipeline is made again when the next is drawn.
        let waiting = self
            .built
            .values()
            .any(|built| matches!(built, Built::Building));
        self.made_for = (!waiting).then_some((set, views));
    }

    /// The groups of the mesh `mesh_at` of the batch `batch_at` for the pass `ready` draws it by: its material's, with the batch's own buffer of instances and what the game sets for a draw of the batch.
    fn bind_batch(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        (batch_at, mesh_at): (usize, usize),
        (pass, drawn_by): (u32, &str),
    ) -> Option<Bound> {
        let batch = self.batches.get(batch_at)?;
        let material = batch.meshes.get(mesh_at)?.fed.as_ref()?;
        let effects = self.pack.manifest().effects.iter();
        let effect = effects.into_iter().find(|e| e.name == drawn_by)?;
        // What the game sets for the batch stands before what its material states of the same name.
        let mut parameters = batch.parameters.clone();
        parameters.extend(material.parameters.iter().cloned());
        let named = or_io::hash::string_hash_str;
        let buffers = [
            (named(grass::RAW_INSTANCES), batch.raw.clone()),
            (named(grass::KEPT_INSTANCES), self.kept.clone()),
        ];
        let given = Given {
            effect,
            parameters: &parameters,
            textures: &material.textures,
            frame: &self.frame,
            buffers: &buffers,
        };
        let pass = self.passes.get(pass as usize)?;
        Some(self.feed.bind(device, queue, pass, &given))
    }

    /// Lay the frame's batches: for each view that takes a batch, one draw of every instance of each of its meshes by the game's instanced program.
    fn lay_batches(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        views: usize,
        takes: &dyn Fn(usize, [f32; 4]) -> bool,
    ) {
        let mut held: HashMap<(u64, u32, u32, usize), BatchBound> = (self.batch_bounds.drain(..))
            .map(|bound| (bound.key, bound))
            .collect();
        for batch_at in 0..self.batches.len() {
            let (id, count, sphere, values) = {
                let batch = &self.batches[batch_at];
                (batch.id, batch.count, batch.sphere, batch.entity)
            };
            if count == 0 {
                continue;
            }
            self.feed.entity();
            for mesh_at in 0..self.batches[batch_at].meshes.len() {
                let mesh = Arc::clone(&self.batches[batch_at].meshes[mesh_at]);
                let Some(material) = &mesh.fed else {
                    continue;
                };
                let Some(in_camera) = profile::camera_step(material.bucket) else {
                    continue;
                };
                for view in 0..views {
                    if !takes(view, sphere) {
                        continue;
                    }
                    let step = match view {
                        0 => (in_camera, values.fading),
                        _ => (Step::Cascade, false),
                    };
                    let of_camera = view == 0;
                    let refuse = |report: &mut FedReport, effect: String, why: String| {
                        if of_camera {
                            *report.batches_not_drawn.entry((effect, why)).or_default() += 1;
                        }
                    };
                    let drawn = match self.ready(device, queue, material, &mesh.layout, step) {
                        // ⚠ A material with no technique that clips is drawn whole while its batch fades.
                        Ok(Drawn::NotInThisStep) if step.1 => {
                            self.ready(device, queue, material, &mesh.layout, (step.0, false))
                        }
                        drawn => drawn,
                    };
                    let ready = match drawn {
                        Ok(Drawn::By(ready)) => ready,
                        Ok(Drawn::Waiting) => {
                            self.report.waiting += usize::from(of_camera);
                            continue;
                        }
                        Ok(Drawn::NotInThisStep) => continue,
                        Err(why) => {
                            let effect = self.effect_name(material.effect);
                            refuse(&mut self.report, effect, why);
                            continue;
                        }
                    };
                    // ⚠ A batch is drawn by a program that reads its instances from the batch's buffer, and by no other: the game's default effect draws one thing a draw.
                    let reads = (self.passes.get(ready.pass as usize))
                        .is_some_and(|pass| pass.binds(grass::RAW_INSTANCES));
                    if !reads || ready.stood_in_for.is_some() {
                        let effect = self.effect_name(material.effect);
                        let why = match &ready.stood_in_for {
                            Some(why) => why.to_string(),
                            None => "its program reads no buffer of instances".to_string(),
                        };
                        refuse(&mut self.report, effect, why);
                        continue;
                    }
                    let key = (
                        id,
                        ready.pass,
                        mesh_at as u32,
                        Arc::as_ptr(material) as usize,
                    );
                    let kept = held
                        .remove(&key)
                        .filter(|kept| !self.feed.is_stale(&kept.bound));
                    let slot = match self.batch_bounds.iter().position(|b| b.key == key) {
                        Some(slot) => slot,
                        None => {
                            let made = match kept {
                                Some(kept) => Some(kept),
                                None => {
                                    let of = (batch_at, mesh_at);
                                    let by = (ready.pass, &*ready.effect);
                                    (self.bind_batch(device, queue, of, by)).map(|bound| {
                                        BatchBound {
                                            key,
                                            bound,
                                            effect: ready.effect.clone(),
                                            technique: ready.technique.clone(),
                                        }
                                    })
                                }
                            };
                            let Some(made) = made else {
                                continue;
                            };
                            self.batch_bounds.push(made);
                            self.batch_bounds.len() - 1
                        }
                    };
                    let fed = Entity {
                        scalars: values.scalars,
                        fade: values.fade,
                        ..Entity::at(Mat4::IDENTITY)
                    };
                    let offsets = self.offsets.len() as u32;
                    let bound = &self.batch_bounds[slot].bound;
                    self.feed
                        .offsets(bound, view as u32, &fed, &mut self.offsets);
                    self.items[view].push(Item {
                        // After the draws of the world's own by the same pipeline.
                        key: (u64::from(ready.pass) << 44) | (0xff_ffff << 20) | batch_at as u64,
                        draw: 0,
                        pass: ready.pass,
                        bound: slot as u32,
                        offsets,
                        reference: ready.reference,
                        batch: Some((batch_at as u32, mesh_at as u32)),
                        instances: count,
                    });
                    if of_camera {
                        self.report.batch_draws += 1;
                        self.report.batch_instances += count as usize;
                    }
                }
            }
        }
    }

    fn effect_name(&self, hash: u32) -> String {
        match self.effects.get(&hash) {
            Some(at) => self.pack.manifest().effects[*at].name.clone(),
            None => format!("{hash:#010x}"),
        }
    }

    /// Make each group again that binds an arena made again since.
    fn bind_again(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        for slot in 0..self.batch_bounds.len() {
            if !self.feed.is_stale(&self.batch_bounds[slot].bound) {
                continue;
            }
            let (id, pass, mesh_at, _) = self.batch_bounds[slot].key;
            let effect = self.batch_bounds[slot].effect.clone();
            let Some(batch_at) = self.batches.iter().position(|batch| batch.id == id) else {
                continue;
            };
            let of = (batch_at, mesh_at as usize);
            if let Some(bound) = self.bind_batch(device, queue, of, (pass, &effect)) {
                self.batch_bounds[slot].bound = bound;
            }
        }
        for (slot, held) in self.bounds.iter_mut().enumerate() {
            let Some((bound, pass, at)) = held else {
                continue;
            };
            if !self.feed.is_stale(bound) {
                continue;
            }
            let Some(known) = self.known.get(at) else {
                continue;
            };
            // By the effect that draws it, which is the default where its own cannot.
            let drawn_by = known.ready.iter().find(|(_, _, r)| r.bound == slot as u32);
            let named = drawn_by.map(|(_, _, ready)| &*ready.effect);
            let effects = self.pack.manifest().effects.iter();
            let Some(effect) = effects.clone().find(|e| Some(e.name.as_str()) == named) else {
                continue;
            };
            let given = Given {
                effect,
                parameters: &known.material.parameters,
                textures: &known.material.textures,
                frame: &self.frame,
                buffers: &[],
            };
            *bound = (self.feed).bind(device, queue, &self.passes[*pass as usize], &given);
        }
    }

    /// Issue the decals of the camera's view into `pass`, which holds the G-buffer its surfaces filled.
    pub(crate) fn record_decals(&self, pass: &mut wgpu::RenderPass<'_>, draws: &[WorldDraw]) {
        // The decals' row is the one after the views'.
        if let Some(row) = self.items.len().checked_sub(3) {
            self.record(pass, row, draws);
        }
    }

    /// Issue what blends in the camera's view into `pass`, which holds the lit frame, the farthest first.
    pub(crate) fn record_forward(&self, pass: &mut wgpu::RenderPass<'_>, draws: &[WorldDraw]) {
        if let Some(row) = self.items.len().checked_sub(2) {
            self.record(pass, row, draws);
        }
    }

    /// Issue the water of the maps in the camera's view into `pass`, which holds the lit frame and its depth.
    pub(crate) fn record_water(&self, pass: &mut wgpu::RenderPass<'_>, draws: &[WorldDraw]) {
        if let Some(row) = self.items.len().checked_sub(1) {
            self.record(pass, row, draws);
        }
    }

    /// Whether the frame draws any water of a map.
    pub(crate) fn draws_water(&self) -> bool {
        self.items.last().is_some_and(|row| !row.is_empty())
    }

    /// Issue the draws of the row `row` of the frame into `pass`: the camera's surfaces of the G-buffer, then a row for each cascade.
    pub(crate) fn record(&self, pass: &mut wgpu::RenderPass<'_>, row: usize, draws: &[WorldDraw]) {
        let Some(items) = self.items.get(row) else {
            return;
        };
        let (mut pipeline, mut vertices, mut indices) = (u32::MAX, None, None);
        for item in items {
            let Some(fed) = self.passes.get(item.pass as usize) else {
                continue;
            };
            let of_a_batch = item.batch.and_then(|(batch, mesh)| {
                let bound = self.batch_bounds.get(item.bound as usize)?;
                let mesh = self
                    .batches
                    .get(batch as usize)?
                    .meshes
                    .get(mesh as usize)?;
                Some((&bound.bound, &**mesh, Some(bound)))
            });
            let of_the_world = || {
                let (bound, _, _) = self.bounds.get(item.bound as usize)?.as_ref()?;
                let mesh = draws.get(item.draw as usize).map(|draw| &*draw.mesh)?;
                Some((bound, mesh, None))
            };
            let found = match item.batch {
                Some(_) => of_a_batch,
                None => of_the_world(),
            };
            let Some((bound, mesh, batch)) = found else {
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
            if let Some(batch) = batch.filter(|_| crate::recorder::on()) {
                crate::recorder::draw(&batch.effect, &batch.technique, item.instances);
            } else if let Some(material) = mesh.fed.as_ref().filter(|_| crate::recorder::on()) {
                if let Some((_, _, ready)) = (self.known.get(&(Arc::as_ptr(material) as usize)))
                    .and_then(|known| known.ready.iter().find(|(_, _, r)| r.bound == item.bound))
                {
                    crate::recorder::draw(&ready.effect, &ready.technique, 1);
                }
            }
            pass.draw_indexed(
                mesh.first_index..mesh.first_index + mesh.index_count,
                mesh.base_vertex,
                0..item.instances,
            );
        }
    }
}
