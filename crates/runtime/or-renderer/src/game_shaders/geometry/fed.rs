//! An entity drawn as the game draws it: one indexed draw by the game's ordinary technique, each constant buffer its pass binds filled as the game fills it, and the buffers the game sets for a draw written for that draw and bound at their offsets.
//!
//! ⚠ No module is altered for it: a program reads its world matrix where the game's does, in the buffer the game sets before each draw, so a copy of that buffer is written for each entity in each view.
//!
//! ⚠ Only the buffers written for a draw are bound at an offset a draw sets, since a device's layout takes a few such bindings (8 unless it is asked for more) and a pair of programs binds more constant buffers than that. The others lie at an offset their group is made with.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use glam::Mat4;
use or_io::gta5::shaders::spirv_pack::{ConstantBuffer, Effect, Pass, Program, Technique};
use or_world::model::VertexLayout;
use or_world_gta5::wind::{self, TreeWind};
use wgpu::util::DeviceExt as _;

use crate::game_shaders::bindings::{requirements, Requirement, Resource};
use crate::game_shaders::constants::Filler;
use crate::game_shaders::engine::{columns, names, posed_bones, EngineConstants};
use crate::game_shaders::link::match_interpolation;
use crate::game_shaders::mesh::scene::declared_states;
use crate::game_shaders::mesh::{is_palette, missing, MeshError};
use crate::game_shaders::pack::{GamePack, PackError};
use crate::game_shaders::pipeline::{
    build_pass_pipeline, entry_of, DrawState, PassPipeline, PipelineDesc, PipelineError, Target,
};
use crate::game_shaders::quad::pair_of;
use crate::game_shaders::samplers::{comparing, point, smooth};
use crate::game_shaders::stand_in::{bind_resources_with, declared_sampler, Provided};
use crate::game_shaders::store::{inputs_of, matched, Matched};

pub mod arena;

use arena::Arena;

/// How often a constant buffer is written, by the most frequent thing written to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Class {
    /// When its material is made: the effect's defaults and the material's parameters alone.
    Still,
    /// Once a frame: it holds a value of the engine's.
    PerFrame,
    /// For each draw: it holds a variable the game sets for a draw, and for each view of the frame where one of them is a product with the view.
    PerDraw { of_view: bool },
}

/// A variable a title's profile says its game sets for a draw, and whether it holds a product with the view.
pub type PerDraw = (&'static str, bool);

/// The variables a frame gives every batch of grass a value for: the clock its blades move by, and how far the wind leans them.
pub const OF_THE_GRASS: [&str; 2] = [
    or_world_gta5::grass::FADE_AND_TIMER,
    or_world_gta5::grass::WIND_BENDING,
];

/// Every variable a frame gives a value: the engine's, what the cascades of the sun's shadow give a program that reads their map, what the screen and the map of what is reflected give one that reads them, and what the grass moves by.
pub fn frame_names() -> &'static std::collections::BTreeSet<&'static str> {
    static NAMES: std::sync::OnceLock<std::collections::BTreeSet<&'static str>> =
        std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        let engine = names().iter().copied();
        let of_the_frame = engine.chain(crate::game_shaders::shadow::RECEIVED);
        let of_the_screen = of_the_frame.chain(crate::game_shaders::deferred::OF_THE_SCREEN);
        of_the_screen.chain(OF_THE_GRASS).collect()
    })
}

/// The class of a constant buffer laid out as `layout`, where the game sets the variables `per_draw` for a draw.
pub fn class_of(layout: &ConstantBuffer, per_draw: &[PerDraw]) -> Class {
    let set = |name: &str| per_draw.iter().find(|(set, _)| *set == name);
    let mut of_view = None;
    for (_, view) in layout.variables.iter().filter_map(|v| set(&v.name)) {
        of_view = Some(of_view.unwrap_or(false) || *view);
    }
    let of_the_engine =
        |v: &or_io::gta5::shaders::spirv_pack::Variable| frame_names().contains(v.name.as_str());
    match of_view {
        Some(of_view) => Class::PerDraw { of_view },
        None if layout.variables.iter().any(of_the_engine) => Class::PerFrame,
        None => Class::Still,
    }
}

