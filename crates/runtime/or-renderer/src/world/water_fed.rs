//! The sea and the lakes of a GTA V world drawn by the game's own water effect: the sheets of the level's water file as one mesh in a store, drawn by the pass the game draws a flat sheet with in one go, fed the registers and the maps the game gives it.
//!
//! ⚠ Host code: it lays the sheets out, culls them and feeds the pass, and decides no pixel's colour. What the game makes on the CPU for its water, the moving height and the moving ripples, is not made here: the pass is given the maps that stand still, and the water lies calm.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{mpsc, Arc, Mutex};

use glam::{Mat4, Vec3};
use or_io::gta5::data::watertune::CMainWaterTune;
use or_io::gta5::data::weather::CWeatherTypeFromXmlFile;
use or_world_gta5::sea::{self, CycleWater, LeftOut, Sea};

use crate::fly::Frustum;
use crate::game_shaders::deferred::{DEPTH_STENCIL_FORMAT, HDR_FORMAT};
use crate::game_shaders::fed::{
    self, bind_groups, Asked, Bound, Entity, FedPass, Feed, Given, View,
};
use crate::game_shaders::lighting::Lighting;
use crate::game_shaders::pack::GamePack;
use crate::game_shaders::pipeline::{DrawState, Target};
use crate::game_shaders::stand_in::{constant_view, row_view, uploaded_view};
use crate::game_shaders::store::{Sizes, Store, Stored};
use crate::game_shaders::targets::render_target;
use crate::game_shaders::water::{blend_row, WaterTextures};

/// How far from the camera a sheet is still drawn, in metres.
pub const REACH: f32 = 6_000.0;

/// The registers a frame's report states the values of.
const REGISTERS: [&str; 5] = [
    sea::OCEAN_PARAMS0,
    sea::OCEAN_PARAMS1,
    sea::SCALED_TIME,
    sea::DIRECTIONAL_COLOUR,
    sea::AMBIENT_COLOUR,
];

/// The sea of a world as its host read it: the sheets, the tuning they are drawn with, and what the weather states of its ripples.
#[derive(Debug, Clone, PartialEq)]
pub struct WorldSea {
    pub sea: Sea,
    pub tune: CMainWaterTune,
    pub weather: CWeatherTypeFromXmlFile,
}

/// What the last frame drew of a world's sea, and what it left out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SeaReport {
    /// Sheets the water file states that the game draws.
    pub sheets: usize,
    /// Sheets drawn this frame.
    pub drawn: usize,
    /// Sheets the camera does not see.
    pub out_of_view: usize,
    /// Sheets further than [`REACH`].
    pub past_the_reach: usize,
    /// Quads of the file that are no sheet.
    pub left_out: LeftOut,
    /// Indexed draws issued.
    pub draws: usize,
    /// Why no sheet is drawn, where none can be.
    pub not_drawn: Option<String>,
    /// What the frame set each register the water programs share to, by its name.
    pub registers: Vec<(&'static str, Vec<f32>)>,
}

/// The samplers of the sea's maps that stand still which a program of a map's water reads as well.
const OF_A_MAP: [&str; 7] = [
    "StaticBumpSampler",
    "WaterBumpSampler",
    "WaterBumpSampler2",
    "StaticFoamSampler",
    "FogSampler",
    "BlendSampler",
    "WetSampler",
];

enum Pass {
    Building(Mutex<mpsc::Receiver<Result<FedPass, String>>>),
    Ready(Box<FedPass>),
    Refused(String),
}

/// What a frame lends the water pass: how far the opaque surfaces lie, the map of the sky, and the map of the sun's shadow.
#[derive(Clone, PartialEq)]
pub(crate) struct Lent {
    pub depth: wgpu::TextureView,
    pub reflection: wgpu::TextureView,
    pub shadow: Option<wgpu::TextureView>,
}

/// A world's sea on the device.
pub(crate) struct FedSea {
    pack: Arc<GamePack>,
    fog_params: [f32; 4],
    sheets: Vec<sea::Sheet>,
    runs: Vec<(u32, u32)>,
    feed: Feed,
    store: Store,
    stored: Option<Stored>,
    pass: Pass,
    /// The maps that stand still, by the hash of the name of the sampler each is read by.
    maps: Vec<(u32, wgpu::TextureView)>,
    lent: Option<Lent>,
    /// The copy of the lit frame the water reads behind itself, and the size it was made for.
    refraction: Option<(wgpu::TextureView, (u32, u32))>,
    bound: Option<Bound>,
    /// Whether what the frame lends changed since the pass's groups were made.
    lent_anew: bool,
    offsets: Vec<u32>,
    /// The runs of indices this frame draws.
    visible: Vec<Range<u32>>,
    report: SeaReport,
}

