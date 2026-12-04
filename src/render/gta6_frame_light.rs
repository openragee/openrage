//! The game's own lighting passes, which light every GTA VI frame in Shaded, and its own steps
//! that meter, expose and tone the lit frame: their programs read from the install's effect
//! container once a session, and for each scene the pass of each kind of material its targets
//! hold translated, built for the device on a worker and handed to it. Until a scene has them
//! it is drawn as Material.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use or_gta6_shaders::frame_pass::Gta6Table;
use or_gta6_shaders::rdna_bind::lighting::Lights as Gta6Lights;
use or_gta6_shaders::rdna_bind::shading::Feed as Filled;
use or_gta6_shaders::rdna_bind::shading::Stage;
use or_io::container::rpf::{read_rpf9_body, Rpf9BodyKind, Rpf9Scan};
use or_io::gta5::shaders::sgd5::{Sgd5File, Sgd5Program, Sgd5Table};
use or_renderer::game_shaders::meshlets::{
    self, Feed, FrameComputeStages, FrameDrawStages, FrameLightPass, FrameLightStages,
    FrameLightTables, FrameTableStages, FrameTone, FrameToneStages, MeshletScene, TableStages,
    LIT_KINDS,
};
use or_renderer::game_shaders::trace;

/// The bytes one effect container is read to.
const CONTAINER_LIMIT: u64 = 1 << 30;

/// The vertex stage a table is baked with: a triangle over the whole target that hands the
/// game's program each texel's place, from nought to one across and down.
const TABLE_VERTEX: &str = "
struct Out { @builtin(position) position: vec4<f32>, @location(0) param0_: vec4<f32> }
@vertex fn main(@builtin(vertex_index) i: u32) -> Out {
    let corner = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return Out(vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0), vec4<f32>(corner.x, 1.0 - corner.y, 0.0, 1.0));
}";

/// What a worker makes: nothing yet, then the thing or why there is none.
type Slot<T> = Arc<Mutex<Option<Result<Arc<T>, String>>>>;

/// One program as its container holds it: inflated, with its own table and the first table of
/// the effect that runs it.
struct Program {
    container: Vec<u8>,
    table: Sgd5Table,
    effect: Sgd5Table,
}

/// The programs of the lighting passes, read once: the full-screen vertex program, each kind's
/// pixel program and the tables' own; then the three compute programs that take the lit
/// frame's range and the two that meter it, and the two programs of the pass that exposes it
/// and of the pass that tones it; and the compute programs that take each pixel's occlusion
/// and resolve the sun's shadow.
struct Programs {
    vertex: Program,
    kinds: BTreeMap<u32, Program>,
    tables: Vec<(Gta6Table, Program)>,
    cones: Program,
    cascades: Program,
    range: [Program; 3],
    meter: [Program; 2],
    exposure: [Program; 2],
    tone: [Program; 2],
}

/// The compute program that takes each pixel's occlusion, a pair of pixels a thread as the
/// game runs it, by how its name starts.
const CONES: &str = "CS_ScreenSpaceBentConesCheckerboard_";
/// The compute program that resolves the sun's shadow into its mask, a tile a group.
const CASCADES: &str = "CS_ShadowRenderTiledCascades_";

/// The compute programs that take the lit frame's least and greatest luminance, by how their
/// names start: from the frame, from a level, and from the last level.
const RANGE: [&str; 3] = [
    "LuminanceMinMaxDownsampleInitCS",
    "LuminanceMinMaxDownsampleCS",
    "LuminanceMinMaxDownsampleFinalCS",
];

/// The compute programs that count the lit frame's luminances into bins, and that take the
/// means of them, by how their names start.
const METER: [&str; 2] = [
    "ComputeSceneHistogramCS",
    "ComputeAverageLuminanceFromHistogramCS",
];