/// One constant buffer a pass binds.
#[derive(Debug, Clone)]
pub struct Constant {
    pub group: u32,
    pub binding: u32,
    /// The bytes the program's own module declares, which is what is bound: no more than the game's layout of the buffer, and often less.
    pub size: u64,
    pub name: String,
    /// The game's layout of the buffer of that name; `None` where the pack names none, and the buffer is nought.
    pub layout: Option<ConstantBuffer>,
    pub class: Class,
}

/// A pass of the pack built to draw meshes of one file layout, with what each of its constant buffers is.
pub struct FedPass {
    pub built: PassPipeline,
    pub effect: Arc<str>,
    pub technique: Arc<str>,
    pub constants: Vec<Constant>,
    /// What each binding of a texture or a sampler is called.
    names: BTreeMap<(u32, u32), String>,
    /// How the pipeline reads a mesh's own bytes, and what feeds the inputs the file has none for.
    pub matched: Matched,
    pub defaults: Option<wgpu::Buffer>,
}

impl FedPass {
    /// Whether one of its programs binds something named `name`.
    pub fn binds(&self, name: &str) -> bool {
        self.names.values().any(|bound| bound == name)
    }
}

/// The pass asked of a pack: the effect, its technique, and which of the technique's passes.
#[derive(Clone, Copy)]
pub struct Asked<'a> {
    pub effect: &'a Effect,
    pub technique: &'a Technique,
    pub pass: &'a Pass,
}

/// Build the pass `asked` of `pack` for meshes laid out as `layout`, drawn into `target` as `draw` says, each constant buffer that holds a variable of `per_draw` bound at an offset a draw sets.
pub fn build(
    device: &wgpu::Device,
    pack: &GamePack,
    asked: Asked<'_>,
    layout: &VertexLayout,
    (target, draw): (&Target, &DrawState),
    per_draw: &[PerDraw],
) -> Result<FedPass, MeshError> {
    let pack_error = |e: PackError| MeshError::Pack(e.to_string());
    let pipeline_error = |e: PipelineError| MeshError::Pipeline(e.to_string());
    let manifest = pack.manifest();
    let no_pass = || MeshError::NoPass(asked.effect.name.clone());
    let (vertex_key, pixel_key) = pair_of(asked.pass).ok_or_else(no_pass)?;
    let vertex_module = pack.module(vertex_key).map_err(pack_error)?;
    let mut vertex = vertex_module.clone();
    let pixel = (pixel_key.map(|key| pack.module(key)).transpose()).map_err(pack_error)?;
    if let Some(pixel) = &pixel {
        match_interpolation(&mut vertex, pixel);
    }
    let programs: Vec<&Program> = [Some(vertex_key), pixel_key]
        .into_iter()
        .flatten()
        .filter_map(|key| manifest.programs.get(key))
        .collect();
    let mut names: BTreeMap<(u32, u32), String> = BTreeMap::new();
    let mut layouts: BTreeMap<&str, &ConstantBuffer> = BTreeMap::new();
    for program in &programs {
        for binding in &program.reflection.bindings {
            names.insert((binding.set, binding.binding), binding.name.clone());
        }
        for layout in manifest.constant_buffers_of(program) {
            layouts.insert(&layout.name, layout);
        }
    }
    let mut constants: Vec<Constant> = Vec::new();
    for module in [Some(&vertex), pixel.as_ref()].into_iter().flatten() {
        let required = requirements(module).map_err(|e| pipeline_error(e.into()))?;
        for requirement in required {
            let Resource::Uniform { size } = requirement.resource else {
                continue;
            };
            let at = (requirement.group, requirement.binding);
            if constants.iter().any(|c| (c.group, c.binding) == at) {
                continue;
            }
            let name = names.get(&at).cloned().unwrap_or_default();
            let layout = layouts.get(name.as_str()).copied();
            constants.push(Constant {
                group: at.0,
                binding: at.1,
                size,
                class: layout.map_or(Class::Still, |layout| class_of(layout, per_draw)),
                layout: layout.cloned(),
                name,
            });
        }
    }
    constants.sort_by_key(|c| (c.group, c.binding));
    let signature = (manifest.programs.get(vertex_key))
        .map(|program| program.reflection.inputs.as_slice())
        .unwrap_or_default();
    let entry = entry_of(&vertex_module, naga::ShaderStage::Vertex).map_err(pipeline_error)?;
    let inputs = inputs_of(&vertex_module, entry, signature).map_err(pipeline_error)?;
    let fed = matched(layout, &inputs);
    let dynamic = constants.iter().filter_map(|c| match c.class {
        Class::PerDraw { .. } => Some((c.group, c.binding)),
        _ => None,
    });
    let draw = DrawState {
        depth_tested: true,
        dynamic_uniforms: dynamic.collect(),
        ..draw.clone()
    };
    let built = build_pass_pipeline(
        device,
        &vertex,
        pixel.as_ref(),
        &PipelineDesc {
            target: *target,
            draw,
            fed: Some(&fed),
        },
    )
    .map_err(pipeline_error)?;
    let defaults = (!fed.default_bytes.is_empty()).then(|| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fed-defaults"),
            contents: &fed.default_bytes,
            usage: wgpu::BufferUsages::VERTEX,
        })
    });
    Ok(FedPass {
        built,
        effect: asked.effect.name.as_str().into(),
        technique: asked.technique.name.as_str().into(),
        constants,
        names,
        matched: fed,
        defaults,
    })
}