/// The pass of the pack the sea is drawn by, or why the pack has none.
fn asked(pack: &GamePack) -> Result<Asked<'_>, String> {
    let effects = pack.manifest().effects.iter();
    let effect = (effects.into_iter())
        .find(|effect| effect.name.eq_ignore_ascii_case(sea::EFFECT))
        .ok_or_else(|| format!("the pack has no effect {}", sea::EFFECT))?;
    let technique = (effect.techniques.iter())
        .find(|technique| technique.name == sea::TECHNIQUE)
        .ok_or_else(|| format!("{} has no technique {}", sea::EFFECT, sea::TECHNIQUE))?;
    let pass = (technique.passes.get(sea::SINGLE_PASS_FLAT))
        .ok_or_else(|| format!("{} has no pass {}", sea::TECHNIQUE, sea::SINGLE_PASS_FLAT))?;
    Ok(Asked {
        effect,
        technique,
        pass,
    })
}

/// The target a sheet is drawn into and how: over the lit frame, nearer than what it covers, writing its depth and its mark in the stencil, and leaving the frame's alpha be.
fn drawn_as() -> (Target, DrawState) {
    let face = wgpu::StencilFaceState {
        compare: wgpu::CompareFunction::NotEqual,
        fail_op: wgpu::StencilOperation::Keep,
        depth_fail_op: wgpu::StencilOperation::Keep,
        pass_op: wgpu::StencilOperation::Replace,
    };
    (
        Target {
            colour: HDR_FORMAT,
            depth: DEPTH_STENCIL_FORMAT,
            depth_compare: wgpu::CompareFunction::Greater,
            blend: Some(wgpu::BlendState {
                color: wgpu::BlendComponent::REPLACE,
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
            }),
            colour_attachments: Some(1),
        },
        DrawState {
            depth_write: Some(true),
            stencil: wgpu::StencilState {
                front: face,
                back: face,
                read_mask: sea::STENCIL_READ,
                write_mask: sea::STENCIL_WRITE,
            },
            ..DrawState::default()
        },
    )
}

/// The store's sizes for a mesh this small: one page holds it.
const SIZES: Sizes = Sizes {
    page: (1 << 20, 1 << 18),
    most_buffer: 1 << 28,
};