/// Where the GTA VI deferred lighting and tone-mapping passes stand across frames, owned by
/// [`super::RenderBridge`].
#[derive(Default)]
pub(crate) struct FrameLightState {
    programs: Option<Slot<Programs>>,
    tables: Option<Slot<FrameLightTables>>,
    tone: Option<Slot<FrameTone>>,
    passes: BTreeMap<u32, Slot<FrameLightPass>>,
    /// The pixels of each kind the targets of the scene of this number hold.
    held: Option<(u64, [u32; 32])>,
    /// Why no scene is handed a pass any more.
    given_up: Option<String>,
    /// The device the tables and the passes were built for: another's are built anew.
    device: Option<wgpu::Device>,
    /// Whether the passes were bound for a hardware adapter rather than a software one.
    hardware: Option<bool>,
    /// Where the last frame's scene stood, which the Shaded line says.
    stood: Option<Stood>,
    /// Whether the last frame left nothing to wait for: no scene, or one the passes light.
    settled: bool,
}

/// Where a scene stands with the lighting passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stood {
    Preparing,
    Lit,
    Refused,
}

/// `work` run on the trace's worker, off the frame, one task after another.
fn start<T: Send + Sync + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Slot<T> {
    let slot: Slot<T> = Arc::default();
    let theirs = Arc::clone(&slot);
    let task = move || {
        let made = work().map(Arc::new);
        *theirs.lock().unwrap_or_else(PoisonError::into_inner) = Some(made);
    };
    if let Err(error) = trace::worker().run(task) {
        *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(Err(error.to_string()));
    }
    slot
}