/// What a material gives the programs that draw it: its effect, its parameters and its maps, each by the hash of the name the effect gives it.
#[derive(Clone, Copy)]
pub struct Given<'a> {
    pub effect: &'a Effect,
    pub parameters: &'a [(u32, Vec<f32>)],
    pub textures: &'a [(u32, wgpu::TextureView)],
    /// What the frame gives a program beside its material's maps, by the hash of the sampler's name: the map of the sun's shadow, the map of what is reflected.
    pub frame: &'a [(u32, wgpu::TextureView)],
    /// The buffers of records a program reads, each by the hash of its name: the instances of a batch.
    pub buffers: &'a [(u32, wgpu::Buffer)],
}

/// One view of a frame: the camera's, or a cascade's.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub view: Mat4,
    pub projection: Mat4,
    /// The engine's values of the frame as this view has them.
    pub values: BTreeMap<&'static str, Vec<f32>>,
}

impl View {
    pub fn of(engine: &EngineConstants) -> Self {
        Self {
            view: engine.view,
            projection: engine.projection,
            values: engine.values(),
        }
    }
}

/// What the game sets for a draw of one entity.
#[derive(Debug, Clone, Copy)]
pub struct Entity<'a> {
    pub world: Mat4,
    /// `globalScalars`: the entity's alpha, its artificial and natural ambient scales, and its emissive scale.
    pub scalars: [f32; 4],
    /// `globalFade`: how much of each pixel of a square of two by two it keeps.
    pub fade: [f32; 4],
    /// The third number of `globalScalars2`: one where it stands in an interior.
    pub interior: f32,
    /// `tintPaletteSelector`: the row of its material's palette it is tinted by.
    pub tint: [f32; 2],
    /// `_globalEntityScale`: its scale across and up, and one over each.
    pub scale: [f32; 4],
    /// The skin matrices of its pose in the order its mesh's vertices name them; at rest where there is none.
    pub bones: Option<&'a [Mat4]>,
    /// The wind a tree's programs bend it by; none where the frame states no wind, and what a draw then reads is its effect's own.
    pub wind: Option<TreeWind>,
}