impl FedSea {
    /// The sea `given` on `device`, drawn by the programs of `pack` with the install's own `maps`.
    pub(crate) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pack: Arc<GamePack>,
        given: &WorldSea,
        maps: &WaterTextures,
    ) -> Self {
        let mut report = SeaReport {
            sheets: given.sea.sheets.len(),
            left_out: given.sea.left_out,
            ..SeaReport::default()
        };
        let mesh = sea::mesh_of(&given.sea.sheets);
        let mut store = Store::default();
        let layout = sea::vertex_layout();
        let stored = store
            .put_bytes(
                device,
                queue,
                &SIZES,
                &layout,
                &mesh.vertices,
                &mesh.indices,
            )
            .ok();
        // Each map the pass reads that stands still, from the install's own dictionary; one it lacks leaves the sea undrawn.
        // ⚠ The ripples a river reads are the game's moving ones, which are made outside its shaders: it is given the second map that stands still, as the sea is.
        let named = [
            ("StaticBumpSampler", &maps.bump, "waterbump"),
            ("WaterBumpSampler2", &maps.bump2, "waterbump2"),
            ("WaterBumpSampler", &maps.bump2, "waterbump2"),
            ("StaticFoamSampler", &maps.foam, "waterfoam"),
            ("FogSampler", &maps.fog, "waterfog"),
            ("NoiseSampler", &maps.noise, "waternoise"),
        ];
        let mut views = Vec::new();
        let mut lacking = Vec::new();
        for (sampler, image, file) in named {
            match image {
                Some(image) => views.push((
                    or_io::hash::string_hash_str(sampler),
                    uploaded_view(
                        device,
                        queue,
                        image.width,
                        image.height,
                        &image.rgba,
                        image.srgb,
                    ),
                )),
                None => lacking.push(file),
            }
        }
        // How much a ray reflects by the angle it meets the surface at, a curve the game draws once; and the foam the game's simulation lays, of which there is none.
        views.push((
            or_io::hash::string_hash_str("BlendSampler"),
            row_view(device, queue, &blend_row()),
        ));
        views.push((
            or_io::hash::string_hash_str("WetSampler"),
            constant_view(device, queue, [0.0; 4]),
        ));
        let pass = match (asked(&pack), lacking.is_empty(), stored.is_some()) {
            (Err(why), ..) => Pass::Refused(why),
            (_, false, _) => Pass::Refused(format!(
                "the install's water maps were not read: {}",
                lacking.join(", ")
            )),
            (_, _, false) => Pass::Refused("the water file states no sheet".to_string()),
            (Ok(_), true, true) => Pass::Building(Self::build(device, &pack)),
        };
        if let Pass::Refused(why) = &pass {
            report.not_drawn = Some(why.clone());
        }
        Self {
            fog_params: sea::fog_params(&given.tune),
            sheets: given.sea.sheets.clone(),
            runs: mesh.runs,
            feed: Feed::new(device, &super::fed::per_draw()),
            store,
            stored,
            pass,
            maps: views,
            lent: None,
            refraction: None,
            bound: None,
            lent_anew: false,
            offsets: Vec::new(),
            visible: Vec::new(),
            report,
            pack,
        }
    }

    /// Have a worker build the pass: a frame never waits for the device's shader compiler.
    fn build(
        device: &wgpu::Device,
        pack: &Arc<GamePack>,
    ) -> Mutex<mpsc::Receiver<Result<FedPass, String>>> {
        let (sender, receiver) = mpsc::channel();
        let (device, pack) = (device.clone(), Arc::clone(pack));
        rayon::spawn(move || {
            let build = || {
                let asked = asked(&pack)?;
                let (target, draw) = drawn_as();
                // ⚠ An error scope is its thread's own: what the device refuses of this build is caught here and nowhere else.
                let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
                let layout = sea::vertex_layout();
                let per_draw = super::fed::per_draw();
                let made = fed::build(&device, &pack, asked, &layout, (&target, &draw), &per_draw);
                match (made, pollster::block_on(scope.pop())) {
                    (Ok(pass), None) => Ok(pass),
                    (Err(error), _) => Err(error.to_string()),
                    (_, Some(error)) => Err(error.to_string().replace('\n', " ")),
                }
            };
            let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(build))
                .unwrap_or_else(|_| Err("the build of the water's pipeline panicked".to_string()));
            let _ = sender.send(made);
        });
        Mutex::new(receiver)
    }

    pub(crate) fn report(&self) -> &SeaReport {
        &self.report
    }

    /// Whether a frame draws any of it.
    pub(crate) fn draws(&self) -> bool {
        !self.visible.is_empty()
    }

    /// The copy of the lit frame the water reads, where one was made.
    pub(crate) fn refraction(&self) -> Option<&wgpu::TextureView> {
        self.refraction.as_ref().map(|(view, _)| view)
    }

    /// Take what the frame lends, and make the copy of the lit frame for a picture of `size` where there is none of that size.
    pub(crate) fn lend(&mut self, device: &wgpu::Device, size: (u32, u32), lent: Option<Lent>) {
        let Some(lent) = lent else {
            return;
        };
        if (self.refraction.as_ref()).is_none_or(|(_, made_for)| *made_for != size) {
            let copy = render_target(
                device,
                crate::viewport::SEA_COPY,
                size,
                HDR_FORMAT,
                wgpu::TextureUsages::COPY_DST,
            );
            self.refraction = Some((copy, size));
            self.lent_anew = true;
        }
        if self.lent.as_ref() != Some(&lent) {
            self.lent = Some(lent);
            self.lent_anew = true;
        }
    }

    /// What the water of a map reads beside its material's own maps, by the hash of each sampler's name: the sea's maps that stand still, the copy of the lit frame, and how far what the copy shows lies. Nothing until the frame lent its own.
    pub(crate) fn lent_to_a_map(&self) -> Vec<(u32, wgpu::TextureView)> {
        let (Some(lent), Some((copy, _))) = (&self.lent, &self.refraction) else {
            return Vec::new();
        };
        let named = |name: &str| or_io::hash::string_hash_str(name);
        let wanted = OF_A_MAP.map(named);
        let still = self.maps.iter().filter(|(name, _)| wanted.contains(name));
        let mut maps: Vec<(u32, wgpu::TextureView)> = still.cloned().collect();
        maps.push((named(super::fed::WATER_COPY), copy.clone()));
        maps.push((named("RefractionDepthSampler"), lent.depth.clone()));
        maps
    }

    /// The groups of the pass, with what the frame lends beside the maps that stand still.
    fn bind(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let (Pass::Ready(pass), Some(lent), Some((refraction, _))) =
            (&self.pass, &self.lent, &self.refraction)
        else {
            return;
        };
        let Ok(asked) = asked(&self.pack) else {
            return;
        };
        let named = |name: &str, view: &wgpu::TextureView| {
            (or_io::hash::string_hash_str(name), view.clone())
        };
        let mut textures = self.maps.clone();
        textures.push(named("RefractionSampler", refraction));
        textures.push(named("RefractionDepthSampler", &lent.depth));
        textures.push(named("ReflectionSampler", &lent.reflection));
        if let Some(shadow) = &lent.shadow {
            textures.push(named("gCSMShadowTexture", shadow));
        }
        let parameters = [(
            or_io::hash::string_hash_str(sea::FOG_PARAMS),
            self.fog_params.to_vec(),
        )];
        let given = Given {
            effect: asked.effect,
            parameters: &parameters,
            textures: &textures,
            frame: &[],
            buffers: &[],
        };
        self.bound = Some(self.feed.bind(device, queue, pass, &given));
    }

    /// Make the frame's draws of the sea as `view` sees it: the sheets `seen` holds within `reach` of `eye`, with the frame's own targets `lent` and a copy of the frame of `size`.
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: View,
        size: (u32, u32),
        lent: Option<Lent>,
        (seen, eye, reach): (&Frustum, Vec3, f32),
    ) {
        self.visible.clear();
        self.report.drawn = 0;
        self.report.draws = 0;
        self.report.out_of_view = 0;
        self.report.past_the_reach = 0;
        if let Pass::Building(receiver) = &self.pass {
            let came = receiver
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .try_recv();
            match came {
                Ok(Ok(pass)) => self.pass = Pass::Ready(Box::new(pass)),
                Ok(Err(why)) => self.pass = Pass::Refused(why),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pass = Pass::Refused("the build of the water's pipeline ended".into())
                }
            }
        }
        self.report.not_drawn = match &self.pass {
            Pass::Building(_) => Some("its pipeline is being built".to_string()),
            Pass::Refused(why) => Some(why.clone()),
            Pass::Ready(_) if lent.is_none() => {
                Some("the frame makes no depth for the water to read".to_string())
            }
            Pass::Ready(_) => None,
        };
        self.lend(device, size, lent.clone());
        let (Pass::Ready(_), Some(_), Some(stored)) = (&self.pass, lent, self.stored) else {
            return;
        };
        let stale = (self.bound.as_ref()).is_none_or(|bound| self.feed.is_stale(bound));
        if stale || self.lent_anew {
            self.lent_anew = false;
            self.bind(device, queue);
        }
        // A sheet is drawn where the camera sees it and it lies within the reach.
        let first = stored.first_index;
        for (sheet, (from, count)) in self.sheets.iter().zip(&self.runs) {
            let (min, max) = (sheet.min, sheet.max);
            let centre = Vec3::new(
                (min[0] + max[0]) / 2.0,
                (min[1] + max[1]) / 2.0,
                sheet.height,
            );
            let radius = Vec3::new(max[0] - min[0], max[1] - min[1], 0.0).length() / 2.0;
            let nearest = Vec3::new(
                eye.x.clamp(min[0], max[0]),
                eye.y.clamp(min[1], max[1]),
                sheet.height,
            );
            if nearest.distance(eye) > reach {
                self.report.past_the_reach += 1;
                continue;
            }
            if !seen.sees_sphere(centre, radius) {
                self.report.out_of_view += 1;
                continue;
            }
            self.report.drawn += 1;
            let run = first + from..first + from + count;
            // Sheets that follow one another in the mesh are one draw.
            match self.visible.last_mut() {
                Some(last) if last.end == run.start => last.end = run.end,
                _ => self.visible.push(run),
            }
        }
        self.report.draws = self.visible.len();
        self.report.registers = (REGISTERS.iter())
            .filter_map(|name| Some((*name, view.values.get(name)?.clone())))
            .collect();
        self.report
            .registers
            .push((sea::FOG_PARAMS, self.fog_params.to_vec()));
        self.feed.begin(vec![view]);
        self.feed.entity();
        self.offsets.clear();
        if let Some(bound) = &self.bound {
            let whole = Entity::at(Mat4::IDENTITY);
            self.feed.offsets(bound, 0, &whole, &mut self.offsets);
        }
        self.feed.end(device, queue);
        if (self.bound.as_ref()).is_some_and(|bound| self.feed.is_stale(bound)) {
            self.bind(device, queue);
        }
        if self.bound.is_none() {
            self.visible.clear();
        }
    }

    /// Issue the frame's draws of the sea into `pass`.
    pub(crate) fn record(&self, pass: &mut wgpu::RenderPass<'_>) {
        let (Pass::Ready(fed), Some(bound), Some(stored)) = (&self.pass, &self.bound, &self.stored)
        else {
            return;
        };
        let Some((vertices, indices)) = self.store.buffers(stored) else {
            return;
        };
        if self.visible.is_empty() {
            return;
        }
        pass.set_pipeline(&fed.built.pipeline);
        pass.set_vertex_buffer(0, vertices.slice(..));
        if let Some(defaults) = &fed.defaults {
            pass.set_vertex_buffer(1, defaults.slice(..));
        }
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.set_stencil_reference(sea::STENCIL_REFERENCE);
        bind_groups(pass, bound, &self.offsets);
        for run in &self.visible {
            crate::recorder::draw(&fed.effect, &fed.technique, 1);
            pass.draw_indexed(run.clone(), stored.base_vertex as i32, 0..1);
        }
    }
}