fn peek<T>(slot: &Slot<T>) -> Option<Result<Arc<T>, String>> {
    slot.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// What a task started after `slot`'s made of it: the worker runs them in turn.
fn made_before<T>(slot: &Slot<T>) -> Result<Arc<T>, String> {
    peek(slot).unwrap_or_else(|| Err("the task before this one has not run".to_string()))
}

/// What fills each binding of `stage`, into `out`: a binding with no feed is noughts.
fn feeds(stage: &Stage, out: &mut BTreeMap<(u32, u32), Feed>) {
    for fed in &stage.feeds {
        let headed = |bytes: &[u8]| super::gta6_meshlets::headed(fed.header, bytes);
        let feed = match &fed.feed {
            Filled::Stated(bytes) => Feed::Bytes(headed(bytes)),
            Filled::Zero(_) if fed.header.is_some() => Feed::Bytes(headed(&[])),
            Filled::Blank | Filled::White => Feed::Textures(vec![None]),
            Filled::Frame(frame) => Feed::Frame(super::gta6_meshlets::frame_feed(*frame)),
            // Skin's tone table and an object's record, at rest: no ped is told from another.
            Filled::SkinTones => Feed::Bytes(headed(
                &or_gta6_shaders::rdna_bind::ped_skin::SkinToneRecord::AT_REST.bytes(),
            )),
            Filled::ObjectData => Feed::Bytes(headed(
                &or_gta6_shaders::rdna_bind::ped_layers::object_data_at_rest(),
            )),
            _ => continue,
        };
        out.insert((fed.group, fed.binding), feed);
    }
}

/// The programs of the lighting passes, from the first effect container of `archive` that
/// holds them.
fn programs(archive: &Path) -> Result<Programs, String> {
    let file = std::fs::File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let scan = Rpf9Scan::new(&file, 0..u64::MAX).map_err(|e| e.to_string())?;
    let mut why = "the archive holds no effect container".to_string();
    for find in scan {
        let find = find.map_err(|e| e.to_string())?;
        if !matches!(find.kind, Rpf9BodyKind::Sgd5 { .. }) {
            continue;
        }
        let (_, bytes) =
            read_rpf9_body(&file, find.offset, CONTAINER_LIMIT).map_err(|e| e.to_string())?;
        let platform =
            or_io::container::rpf::rpf9_platform_of(archive).unwrap_or(or_io::Platform::XboxSeries);
        let container = Sgd5File::open(&bytes, platform).map_err(|e| e.to_string())?;
        let read = |(program, effect): (&Sgd5Program, &Sgd5Table)| -> Result<Program, String> {
            let stream = (bytes.get(program.stream.clone()))
                .ok_or_else(|| format!("{} lies past its container", program.name))?;
            Ok(Program {
                container: program.inflate(stream).map_err(|e| e.to_string())?,
                table: program.variables.clone(),
                effect: effect.clone(),
            })
        };
        let standard = match or_gta6_shaders::frame_pass::gta6_frame_programs(&container, 0) {
            Ok(programs) => programs,
            Err(refusal) => {
                why = refusal;
                continue;
            }
        };
        let mut kinds = BTreeMap::new();
        for kind in LIT_KINDS {
            let [_, pixel] =
                or_gta6_shaders::frame_pass::gta6_frame_programs(&container, kind as usize)?;
            kinds.insert(kind, read(pixel)?);
        }
        let mut tables = Vec::new();
        for table in [Gta6Table::Falloff, Gta6Table::EnvironmentFit] {
            let program = or_gta6_shaders::frame_pass::gta6_table_program(&container, table)?;
            tables.push((table, read(program)?));
        }
        let step = |name: &str| -> Result<Program, String> {
            let program = or_gta6_shaders::frame_pass::gta6_step_program(&container, name)?;
            read((program, &program.variables))
        };
        let pass = |name: &str| -> Result<[Program; 2], String> {
            let [vertex, pixel] =
                or_gta6_shaders::frame_pass::gta6_post_programs(&container, name)?;
            Ok([read(vertex)?, read(pixel)?])
        };
        return Ok(Programs {
            vertex: read(standard[0])?,
            kinds,
            tables,
            cones: step(CONES)?,
            cascades: step(CASCADES)?,
            range: [step(RANGE[0])?, step(RANGE[1])?, step(RANGE[2])?],
            meter: [step(METER[0])?, step(METER[1])?],
            exposure: pass(or_gta6_shaders::frame_pass::EXPOSURE_PASS)?,
            tone: pass(or_gta6_shaders::frame_pass::TONE_PASS)?,
        });
    }
    Err(why)
}

/// The pass that lights the pixels of `kind`, translated, linked and guarded.
fn stages_of(programs: &Programs, kind: u32, hardware: bool) -> Result<FrameLightStages, String> {
    let (vertex, pixel) = (&programs.vertex, &programs.kinds[&kind]);
    let pass = or_gta6_shaders::frame_pass::translate_gta6_frame_pass(
        &vertex.container,
        &pixel.container,
        [&vertex.table, &pixel.table],
        [&vertex.effect, &pixel.effect],
        &Gta6Lights::of(kind, &LIT_KINDS),
        hardware,
    )?;
    let mut fed = BTreeMap::new();
    feeds(&pass.vertex, &mut fed);
    feeds(&pass.pixel, &mut fed);
    Ok(FrameLightStages {
        kind,
        vertex: pass.vertex.module,
        fragment: pass.pixel.module,
        feeds: fed,
    })
}

/// The steps that meter, expose and tone the lit frame, each translated.
fn tone_stages(programs: &Programs, hardware: bool) -> Result<FrameToneStages, String> {
    let counts = |program: &Program| -> Result<FrameComputeStages, String> {
        let stage = or_gta6_shaders::frame_pass::translate_gta6_compute_step(
            &program.container,
            &program.table,
            hardware,
        )?;
        let mut fed = BTreeMap::new();
        feeds(&stage, &mut fed);
        Ok(FrameComputeStages {
            module: stage.module,
            feeds: fed,
        })
    };
    let draws = |[vertex, pixel]: &[Program; 2]| -> Result<FrameDrawStages, String> {
        let pass = or_gta6_shaders::frame_pass::translate_gta6_draw_step(
            &vertex.container,
            &pixel.container,
            [&vertex.table, &pixel.table],
            [&vertex.effect, &pixel.effect],
            hardware,
        )?;
        let mut fed = BTreeMap::new();
        feeds(&pass.vertex, &mut fed);
        feeds(&pass.pixel, &mut fed);
        Ok(FrameDrawStages {
            vertex: pass.vertex.module,
            fragment: pass.pixel.module,
            feeds: fed,
        })
    };
    let [first, down, last] = &programs.range;
    Ok(FrameToneStages {
        cones: counts(&programs.cones)?,
        cascades: counts(&programs.cascades)?,
        range: [counts(first)?, counts(down)?, counts(last)?],
        bins: counts(&programs.meter[0])?,
        means: counts(&programs.meter[1])?,
        exposure: draws(&programs.exposure)?,
        tone: draws(&programs.tone)?,
    })
}

/// The passes that bake the tables, each translated and linked to [`TABLE_VERTEX`].
fn table_stages(programs: &Programs, hardware: bool) -> Result<FrameTableStages, String> {
    let stages = |wanted: Gta6Table| -> Result<Option<TableStages>, String> {
        let Some((_, program)) = programs.tables.iter().find(|(table, _)| *table == wanted) else {
            return Ok(None);
        };
        let mut producer = wgpu::naga::front::wgsl::parse_str(TABLE_VERTEX)
            .map_err(|e| e.emit_to_string(TABLE_VERTEX))?;
        let stage = or_gta6_shaders::frame_pass::translate_gta6_table_pass(
            &mut producer,
            &program.container,
            &program.table,
            &program.effect,
            hardware,
        )?;
        Ok(Some((Arc::new(producer), stage.module)))
    };
    Ok(FrameTableStages {
        falloff: stages(Gta6Table::Falloff)?,
        fit: stages(Gta6Table::EnvironmentFit)?,
    })
}

impl FrameLightState {
    /// Whether the scene last drawn is not lit by the passes, still built or refused: a picture
    /// taken then shows it as Material.
    pub(crate) fn awaits(&self) -> bool {
        !self.settled
    }

    /// `said`, warned once, as why no scene is handed a pass from here on.
    fn give_up(&mut self, said: String) {
        tracing::warn!(why = %said, "GTA VI's lighting passes did not prepare: the model is drawn as Material");
        self.given_up = Some(said);
    }

    /// `said` with where the scene last drawn stands with the lighting passes.
    pub(crate) fn said(&self, said: String) -> String {
        let line = match (self.stood, &self.given_up) {
            (Some(Stood::Lit), _) => tr!("Lit by GTA VI's own lighting programs, translated: one each for the standard, clear coat, emissive, translucent and skin kinds, and the standard one for every other kind").to_owned(),
            (Some(Stood::Refused), Some(why)) => tr!(
                "GTA VI's lighting programs did not prepare, so the model is drawn as Material: {why}",
                why = why.as_str(),
            ),
            (Some(_), _) => tr!("GTA VI's lighting programs are being prepared: the model is drawn as Material until they are").to_owned(),
            (None, _) => return said,
        };
        format!("{said}\n{line}")
    }

    /// Advance the passes for this frame of `scene`: whether where it stands with them moved, which
    /// the Shaded line says. `hardware` says whether the drawing adapter is hardware rather than
    /// software.
    pub(crate) fn refresh(
        &mut self,
        devices: (&wgpu::Device, &wgpu::Queue),
        scene: Option<&MeshletScene>,
        archive: impl FnOnce() -> Option<PathBuf>,
        hardware: bool,
    ) -> bool {
        // What was built for a device that went is of no use to this one; the programs read are.
        if self.device.as_ref() != Some(devices.0) || self.hardware != Some(hardware) {
            *self = Self {
                programs: self.programs.take(),
                device: Some(devices.0.clone()),
                hardware: Some(hardware),
                ..Self::default()
            };
        }
        self.advance(devices, scene, archive, hardware);
        let lit = scene.is_none_or(MeshletScene::lit_by_game);
        self.settled = lit;
        let stood = scene.map(|_| match (lit, &self.given_up) {
            (true, _) => Stood::Lit,
            (false, Some(_)) => Stood::Refused,
            (false, None) => Stood::Preparing,
        });
        std::mem::replace(&mut self.stood, stood) != stood
    }

    /// Read the programs from the install's `archive` the first time, and hand a `scene` the
    /// passes do not light yet the pass of each kind its targets hold, once a worker has built them.
    fn advance(
        &mut self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        scene: Option<&MeshletScene>,
        archive: impl FnOnce() -> Option<PathBuf>,
        hardware: bool,
    ) {
        let read = Arc::clone(self.programs.get_or_insert_with(|| {
            let archive = archive();
            start(move || {
                let archive = archive.ok_or("no GTA VI install holds the effect container")?;
                programs(&archive)
            })
        }));
        let tables = Arc::clone(self.tables.get_or_insert_with(|| {
            let (read, device, queue) = (Arc::clone(&read), device.clone(), queue.clone());
            start(move || {
                let stages = table_stages(&*made_before(&read)?, hardware)?;
                FrameLightTables::bake(&device, &queue, &stages).map_err(|e| e.to_string())
            })
        }));
        let tone = Arc::clone(self.tone.get_or_insert_with(|| {
            let (read, device) = (Arc::clone(&read), device.clone());
            start(move || {
                FrameTone::build(&device, &tone_stages(&*made_before(&read)?, hardware)?)
                    .map_err(|e| e.to_string())
            })
        }));
        let Some(scene) = scene.filter(|s| !s.lit_by_game() && self.given_up.is_none()) else {
            return;
        };
        // The standard program always: it lights every kind that has no program of its own.
        // When binding every kind (`lit=all`), skip `kinds_held`; otherwise reduce kinds on the GPU.
        let every = meshlets::lit_every_kind_aid();
        let kinds = if every {
            None
        } else {
            match self.held {
                Some((number, kinds)) if number == scene.number() => Some(kinds),
                _ => {
                    let Some(kinds) = scene.kinds_held(device, queue) else {
                        return;
                    };
                    let said: Vec<String> = (kinds.iter().enumerate())
                        .filter(|(_, pixels)| **pixels > 0)
                        .map(|(kind, pixels)| format!("{kind}: {pixels}"))
                        .collect();
                    tracing::info!(kinds = %said.join(", "), "the pixels of each kind of material a GTA VI frame holds, the background among kind 0's");
                    self.held = Some((scene.number(), kinds));
                    Some(kinds)
                }
            }
        };
        let wanted = (LIT_KINDS.iter().copied())
            .filter(|kind| every || *kind == 0 || kinds.is_some_and(|k| k[*kind as usize] > 0));
        let mut built = Vec::new();
        let mut waiting = peek(&tables).is_none() || peek(&tone).is_none();
        // A kind whose pass is not built has nothing to light its pixels: no pass is then handed.
        let mut refused = None;
        for kind in wanted {
            let slot = self.passes.entry(kind).or_insert_with(|| {
                let (read, device) = (Arc::clone(&read), device.clone());
                start(move || {
                    let stages = stages_of(&*made_before(&read)?, kind, hardware)?;
                    FrameLightPass::build(&device, &stages).map_err(|e| e.to_string())
                })
            });
            match peek(slot) {
                Some(Ok(pass)) => built.push(pass),
                Some(Err(why)) => refused = Some(format!("the pass of kind {kind}: {why}")),
                None => waiting = true,
            }
        }
        if waiting {
            return;
        }
        if let Some(why) = refused {
            return self.give_up(why);
        }
        let tables = match peek(&tables) {
            Some(Ok(tables)) => tables,
            Some(Err(why)) => return self.give_up(why),
            None => return,
        };
        let tone = match peek(&tone) {
            Some(Ok(tone)) => tone,
            Some(Err(why)) => return self.give_up(format!("the steps that tone the frame: {why}")),
            None => return,
        };
        // What the device refuses of the groups is the passes' refusal, and no panic.
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let bound = scene
            .light_with(device, queue, &built, &tables, &tone)
            .map_err(|e| e.to_string());
        let refused = pollster::block_on(validation.pop()).map(|error| error.to_string());
        match bound.and(refused.map_or(Ok(()), Err)) {
            Ok(()) => {
                let lit: Vec<String> = built.iter().map(|pass| pass.kind().to_string()).collect();
                tracing::info!(kinds = %lit.join(", "), "a GTA VI frame is lit by the game's own lighting program of each of these kinds");
            }
            // ponytail: one scene's refusal ends the passes for the device; no scene is asked again.
            Err(why) => {
                let _ = scene.light_with(device, queue, &[], &tables, &tone);
                self.give_up(why);
            }
        }
    }
}