impl Entity<'_> {
    /// An entity at `world` that is whole, out of doors, untinted and unscaled: what one drawable alone is drawn as.
    pub fn at(world: Mat4) -> Self {
        Self {
            world,
            scalars: [1.0; 4],
            fade: [1.0; 4],
            interior: 0.0,
            tint: [0.0; 2],
            scale: [1.0; 4],
            bones: None,
            wind: None,
        }
    }
}

/// What a draw writes over a variable of a buffer filled for the frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Written {
    World,
    WorldView,
    WorldViewProj,
    Scalars,
    Fade,
    /// The third number of the variable alone: the others are the frame's.
    Interior,
    Tint,
    Scale,
    Bones,
    WindVectors,
    WindSoftClamp,
    UnderWater,
    /// The fourth number of the variable alone: the others are where the player stands.
    Phase,
}

fn written(name: &str) -> Option<Written> {
    Some(match name {
        "gWorld" | "matWheelWorld" => Written::World,
        "gWorldView" => Written::WorldView,
        "gWorldViewProj" | "matWheelWorldViewProj" => Written::WorldViewProj,
        "globalScalars" => Written::Scalars,
        "globalFade" => Written::Fade,
        "globalScalars2" => Written::Interior,
        "tintPaletteSelector" => Written::Tint,
        "_globalEntityScale" => Written::Scale,
        "gBoneMtx" => Written::Bones,
        wind::WIND_VECTOR => Written::WindVectors,
        wind::WIND_SPEED_SOFT_CLAMP => Written::WindSoftClamp,
        wind::UNDER_WATER_TRANSITION => Written::UnderWater,
        wind::PHASE_SHIFT => Written::Phase,
        _ => return None,
    })
}

/// Each variable of `layout` a draw writes over, where the game sets the variables `per_draw` for a draw: what, its offset and its room in words.
fn draw_writes(layout: &ConstantBuffer, per_draw: &[PerDraw]) -> Vec<(Written, usize, usize)> {
    let set = |name: &str| per_draw.iter().any(|(set, _)| *set == name);
    let variables = layout.variables.iter().filter(|v| set(&v.name));
    variables
        .filter_map(|v| Some((written(&v.name)?, v.offset as usize, (v.size / 4) as usize)))
        .collect()
}

/// Write what the game sets for a draw of `entity` in the view `seen` over `run`, a buffer filled for the frame, at each of `writes`.
fn write_entity(
    run: &mut [u8],
    writes: &[(Written, usize, usize)],
    entity: &Entity<'_>,
    seen: &View,
) {
    for (what, at, room) in writes {
        let matrix = |m: Mat4, run: &mut [u8]| {
            if *room >= 16 {
                put(run, *at, &columns(m));
            }
        };
        match what {
            Written::World => matrix(entity.world, run),
            Written::WorldView => matrix(seen.view * entity.world, run),
            Written::WorldViewProj => matrix(seen.projection * seen.view * entity.world, run),
            Written::Scalars => put(run, *at, &entity.scalars[..(*room).min(4)]),
            Written::Fade => put(run, *at, &entity.fade[..(*room).min(4)]),
            // The timer, the balance of day and night and the rim's scale beside it are the frame's.
            Written::Interior if *room >= 3 => put(run, *at + 8, &[entity.interior]),
            Written::Interior => {}
            Written::Tint => put(run, *at, &entity.tint[..(*room).min(2)]),
            Written::Scale => put(run, *at, &entity.scale[..(*room).min(4)]),
            Written::Bones => {
                if let Some(bones) = entity.bones {
                    let posed = posed_bones(bones);
                    put(run, *at, &posed[..posed.len().min(*room)]);
                }
            }
            Written::WindVectors => {
                if let Some(wind) = &entity.wind {
                    let vectors = wind.vectors.as_flattened();
                    put(run, *at, &vectors[..vectors.len().min(*room)]);
                }
            }
            Written::WindSoftClamp => {
                if let Some(wind) = &entity.wind {
                    put(run, *at, &wind.soft_clamp[..(*room).min(4)]);
                }
            }
            Written::UnderWater => {
                if let Some(wind) = &entity.wind {
                    put(run, *at, &wind.under_water[..(*room).min(4)]);
                }
            }
            Written::Phase => {
                if let Some(wind) = entity.wind.filter(|_| *room >= 4) {
                    put(run, *at + 12, &[wind.phase]);
                }
            }
        }
    }
}