/// What the day gives the water, as `get` reads its time cycle: each at the value the game's own programs take where a cycle states none.
pub fn cycle_water(get: &dyn Fn(&str, f32) -> f32) -> CycleWater {
    CycleWater {
        reflection: get(sea::CYCLE_REFLECTION, 1.0),
        fog_light: get(sea::CYCLE_FOG_LIGHT, 1.0),
        specular: get(sea::CYCLE_SPECULAR, 0.0),
        interior: get(sea::CYCLE_INTERIOR, 0.0),
    }
}

/// The registers every water program of a frame shares, by name: the sea's and a river's alike.
pub fn water_values(
    given: &WorldSea,
    cycle: &CycleWater,
    lighting: Option<&Lighting>,
    (seconds, hours): (f32, f32),
    (near, far): (f32, f32),
    (width, height): (f32, f32),
) -> BTreeMap<&'static str, Vec<f32>> {
    // ⚠ The wind that roughens the ripples is the least its weather states: where between its least and its most the game's wind stands is a walk of the game's own.
    let wind = given.weather.wind(0.0);
    let [first, second, third] = sea::ocean_params(&given.tune, &given.weather, wind, cycle);
    let mut values = BTreeMap::from([
        (sea::OCEAN_PARAMS0, first.to_vec()),
        (sea::OCEAN_PARAMS1, second.to_vec()),
        (sea::OCEAN_PARAMS2, third.to_vec()),
        (
            sea::SCALED_TIME,
            sea::scaled_time(seconds, cycle.fog_light, near, far).to_vec(),
        ),
        (sea::FLOW_PARAMS, sea::flow_params(seconds).to_vec()),
        (sea::FLOW_PARAMS2, sea::flow_params2(hours).to_vec()),
        (sea::SCREEN_SIZE, sea::screen_size(width, height).to_vec()),
    ]);
    if let Some(lighting) = lighting {
        let rgb = |v: glam::Vec4| [v.x, v.y, v.z];
        let [sun, ambient] = sea::water_colours(
            rgb(lighting.directional_colour),
            lighting.natural_ambient.map(rgb),
            lighting.artificial_interior_ambient.map(rgb),
            cycle,
            &given.tune,
        );
        values.insert(sea::DIRECTIONAL_COLOUR, sun.to_vec());
        values.insert(sea::AMBIENT_COLOUR, ambient.to_vec());
    }
    values
}

impl super::World {
    /// The sea a host read for the world.
    pub(crate) fn sea_given(&self) -> Option<&Arc<WorldSea>> {
        self.sea_given.as_ref()
    }

    /// Take `sea` as the world's: what drew the last is let go where it is another.
    pub(crate) fn give_sea(&mut self, sea: Option<Arc<WorldSea>>) {
        if self.sea_given != sea {
            self.sea_given = sea;
            self.sea = None;
        }
    }

    /// What draws the world's sea, where one was made.
    pub(crate) fn sea(&self) -> Option<&FedSea> {
        self.sea.as_ref()
    }

    /// Whether a pack was given to draw the world by.
    pub(crate) fn is_fed(&self) -> bool {
        self.fed.is_some()
    }

    /// What draws the world's sea, made with the install's `maps` where the world has a sea and a pack and it was not made yet.
    pub(crate) fn sea_made(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        maps: &WaterTextures,
    ) -> Option<&mut FedSea> {
        let given = self.sea_given.clone()?;
        if self.sea.is_none() {
            let pack = Arc::clone(self.fed.as_ref()?.pack());
            self.sea = Some(FedSea::new(device, queue, pack, &given, maps));
        }
        self.sea.as_mut()
    }
}