/// A constant buffer as one material's pass holds it before a frame's and a draw's values.
struct Template {
    class: Class,
    /// The bytes bound.
    size: usize,
    /// The effect's defaults with the material's parameters over them.
    base: Vec<u8>,
    /// Each variable the engine gives a value: its name, its offset and its room in words.
    of_the_engine: Vec<(&'static str, usize, usize)>,
    /// Each variable a draw writes over: what, its offset and its room in words.
    of_the_draw: Vec<(Written, usize, usize)>,
    /// Where it lies in its arena, for one that is not written for a draw.
    at: u32,
    /// The frame a draw last bound it in.
    touched: u64,
}

impl Template {
    /// `base` with the values of `view` over it.
    fn filled(&self, view: &View) -> Vec<u8> {
        let mut bytes = self.base.clone();
        for (name, offset, room) in &self.of_the_engine {
            // ⚠ A value longer than its variable is left out whole, as [`super::constants::Uniform`] leaves it.
            let Some(numbers) = view.values.get(name).filter(|n| n.len() <= *room) else {
                continue;
            };
            put(&mut bytes, *offset, numbers);
        }
        bytes
    }
}

/// Write `numbers` into `bytes` from `offset`, as far as they fit.
fn put(bytes: &mut [u8], offset: usize, numbers: &[f32]) {
    for (i, number) in numbers.iter().enumerate() {
        let place = offset + 4 * i;
        if let Some(slot) = bytes.get_mut(place..place + 4) {
            slot.copy_from_slice(&number.to_le_bytes());
        }
    }
}

/// The groups of one material for one pass, made once: only the offsets of the buffers written for a draw change between draws.
pub struct Bound {
    /// Each group, with the template of each of its buffers bound at an offset a draw sets, in the order of their bindings.
    groups: Vec<(u32, wgpu::BindGroup, Vec<u32>)>,
    /// The templates written once a frame.
    frames: Vec<u32>,
    generations: [u64; 3],
}

impl Bound {
    /// How many offsets a draw sets.
    pub fn offsets(&self) -> usize {
        self.groups.iter().map(|(_, _, set)| set.len()).sum()
    }
}

/// What a frame wrote.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Wrote {
    /// The bytes of the buffers written for a draw, their alignment counted.
    pub draw_bytes: usize,
    /// How many copies of a buffer were written for a draw.
    pub copies: usize,
}

/// The three arenas every constant buffer of the fed passes lies in, and what fills them.
pub struct Feed {
    per_draw: Vec<PerDraw>,
    /// Written when a material is made.
    still: Arena,
    /// Written once a frame, for each material a draw of the frame binds.
    frame: Arena,
    /// Written anew every frame: a copy for each entity, and for each view where the buffer holds a product with it.
    draw: Arena,
    stills: HashMap<Vec<u8>, u32>,
    templates: Vec<Template>,
    template_of: HashMap<(String, usize, Vec<u8>), u32>,
    views: Vec<View>,
    /// A template filled for a view of this frame.
    filled: HashMap<(u32, u32), Vec<u8>>,
    /// Where each buffer written for the entity in hand lies, by its template, its view, and what of the entity's own differs between two of its draws: the row of a palette, and the alpha and the stipple of the step it is drawn in.
    of_entity: Vec<(u32, u32, [u32; 4], u32)>,
    frames: u64,
    copies: usize,
}

/// The first sizes of the arenas, which grow as a frame asks.
const STILL: u64 = 1 << 20;
const FRAME: u64 = 1 << 20;
const DRAW: u64 = 1 << 22;

impl Feed {
    /// The arenas on `device`, for a title whose game sets the variables `per_draw` for a draw.
    pub fn new(device: &wgpu::Device, per_draw: &[PerDraw]) -> Self {
        Self::sized(device, per_draw, [STILL, FRAME, DRAW])
    }

    /// [`Self::new`] with arenas of `sizes` bytes at first: what is written when a material is made, once a frame, and for a draw.
    pub fn sized(device: &wgpu::Device, per_draw: &[PerDraw], sizes: [u64; 3]) -> Self {
        Self {
            per_draw: per_draw.to_vec(),
            still: Arena::new(device, "fed-still", sizes[0]),
            frame: Arena::new(device, "fed-frame", sizes[1]),
            draw: Arena::new(device, "fed-draw", sizes[2]),
            stills: HashMap::new(),
            templates: Vec::new(),
            template_of: HashMap::new(),
            views: Vec::new(),
            filled: HashMap::new(),
            of_entity: Vec::new(),
            frames: 0,
            copies: 0,
        }
    }

    pub fn per_draw(&self) -> &[PerDraw] {
        &self.per_draw
    }

    fn generations(&self) -> [u64; 3] {
        [
            self.still.generation(),
            self.frame.generation(),
            self.draw.generation(),
        ]
    }

    /// Whether an arena `bound` binds was made again since, so that `bound` is to be made again.
    pub fn is_stale(&self, bound: &Bound) -> bool {
        bound.generations != self.generations()
    }

    /// What `constant` holds for `given` before a frame's values: the effect's defaults, and the material's parameters over them.
    fn base(constant: &Constant, given: &Given<'_>) -> Vec<u8> {
        let size = constant.size as usize;
        let Some(layout) = &constant.layout else {
            return vec![0; size];
        };
        let mut filler = Filler::new(layout);
        for variable in &layout.variables {
            let room = (variable.size / 4) as usize;
            if let Some(words) = given.effect.defaults.get(&variable.name) {
                let _ = filler.set_words(&variable.name, &words[..words.len().min(room)]);
            }
        }
        for variable in &layout.variables {
            let named = or_io::hash::string_hash_str(&variable.name);
            let room = (variable.size / 4) as usize;
            if let Some((_, numbers)) = given.parameters.iter().find(|(name, _)| *name == named) {
                let _ = filler.set(&variable.name, &numbers[..numbers.len().min(room)]);
            }
        }
        let mut bytes = filler.bytes();
        bytes.resize(size, 0);
        bytes
    }

    fn template(&mut self, constant: &Constant, base: Vec<u8>) -> u32 {
        let key = (constant.name.clone(), constant.size as usize, base);
        if let Some(found) = self.template_of.get(&key) {
            return *found;
        }
        let size = constant.size as usize;
        let variables = constant.layout.iter().flat_map(|layout| &layout.variables);
        let mut of_the_engine = Vec::new();
        for variable in variables {
            let (offset, room) = (variable.offset as usize, (variable.size / 4) as usize);
            if let Some(name) = frame_names().get(variable.name.as_str()) {
                of_the_engine.push((*name, offset, room));
            }
        }
        let of_the_draw = (constant.layout.as_ref())
            .map_or_else(Vec::new, |layout| draw_writes(layout, &self.per_draw));
        let at = match constant.class {
            Class::PerFrame => self.frame.push(&key.2, size),
            _ => 0,
        };
        let id = self.templates.len() as u32;
        self.templates.push(Template {
            class: constant.class,
            size,
            base: key.2.clone(),
            of_the_engine,
            of_the_draw,
            at,
            touched: 0,
        });
        self.template_of.insert(key, id);
        id
    }

    /// The groups of `pass` for the material `given`: every map by its sampler's name, and every constant buffer where its class lays it.
    pub fn bind(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pass: &FedPass,
        given: &Given<'_>,
    ) -> Bound {
        let mut ranges: BTreeMap<(u32, u32), (usize, u64)> = BTreeMap::new();
        let mut dynamic: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        let mut frames = Vec::new();
        for constant in &pass.constants {
            let base = Self::base(constant, given);
            let at = (constant.group, constant.binding);
            match constant.class {
                Class::Still => {
                    let offset = match self.stills.get(&base) {
                        Some(offset) => *offset,
                        None => {
                            let offset = self.still.push(&base, base.len());
                            self.stills.insert(base, offset);
                            offset
                        }
                    };
                    ranges.insert(at, (0, u64::from(offset)));
                }
                Class::PerFrame => {
                    let template = self.template(constant, base);
                    frames.push(template);
                    ranges.insert(at, (1, u64::from(self.templates[template as usize].at)));
                }
                Class::PerDraw { .. } => {
                    let template = self.template(constant, base);
                    dynamic.entry(constant.group).or_default().push(template);
                    ranges.insert(at, (2, 0));
                }
            }
        }
        // ⚠ A run laid in just now is bound before it is sent: the buffer holds it already, and a group made for the buffer before it is made again.
        self.still.reserve(device);
        self.frame.reserve(device);
        let arenas = [
            self.still.buffer().clone(),
            self.frame.buffer().clone(),
            self.draw.buffer().clone(),
        ];
        let effect = &given.effect.name;
        let mut provide = |requirement: &Requirement| -> Option<Provided> {
            let at = (requirement.group, requirement.binding);
            match &requirement.resource {
                Resource::Uniform { size } => {
                    let (arena, offset) = *ranges.get(&at)?;
                    Some(Provided::Range {
                        buffer: arenas[arena].clone(),
                        offset,
                        size: *size,
                    })
                }
                Resource::Texture { .. } => {
                    let name = pass.names.get(&at)?;
                    let named = or_io::hash::string_hash_str(name);
                    // Its material's own first, then the frame's.
                    let mut held = given.textures.iter().chain(given.frame);
                    let found = held.find(|(sampler, _)| *sampler == named);
                    Some(match found {
                        Some((_, view)) => Provided::View(view.clone()),
                        None => missing(name),
                    })
                }
                Resource::Sampler { comparison: false } => {
                    let name = pass.names.get(&at)?;
                    match declared_states(effect, name) {
                        Some(states) => Some(Provided::Sampler(
                            device.create_sampler(&declared_sampler(&states)),
                        )),
                        None if is_palette(name) => Some(Provided::Sampler(point(device))),
                        // A map of the frame's is read smoothly where its effect states nothing of it.
                        None => {
                            let named = or_io::hash::string_hash_str(name);
                            let of_the_frame = given.frame.iter().any(|(held, _)| *held == named);
                            of_the_frame.then(|| Provided::Sampler(smooth(device)))
                        }
                    }
                }
                // What compares reads the map of the sun's shadow.
                Resource::Sampler { comparison: true } => {
                    Some(Provided::Sampler(comparing(device)))
                }
                Resource::Storage { .. } => {
                    let named = or_io::hash::string_hash_str(pass.names.get(&at)?);
                    let held = given.buffers.iter().find(|(name, _)| *name == named);
                    held.map(|(_, buffer)| Provided::Buffer(buffer.clone()))
                }
                _ => None,
            }
        };
        let bound = bind_resources_with(device, queue, &pass.built, &mut provide);
        let groups = bound.groups.into_iter();
        Bound {
            groups: groups
                .map(|(group, made)| (group, made, dynamic.remove(&group).unwrap_or_default()))
                .collect(),
            frames,
            generations: self.generations(),
        }
    }

    /// Begin a frame of `views`, the camera's first: every buffer written for a draw is written anew.
    pub fn begin(&mut self, views: Vec<View>) {
        self.frames += 1;
        self.views = views;
        self.filled.clear();
        self.of_entity.clear();
        self.draw.clear();
        self.copies = 0;
    }

    /// Begin the draws of another entity: the buffers written for the last are not this one's.
    pub fn entity(&mut self) {
        self.of_entity.clear();
    }

    /// Write what a draw of `entity` by `bound` reads in the view `view` of the frame, where the entity in hand has not written it, and add to `out` the offset of each buffer the draw sets one for, group by group.
    pub fn offsets(&mut self, bound: &Bound, view: u32, entity: &Entity<'_>, out: &mut Vec<u32>) {
        for frame in &bound.frames {
            self.templates[*frame as usize].touched = self.frames;
        }
        for template in bound.groups.iter().flat_map(|(_, _, set)| set) {
            let made = &self.templates[*template as usize];
            let of = match made.class {
                Class::PerDraw { of_view: true } => view,
                _ => 0,
            };
            // ⚠ Two materials of one entity may be tinted by palettes of two heights: a buffer that holds the row is the entity's for that row alone.
            let tinted = made
                .of_the_draw
                .iter()
                .any(|(what, ..)| *what == Written::Tint);
            let [row, column] = match tinted {
                true => entity.tint.map(f32::to_bits),
                false => [0; 2],
            };
            // ⚠ A mesh of an entity that blends is drawn with its alpha and every pixel, where one of the G-buffer is drawn whole with its stipple.
            let kept = entity.fade.iter().enumerate();
            let stipple = kept.fold(0, |bits, (at, kept)| bits | u32::from(*kept >= 1.0) << at);
            let row = [row, column, entity.scalars[0].to_bits(), stipple];
            let held =
                (self.of_entity.iter()).find(|(t, v, r, _)| (*t, *v, *r) == (*template, of, row));
            if let Some((.., offset)) = held {
                out.push(*offset);
                continue;
            }
            let Some(seen) = self.views.get(of as usize) else {
                out.push(0);
                continue;
            };
            let filled = (self.filled.entry((*template, of))).or_insert_with(|| made.filled(seen));
            let offset = self.draw.push(filled, made.size);
            let run = self.draw.run_mut(offset, made.size);
            write_entity(run, &made.of_the_draw, entity, seen);
            self.copies += 1;
            self.of_entity.push((*template, of, row, offset));
            out.push(offset);
        }
    }

    /// End the frame: fill each buffer written once a frame that a draw of this frame bound, and send what changed to the device. Whether an arena was made again in doing so: every [`Bound`] that [`Self::is_stale`] is to be made again before it is drawn with, whether made stale here or by a group bound since.
    pub fn end(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> (bool, Wrote) {
        if let Some(camera) = self.views.first() {
            for template in &self.templates {
                if template.class == Class::PerFrame && template.touched == self.frames {
                    let filled = template.filled(camera);
                    (self.frame.run_mut(template.at, template.size)).copy_from_slice(&filled);
                }
            }
        }
        let wrote = Wrote {
            draw_bytes: self.draw.len(),
            copies: self.copies,
        };
        let mut again = false;
        for arena in [&mut self.still, &mut self.frame, &mut self.draw] {
            again |= arena.flush(device, queue);
        }
        (again, wrote)
    }
}

/// Bind the groups of `bound` in `pass` for a draw whose offsets are `offsets`, as [`Feed::offsets`] gave them.
pub fn bind_groups(pass: &mut wgpu::RenderPass<'_>, bound: &Bound, offsets: &[u32]) {
    let mut from = 0;
    for (group, made, set) in &bound.groups {
        let to = from + set.len();
        pass.set_bind_group(*group, made, offsets.get(from..to).unwrap_or(&[]));
        from = to;
    }
}

#[cfg(test)]
mod tests;
