//! The photographs of a GTA VI build: the tables a run is given, the models under a path, and what
//! a weapon's parts and a vehicle's surfaces and wheels are drawn in.

use super::gta6_shaded::{capture_shaded, draw_shaded, finalize_shaded, LATER_SETTLE};
use super::*;
use crate::render::meshes::MeshUpload;

/// CLI options controlling a GTA VI photography run.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Gta6PhotoArgs {
    pub(super) layers: Option<PathBuf>,
    pub(super) surfaces: Option<PathBuf>,
    pub(super) wheels: Option<PathBuf>,
    pub(super) parts: Option<PathBuf>,
    pub(super) kits: Option<PathBuf>,
    pub(super) turn: i32,
    pub(super) shaded: bool,
    pub(super) look: Option<[i32; 3]>,
    pub(super) shadow: bool,
}

/// Per-run options and loaded lookup tables for GTA VI model photography.
#[derive(Default)]
pub(super) struct Gta6PhotoContext {
    turn_degrees: i32,
    shaded: bool,
    look: Option<[i32; 3]>,
    shadow: bool,
    wheels: Option<WheelTable>,
    wheel_models: Option<std::collections::HashMap<String, crate::state::Gta6Model>>,
    surfaces: Option<SurfaceTable>,
    finishes: Option<FinishTable>,
    layers: Option<LayerTable>,
    kits: Option<std::collections::HashSet<String>>,
}

impl Gta6PhotoContext {
    /// Load all per-run tables named by CLI options into a fresh context.
    pub(super) fn load(args: &Gta6PhotoArgs) -> Result<Self, String> {
        let mut ctx = Self {
            turn_degrees: args.turn,
            shaded: args.shaded,
            look: args.look,
            shadow: args.shadow,
            ..Self::default()
        };
        if let Some(file) = args.parts.as_deref() {
            let wrong = |e: String| format!("{}: {e}", file.display());
            let text = std::fs::read_to_string(file).map_err(|e| wrong(e.to_string()))?;
            let table: std::collections::HashMap<String, Vec<String>> =
                serde_json::from_str(&text).map_err(|e| wrong(e.to_string()))?;
            println!("{} weapons with the parts their records fit", table.len());
            crate::state::gta6_weapon_parts::state_parts(table);
        }
        if let Some(file) = args.wheels.as_deref() {
            let wrong = |e: String| format!("{}: {e}", file.display());
            let text = std::fs::read_to_string(file).map_err(|e| wrong(e.to_string()))?;
            let table: WheelTable =
                serde_json::from_str(&text).map_err(|e| wrong(e.to_string()))?;
            println!("{} models with their wheels", table.len());
            ctx.wheels = Some(table);
        }
        if let Some(file) = args.surfaces.as_deref() {
            let (table, finishes) = surfaces_from(file)?;
            println!("{} models with their surfaces' colours", table.len());
            ctx.surfaces = Some(table);
            ctx.finishes = Some(finishes);
        }
        if let Some(file) = args.layers.as_deref() {
            let table = layers_from(file)?;
            println!("{} part models with their layers' colours", table.len());
            ctx.layers = Some(table);
        }
        if let Some(file) = args.kits.as_deref() {
            let text =
                std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
            let names = text.lines().map(|line| line.trim().to_string());
            ctx.kits = Some(names.filter(|line| !line.is_empty()).collect());
        }
        Ok(ctx)
    }

    pub(super) fn turn_radians(&self) -> f32 {
        (self.turn_degrees as f32).to_radians()
    }
}

/// Parse `stated`, a yaw, a pitch and a lens angle in whole degrees apart by commas, as the look
/// of every Shaded picture of the run.
pub(super) fn parse_look(stated: &str) -> Result<[i32; 3], String> {
    let wrong = || "--look takes a yaw, a pitch and a lens angle in whole degrees, as 35,12,30";
    let degrees: Vec<i32> = (stated.split(',').map(|part| part.trim().parse()))
        .collect::<Result<_, _>>()
        .map_err(|_| wrong())?;
    let look: [i32; 3] = degrees.try_into().map_err(|_| wrong())?;
    if !(1..=120).contains(&look[2]) {
        return Err(wrong().into());
    }
    Ok(look)
}

type WheelTable = std::collections::HashMap<String, Vec<crate::render::gta6_drawable::Wheel>>;

/// Where the build's wheel models are kept.
const WHEELS_UNDER: &str = "levels/americas/vehicles/vehicles_wheels/";

type FinishTable =
    std::collections::HashMap<String, Vec<Option<crate::render::gta6_paint::Finish>>>;
type SurfaceTable = std::collections::HashMap<String, Vec<[u8; 3]>>;

/// The tables a `--surfaces` file holds: `{ "<model>": [[r, g, b], ...] }`, a colour for each
/// surface id, which nine more numbers may follow: its metal at two ends, its roughness at two,
/// its clear coat's strength and roughness, and its flake's amount, size and tilt.
fn surfaces_from(file: &Path) -> Result<(SurfaceTable, FinishTable), String> {
    let wrong = |what: &str| format!("{}: {what}", file.display());
    let text = std::fs::read_to_string(file).map_err(|e| wrong(&e.to_string()))?;
    let rows: std::collections::HashMap<String, Vec<Vec<u8>>> =
        serde_json::from_str(&text).map_err(|e| wrong(&e.to_string()))?;
    let (mut colours, mut finishes) = (SurfaceTable::new(), FinishTable::new());
    for (model, ids) in rows {
        let colour = |id: &Vec<u8>| id.first_chunk::<3>().copied();
        let of_ids: Option<Vec<[u8; 3]>> = ids.iter().map(colour).collect();
        let of_ids = of_ids.ok_or_else(|| wrong(&format!("{model}: a surface has no colour")))?;
        let finish = |id: &Vec<u8>| id.get(3..12).and_then(|f| f.try_into().ok());
        finishes.insert(model.clone(), ids.iter().map(finish).collect());
        colours.insert(model, of_ids);
    }
    Ok((colours, finishes))
}

type LayerTable = std::collections::HashMap<String, crate::render::gta6_drawable::Layers>;

/// The table a `--layers` file holds: `{ "<model>": { "colours": [[r, g, b]; 8], "perVertex": bool } }`.
fn layers_from(file: &Path) -> Result<LayerTable, String> {
    let wrong = |what: &str| format!("{}: {what}", file.display());
    let text = std::fs::read_to_string(file).map_err(|e| wrong(&e.to_string()))?;
    let json: serde_json::Value = serde_json::from_str(&text).map_err(|e| wrong(&e.to_string()))?;
    let rows = json
        .as_object()
        .ok_or_else(|| wrong("is not a JSON object"))?;
    let mut table = LayerTable::new();
    for (model, row) in rows {
        let byte = |v: &serde_json::Value| v.as_u64().and_then(|b| u8::try_from(b).ok());
        let colour = |v: &serde_json::Value| -> Option<[u8; 3]> {
            let c = v.as_array()?;
            Some([byte(c.first()?)?, byte(c.get(1)?)?, byte(c.get(2)?)?])
        };
        let colours: Option<Vec<[u8; 3]>> = (row.get("colours").and_then(|c| c.as_array()))
            .and_then(|c| c.iter().map(colour).collect());
        let colours: [[u8; 3]; 8] = (colours.and_then(|c| c.try_into().ok())).ok_or_else(|| {
            wrong(&format!(
                "{model} does not hold eight colours of three bytes"
            ))
        })?;
        let per_vertex = (row.get("perVertex").and_then(|v| v.as_bool())).unwrap_or(true);
        let layers = crate::render::gta6_drawable::Layers {
            colours,
            per_vertex,
        };
        table.insert(model.clone(), layers);
    }
    Ok(table)
}

/// How long the first model waits for the build's texture packs to be indexed, and each later one for its packs to open.
const FIRST_SETTLE: Duration = Duration::from_secs(1800);

/// Every model of the GTA VI build in the preferences whose path starts with `under`, photographed.
pub(super) fn photograph(
    state: &mut AppState,
    bridge: &mut RenderBridge,
    ctx: &mut Gta6PhotoContext,
    under: &str,
    only: Option<&Path>,
    options: &Options,
    tally: &mut Tally,
) -> Result<(), String> {
    let root = crate::state::gta_vi::install(&state.prefs)
        .map(|(_, root)| root.clone())
        .ok_or("no GTA VI build is set; open one in OpenRage first")?;
    let only = match only {
        Some(file) => Some(
            std::fs::read_to_string(file)
                .map_err(|e| format!("cannot read {}: {e}", file.display()))?
                .lines()
                .map(|line| line.trim().to_string())
                .filter(|line| !line.is_empty())
                .collect::<std::collections::HashSet<String>>(),
        ),
        None => None,
    };
    let (models, kits) = super::timing::time("04 gta6: models", || {
        crate::state::gta6_models_and_kits(
            &state.gta6,
            &root,
            under,
            only.as_ref(),
            ctx.kits.as_ref(),
        )
    })?;
    println!(
        "{} models under {under} in {}",
        models.len(),
        root.display()
    );
    if ctx.wheels.is_some() {
        let found = crate::state::gta6_models(&state.gta6, &root, WHEELS_UNDER, None)?;
        println!("{} wheel models", found.len());
        ctx.wheel_models = Some(found.into_iter().map(|m| (m.name.clone(), m)).collect());
    }
    if ctx.shaded {
        // A part's layers come from the build's layered materials, which a worker reads once: a
        // picture drawn before it ends shows every part with no material.
        let until = Instant::now() + FIRST_SETTLE;
        while crate::state::gta6_shaders::layer_index::under(&state.gta6.drawable, &root).is_none()
            && Instant::now() < until
        {
            std::thread::sleep(Duration::from_millis(50));
        }
        println!("the build's layered materials are read");
    }
    if ctx.kits.is_some() {
        return photograph_kits(state, bridge, ctx, &root, models, &kits, options, tally);
    }
    struct PostJob {
        name: String,
        large: image::RgbaImage,
        whole: image::RgbaImage,
        size: u32,
        shadow: bool,
        target: PathBuf,
    }
    // Offload shadow compositing, downsampling and WebP encoding onto background CPU workers so
    // the GPU thread immediately moves on to the next model.
    let worker_count = std::thread::available_parallelism()
        .map(|n| (n.get() / 2).clamp(2, 16))
        .unwrap_or(4);
    let (job_tx, job_rx) = std::sync::mpsc::sync_channel::<PostJob>(worker_count * 2);
    let (done_tx, done_rx) = std::sync::mpsc::channel::<(String, Result<(), String>)>();
    let job_rx = Arc::new(std::sync::Mutex::new(job_rx));
    let mut workers = Vec::with_capacity(worker_count);
    if ctx.shaded {
        for _ in 0..worker_count {
            let rx = Arc::clone(&job_rx);
            let tx = done_tx.clone();
            workers.push(std::thread::spawn(move || loop {
                let job = {
                    let guard = rx.lock().unwrap_or_else(|e| e.into_inner());
                    guard.recv()
                };
                let Ok(job) = job else { break };
                let result = super::timing::time("15 gta6: worker post+webp", || {
                    let out = finalize_shaded(job.large, job.whole, job.size, job.shadow);
                    save(&out, &job.target)
                });
                let _ = tx.send((job.name, result));
            }));
        }
    }
    drop(done_tx);

    let mut settle = FIRST_SETTLE;
    // Prefetch queue for shaded batch runs: hold the next 2 models and start decoding their
    // textures on CPU workers right before the current model blocks on Metal GPU capture.
    const PREFETCH_AHEAD: usize = 2;
    let mut prefetched: std::collections::HashMap<usize, Result<crate::state::DocumentId, String>> =
        std::collections::HashMap::new();
    let mut next_prefetch = 0usize;
    for (idx, model) in models.iter().enumerate() {
        while let Ok((name, res)) = done_rx.try_recv() {
            tally.record(&name, res);
        }
        let target = options.out.join(format!("{}.webp", model.name));
        if target.exists() {
            if let Some(Ok(id)) = prefetched.remove(&idx) {
                state.let_go(&[id]);
            }
            tally.kept += 1;
            continue;
        }
        let fitted = (ctx.wheels.as_ref().zip(ctx.wheel_models.as_ref()))
            .and_then(|(table, models)| Some((table.get(&model.name)?, models)))
            .filter(|_| ctx.shaded);
        let mut bridge = bridge.scoped_gta6_overrides();
        // Each model's surfaces in its own colours: the vehicle's, and each wheel model's one tone.
        let mut painted = std::collections::HashMap::new();
        if let Some(ids) = ctx
            .surfaces
            .as_ref()
            .and_then(|table| table.get(&model.name))
        {
            painted.insert(model.name.to_ascii_lowercase(), ids.clone());
        }
        for (wheel, .., tone) in fitted.iter().flat_map(|(wheels, _)| wheels.iter()) {
            painted.insert(wheel.to_ascii_lowercase(), vec![*tone; 256]);
        }
        bridge.gta6_overrides_mut().set_paint(painted);
        let finished = (ctx
            .finishes
            .as_ref()
            .and_then(|table| table.get(&model.name)))
        .map(|ids| (model.name.to_ascii_lowercase(), ids.clone()));
        bridge
            .gta6_overrides_mut()
            .set_finish(finished.into_iter().collect());
        let held = match prefetched.remove(&idx) {
            Some(held) => held,
            None => super::timing::time("10 gta6: hold_model", || {
                state.hold_gta6_model(model, &root)
            }),
        };
        match held {
            Err(err) => tally.record(&model.name, Err(err)),
            Ok(id) => {
                state.active_document = Some(id);
                let beside = (fitted.zip(state.document(id))).map(|((wheels, models), doc)| {
                    let read = |name: &str| {
                        let model = models.get(name)?;
                        let file = std::fs::File::open(&model.archive).ok()?;
                        Some(crate::state::gta6_weapon_parts::read_part(&file, model.offset)?.1)
                    };
                    crate::render::gta6_drawable::wheel_parts(&state.gta6.rpf9, doc, wheels, &read)
                });
                bridge.gta6_overrides_mut().set_beside(beside);
                if ctx.shaded {
                    let captured = capture_shaded(
                        state,
                        &mut bridge,
                        options.size,
                        settle,
                        ctx.look,
                        ctx.shadow,
                        |state, bridge| {
                            // Kick off pack opening and worker texture decoding for upcoming
                            // models so they overlap with this model's GPU render + readback.
                            next_prefetch = next_prefetch.max(idx + 1);
                            while prefetched.len() < PREFETCH_AHEAD && next_prefetch < models.len()
                            {
                                let upcoming_idx = next_prefetch;
                                next_prefetch += 1;
                                let upcoming = &models[upcoming_idx];
                                if options.out.join(format!("{}.webp", upcoming.name)).exists() {
                                    continue;
                                }
                                let held_next = super::timing::time("10 gta6: hold_model", || {
                                    state.hold_gta6_model(upcoming, &root)
                                });
                                if let Ok(next_id) = held_next {
                                    state.active_document = Some(next_id);
                                    let _ = state.try_open_texture_pack();
                                    bridge.start_decoding_gta6_alone(state);
                                    state.active_document = Some(id);
                                }
                                prefetched.insert(upcoming_idx, held_next);
                            }
                        },
                    );
                    settle = LATER_SETTLE;
                    state.let_go(&[id]);
                    match captured {
                        Ok((large, whole)) => {
                            let _ = job_tx.send(PostJob {
                                name: model.name.clone(),
                                large,
                                whole,
                                size: options.size,
                                shadow: ctx.shadow,
                                target,
                            });
                        }
                        Err(err) => tally.record(&model.name, Err(err)),
                    }
                } else {
                    let drawn =
                        draw_gta6(state, &mut bridge, ctx, id, options.size, settle, ctx.look);
                    settle = LATER_SETTLE;
                    state.let_go(&[id]);
                    tally.record(&model.name, drawn.and_then(|image| save(&image, &target)));
                }
            }
        }
    }
    for (_, held) in prefetched {
        if let Ok(id) = held {
            state.let_go(&[id]);
        }
    }
    drop(job_tx);
    for worker in workers {
        let _ = worker.join();
    }
    while let Ok((name, res)) = done_rx.recv() {
        tally.record(&name, res);
    }
    Ok(())
}

/// The start of the name of the placeholder model a character wears where a cutscene hides it,
/// and of the gore stumps a damaged variant wears in place of a head or limb.
const HIDDEN: &str = "scextrahiddenpoly";
const GORE: &str = "gore";

/// Whether `name` names a ped head drawable (normal or cutscene head).
fn is_head_model(name: &str) -> bool {
    name.starts_with("head_") || name.contains("_head_")
}

/// The first character of `body` that wears a real model, preferring an intact, headed character
/// over a decapitated/gore variant or one whose drawables are missing from `models`.
fn pick_character<'a>(
    body: &'a or_io::gta6::ped_catalogue::PedCatalogue,
    models: &std::collections::HashMap<u64, &crate::state::Gta6Model>,
) -> Option<&'a or_io::gta6::ped_catalogue::SetKit> {
    let mut best: Option<((bool, bool, bool), &'a or_io::gta6::ped_catalogue::SetKit)> = None;
    for character in body.characters() {
        let (mut real, mut gore, mut head, mut missing) = (false, false, false, false);
        for (worn, state) in body.worn(character) {
            let word = body.worn_state(worn, state).drawable;
            if word == 0 {
                continue;
            }
            match models.get(&word) {
                Some(model) if model.name.starts_with(HIDDEN) => {}
                Some(model) => {
                    real = true;
                    if model.name.starts_with(GORE) {
                        gore = true;
                    }
                    if is_head_model(&model.name) {
                        head = true;
                    }
                }
                None => missing = true,
            }
        }
        if !real {
            continue;
        }
        let rank = (!gore, head, !missing);
        if best.is_none_or(|(best_rank, _)| rank > best_rank) {
            best = Some((rank, character));
            if rank == (true, true, true) {
                break;
            }
        }
    }
    best.map(|(_, character)| character)
}

/// Front-facing camera for posed human peds: straight on, mild pitch, 28° lens.
const HUMAN_PED_LOOK: [i32; 3] = [270, 6, 28];
/// Three-quarter camera for animals and other non-human peds, matching the original catalogue view.
const ANIMAL_PED_LOOK: [i32; 3] = [215, 12, 30];

/// Camera `[yaw, pitch, lens]` for a ped kit of `kind`: humans face the camera straight on, while
/// animals and other non-human peds keep the three-quarter catalogue camera.
fn kit_look(kind: PedKind) -> [i32; 3] {
    match kind {
        PedKind::Male | PedKind::Female => HUMAN_PED_LOOK,
        PedKind::Other => ANIMAL_PED_LOOK,
    }
}

/// Whether a chosen ped character is a male human, a female human, or another kind (e.g. creature).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PedKind {
    Male,
    Female,
    Other,
}

fn ped_kind_of(character: &or_io::gta6::ped_catalogue::SetKit) -> PedKind {
    let tags = character.tag(or_io::string_hash(b"PedType"));
    let female = or_io::string_hash(b"Female");
    let male = or_io::string_hash(b"Male");
    let animal = or_io::string_hash(b"Animal");
    if tags.contains(&animal) {
        PedKind::Other
    } else if tags.contains(&female) {
        PedKind::Female
    } else if tags.contains(&male) {
        PedKind::Male
    } else {
        PedKind::Other
    }
}

/// What the chosen character of a ped kit wears.
struct KitDressing<'m> {
    parts: Vec<(
        &'m crate::state::Gta6Model,
        or_io::gta6::ped_assets::PedTextures,
    )>,
    kind: PedKind,
    catalogue: or_io::gta6::ped_catalogue::PedCatalogue,
    character: or_io::gta6::ped_catalogue::SetKit,
}

/// What the chosen character of the kit whose catalogue is at `kit` wears: each part's model
/// among `models`, which are by their drawable's word, and the textures of the state it is
/// worn in, from `lists`.
fn kit_parts<'m>(
    kit: &crate::state::Gta6Model,
    models: &std::collections::HashMap<u64, &'m crate::state::Gta6Model>,
    lists: &[or_io::gta6::ped_assets::PedAssetList],
) -> Result<KitDressing<'m>, String> {
    use or_io::container::rpf::{read_rpf9_body, Rpf9Sections};
    use or_io::gta6::{ped_assets, ped_catalogue};
    let file = std::fs::File::open(&kit.archive).map_err(|e| e.to_string())?;
    let (find, bytes) = read_rpf9_body(&file, kit.offset, 64 << 20).map_err(|e| e.to_string())?;
    let sections = Rpf9Sections::of(&find, &bytes).ok_or("its catalogue is no resource")?;
    let body = ped_catalogue::open(&sections.virtual_section, &sections.physical)
        .map_err(|e| e.to_string())?;
    let character =
        pick_character(&body, models).ok_or("no character of its catalogue wears a model found")?;
    let kind = ped_kind_of(character);
    let worn_states: Vec<(&ped_catalogue::AssetKit, ped_catalogue::AssetState)> = body
        .worn(character)
        .into_iter()
        .map(|(worn, state)| (worn, body.worn_state(worn, state)))
        .collect();
    let state_refs: Vec<(u32, &ped_catalogue::AssetState)> = worn_states
        .iter()
        .map(|(worn, state)| (worn.id, state))
        .collect();
    /// Further-asset key for a garment's cull-enabled drawable (`*_cull_00`), used instead of
    /// `*_full` when another worn part applies a non-zero 256-bit cull mask to it.
    const CULL_DRAWABLE: u32 = 0x46E1_A048;
    let mut parts = Vec::new();
    for (worn, state) in &worn_states {
        let cull_mask =
            ped_catalogue::PedCatalogue::cull_mask_for(&state_refs, state.cull_group, worn.id);
        let cull_model = (cull_mask != [0; 32])
            .then(|| state.more_asset(CULL_DRAWABLE))
            .flatten()
            .and_then(|word| models.get(&word))
            .filter(|m| !m.name.starts_with(HIDDEN));
        let Some(model) = cull_model
            .or_else(|| (models.get(&state.drawable)).filter(|m| !m.name.starts_with(HIDDEN)))
        else {
            if state.drawable != 0 {
                tracing::info!(
                    kit = %kit.name,
                    part = format!("0x{:08X}", worn.id),
                    drawable = format!("0x{:016X}", state.drawable),
                    "a part's drawable is no model found"
                );
            }
            continue;
        };
        let palette = body.worn_palette(worn);
        let mut textures = ped_assets::worn_textures(worn.id, state, palette, lists);
        textures.layered = body.worn_layered(worn);
        textures.cull_mask = cull_mask;
        let cull_bits: u32 = textures.cull_mask.iter().map(|b| b.count_ones()).sum();
        tracing::info!(
            kit = %kit.name,
            model = %model.name,
            part = format!("0x{:08X}", worn.id),
            albedo = format!("0x{:016X}", textures.albedo),
            listed = textures.listed,
            named = textures.named.len(),
            wrinkled = textures.wrinkled,
            palette = ?textures.palette,
            layered = format!("0x{:08X}", textures.layered),
            cull_group = format!("0x{:08X}", state.cull_group),
            cull_bits,
            "a kit's part and the textures of its state"
        );
        parts.push((*model, textures));
    }
    let character = character.clone();
    Ok(KitDressing {
        parts,
        kind,
        catalogue: body,
        character,
    })
}

/// Each kit of `kits`, a catalogue by its name, photographed as the parts its chosen character
/// wears among `models`: the first is the document, the rest are drawn beside it where they
/// stand, posed in a relaxed neutral standing idle for human peds.
#[allow(clippy::too_many_arguments)]
fn photograph_kits(
    state: &mut AppState,
    bridge: &mut RenderBridge,
    ctx: &Gta6PhotoContext,
    root: &Path,
    models: Vec<crate::state::Gta6Model>,
    kits: &BTreeMap<String, crate::state::Gta6Model>,
    options: &Options,
    tally: &mut Tally,
) -> Result<(), String> {
    use crate::state::gta6_shaders::ped_assets as index;
    use or_io::gta6::ped_assets::drawable_word;
    let models: std::collections::HashMap<u64, _> =
        (models.iter().map(|m| (drawable_word(&m.name), m))).collect();
    println!("{} kits", kits.len());
    // A part's maps are the ones its state names in the build's asset lists, which a worker reads.
    let until = Instant::now() + FIRST_SETTLE;
    let lists = loop {
        match index::under(&state.gta6.drawable, root) {
            Some(read) => break read,
            None if Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
            None => return Err("the build's ped asset lists were not read in time".into()),
        }
    };
    println!("the build's ped asset lists are read");
    let poses = crate::render::gta6_ped_pose::load_human_poses(&state.gta6.rpf9, root);
    let hair_lib = crate::render::gta6_hair::HairLibrary::load(&state.gta6.rpf9, root);
    let mut settle = FIRST_SETTLE;
    for (name, kit) in kits {
        let target = options
            .out
            .join(format!("{}.webp", name.to_ascii_lowercase()));
        if target.exists() {
            tally.kept += 1;
            continue;
        }
        let dressing = match kit_parts(kit, &models, &lists.lists) {
            Ok(dressing) if !dressing.parts.is_empty() => dressing,
            Ok(_) => {
                tally.record(name, Err("none of its parts was found".into()));
                continue;
            }
            Err(why) => {
                tally.record(name, Err(why));
                continue;
            }
        };
        let parts = dressing.parts;
        let mut pose = match dressing.kind {
            PedKind::Male => poses.male.clone(),
            PedKind::Female => poses.female.clone(),
            PedKind::Other => None,
        };
        let beside: Vec<_> = (parts[1..].iter())
            .filter_map(|(model, _)| drawable_at(model))
            .filter(|resource| !is_origin_attached_prop(resource))
            .map(|resource| crate::state::gta6_weapon_parts::Part {
                place: glam::Mat4::IDENTITY,
                resource,
            })
            .collect();
        if let Some(base_pose) = pose.as_ref() {
            let has_heels = parts
                .iter()
                .any(|(m, _)| crate::render::gta6_ped_pose::is_high_heel_shoe(&m.name));
            if has_heels {
                let mut foot_sole_z: Option<f32> = None;
                let mut shoe_sole_z: Option<f32> = None;
                let first_res = drawable_at(parts[0].0);
                let all_res = first_res.iter().chain(beside.iter().map(|p| &p.resource));
                for res in all_res {
                    let Some(dr) = crate::state::gta6_resource::drawable_of(res, None) else {
                        continue;
                    };
                    let lower = dr.name.to_ascii_lowercase();
                    if lower.starts_with("feet_") && lower.contains("nude") {
                        foot_sole_z = Some(dr.box_min[2]);
                    } else if crate::render::gta6_ped_pose::is_high_heel_shoe(&lower) {
                        shoe_sole_z = Some(dr.box_min[2]);
                    }
                }
                // `shoe.box_min[2]` is the underside of the outsole; subtract ~1.4 cm of sole
                // thickness so the bare foot arches down onto the footbed/insole without the toes
                // dipping below the sole.
                const SOLE_THICKNESS: f32 = 0.014;
                let heel_drop = match (foot_sole_z, shoe_sole_z) {
                    (Some(foot_z), Some(shoe_z)) if foot_z - shoe_z > SOLE_THICKNESS + 0.012 => {
                        foot_z - shoe_z - SOLE_THICKNESS
                    }
                    _ => 0.060,
                };
                tracing::info!(
                    kit = %name,
                    ?foot_sole_z,
                    ?shoe_sole_z,
                    heel_drop,
                    "applying high-heel ankle pitch to bare foot pose"
                );
                pose = Some(std::sync::Arc::new(base_pose.with_heel_drop(heel_drop)));
            }
        }
        let hair_verts = hair_lib
            .as_ref()
            .map(|lib| lib.build_for_kit(&dressing.catalogue, &dressing.character, pose.as_deref()))
            .filter(|v| !v.is_empty())
            .map(std::sync::Arc::new);
        const SKIN_TONE_PRESET_TAG: u32 = 0x0D6D_E047;
        let skin_preset = dressing
            .catalogue
            .worn(&dressing.character)
            .into_iter()
            .find_map(|(worn, _)| {
                dressing
                    .catalogue
                    .worn_tag(worn, SKIN_TONE_PRESET_TAG)
                    .first()
                    .copied()
            })
            .or_else(|| {
                dressing
                    .character
                    .tag(SKIN_TONE_PRESET_TAG)
                    .first()
                    .copied()
            })
            .unwrap_or(0);
        tracing::debug!(
            kit = %name,
            skin_preset = format!("0x{skin_preset:08X}"),
            "selected ped skin tone preset"
        );
        let mut bridge = bridge.scoped_gta6_overrides();
        {
            let overrides = bridge.gta6_overrides_mut();
            overrides.framed_whole = true;
            overrides.skin_preset = skin_preset;
            overrides.hair = hair_verts;
            overrides.ped_pose = pose;
            overrides.set_beside(Some(beside));
        }
        index::dress(
            &state.gta6.drawable,
            Some(
                (parts.iter())
                    .map(|(model, textures)| (drawable_word(&model.name), textures.clone()))
                    .collect(),
            ),
        );
        let look = Some(kit_look(dressing.kind));
        let made = state.hold_gta6_model(parts[0].0, root).and_then(|id| {
            state.active_document = Some(id);
            let drawn = draw_gta6(state, &mut bridge, ctx, id, options.size, settle, look);
            settle = LATER_SETTLE;
            state.let_go(&[id]);
            drawn.and_then(|image| save(&image, &target))
        });
        index::dress(&state.gta6.drawable, None);
        tally.record(name, made);
    }
    Ok(())
}

/// Whether `resource` is a local-space wrist/hand prop (such as `watchsmart` or `watchsports`)
/// authored around `(0, 0, 0)` instead of ped space, which would sit on the floor between the feet
/// without an attachment transform.
fn is_origin_attached_prop(resource: &or_io::gta6::headerless::Resource) -> bool {
    let Some(drawable) = crate::state::gta6_resource::drawable_of(resource, None) else {
        return false;
    };
    let lower = drawable.name.to_ascii_lowercase();
    let is_watch = lower.starts_with("watch");
    let near_origin = drawable.box_min[2] > -0.15
        && drawable.box_max[2] < 0.15
        && (drawable.box_max[0] - drawable.box_min[0]) < 0.20;
    is_watch && near_origin
}

/// The drawable `model` is, or the first a dictionary holds.
fn drawable_at(model: &crate::state::Gta6Model) -> Option<or_io::gta6::headerless::Resource> {
    use or_io::container::rpf::{read_rpf9_body, Rpf9BodyKind, Rpf9ZlibRun};
    use or_io::gta6::headerless::{self, Entry, Resource};
    let file = std::fs::File::open(&model.archive).ok()?;
    let (find, bytes) = read_rpf9_body(&file, model.offset, 256 << 20).ok()?;
    let Rpf9BodyKind::Zlib(Rpf9ZlibRun {
        resource: Some(resource),
        signature: Some(signature),
        ..
    }) = find.kind
    else {
        return None;
    };
    let (virtual_section, physical) = resource.sections(&bytes);
    match headerless::read(signature, virtual_section, Some(physical)).ok()? {
        Resource::Dictionary(dictionary) => {
            let entry_skels =
                headerless::read_dictionary_skeletons(virtual_section).unwrap_or_default();
            (dictionary.entries.into_iter()).find_map(|(code, e)| match e {
                Ok(Entry::Drawable(mut drawable)) => {
                    if let Some((_, skel)) = entry_skels.iter().find(|(c, _)| *c == code) {
                        drawable.extra_skeletons.insert(0, skel.clone());
                    }
                    Some(Resource::Drawable(*drawable))
                }
                _ => None,
            })
        }
        Resource::Drawable(mut drawable) => {
            if let Ok(Some(skel)) = headerless::read_skeleton(virtual_section, false) {
                drawable.extra_skeletons.insert(0, skel);
            }
            Some(Resource::Drawable(drawable))
        }
        other => Some(other),
    }
}

/// The active GTA VI model drawn as Material, once the texture packs its maps are in are indexed
/// and open, or `limit` has passed.
///
/// ⚠ Not in Shaded: a weapon's own model is a stand-in of a hundred vertices, which is all the
/// game's programs draw of it, and its parts hold no colour map.
fn draw_gta6(
    state: &mut AppState,
    bridge: &mut RenderBridge,
    ctx: &Gta6PhotoContext,
    model: crate::state::DocumentId,
    size: u32,
    limit: Duration,
    look: Option<[i32; 3]>,
) -> Result<image::RgbaImage, String> {
    if ctx.shaded {
        return draw_shaded(state, bridge, size, limit, look, ctx.shadow);
    }
    let until = Instant::now() + limit;
    let mut quiet = 0;
    while quiet < 2
        && state.wants_texture_packs(bridge.gta6_overrides().beside())
        && Instant::now() < until
    {
        state.poll_jobs();
        state.try_open_texture_pack_with(bridge.gta6_overrides().beside());
        if state.texture_packs_indexed() > 0 && !state.texture_packs_opening() {
            quiet += 1;
        } else {
            quiet = 0;
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    draw(state, bridge, model, size, Some(ctx))
}

/// `doc`'s meshes as a GTA VI model is drawn where the run was given tables: a weapon's parts in
/// their layers' colours, a vehicle's surfaces in theirs, and its wheels beside them.
pub(super) fn dress(
    state: &AppState,
    doc: &crate::state::Document,
    ctx: &Gta6PhotoContext,
    uploads: &mut Vec<MeshUpload>,
) {
    // A GTA VI weapon's parts hold no colour map: each vertex takes the colour of its material's
    // layer where the run was given them, else every part the one tone of the weapon's stand-in.
    let layered = ctx.layers.as_ref().and_then(|table| {
        crate::render::gta6_drawable::layered_parts(state, doc, &|model| table.get(model).cloned())
    });
    let parts = crate::render::gta6_drawable::parts_drawn(state, doc).is_some();
    let surfaced = (ctx.surfaces.as_ref().filter(|_| !parts))
        .zip(crate::render::gta6_drawable::own_model_name(doc))
        .and_then(|(table, model)| table.get(&model))
        .and_then(|surfaces| crate::render::gta6_drawable::surfaced(state, doc, surfaces));
    if let Some(layered) = layered {
        *uploads = layered;
    } else if let Some(surfaced) = surfaced {
        *uploads = surfaced;
    } else if let Some(tone) = crate::render::gta6_drawable::own_tone(state, doc).filter(|_| parts)
    {
        for upload in uploads.iter_mut() {
            upload.texture_name = Some(tone.clone());
            upload.bump = false;
        }
    }
    let fitted = (ctx.wheels.as_ref().zip(ctx.wheel_models.as_ref()))
        .zip(crate::render::gta6_drawable::own_model_name(doc))
        .and_then(|((table, models), model)| Some((table.get(&model)?, models)));
    if let Some((wheels, models)) = fitted {
        let read = |name: &str| {
            let model = models.get(name)?;
            let file = std::fs::File::open(&model.archive).ok()?;
            Some(crate::state::gta6_weapon_parts::read_part(&file, model.offset)?.1)
        };
        uploads.extend(crate::render::gta6_drawable::wheels(
            state, doc, wheels, &read,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layers_file_holds_eight_colours_a_model_and_fewer_is_refused() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let file = dir.path().join("layers.json");
        let eight = vec![[1u8, 2, 3]; 8];
        let row = serde_json::json!({ "w_xx_part_01": { "colours": eight, "perVertex": false } });
        std::fs::write(&file, row.to_string()).expect("written");
        let table = layers_from(&file).expect("read");
        let part = &table["w_xx_part_01"];
        assert_eq!((part.colours[7], part.per_vertex), ([1, 2, 3], false));
        let short = serde_json::json!({ "w_xx_part_01": { "colours": [[1, 2, 3]] } });
        std::fs::write(&file, short.to_string()).expect("written");
        assert!(layers_from(&file).is_err());
    }

    #[test]
    fn pick_character_prefers_an_intact_headed_character_over_a_headless_or_gore_variant() {
        use or_io::gta6::ped_assets::drawable_word;
        use or_io::gta6::ped_catalogue::{AssetKit, AssetState, PedCatalogue, SetKit, SetMember};

        let char_tags = vec![(
            or_io::string_hash(b"kitType"),
            vec![or_io::string_hash(b"Character")],
        )];
        let kit = |id, drawable| AssetKit {
            id,
            template_name: 0,
            category: 0,
            states: vec![AssetState {
                name: 1,
                drawable,
                albedo: 0,
                normal: 0,
                material: 0,
                more: Vec::new(),
                cull_group: 0,
                cull_masks: Vec::new(),
            }],
            palette: 0,
            tints: [255; 3],
            layered: 0,
            tags: Vec::new(),
        };
        let shirt = drawable_word("tshirt_mr1_000_full");
        let gore_head = drawable_word("goreh_mr1_003");
        let head = drawable_word("head_mr1_base_000_m_full");
        let catalogue = PedCatalogue {
            asset_lists: vec![vec![kit(10, shirt), kit(11, gore_head), kit(12, head)]],
            set_lists: vec![vec![
                SetKit {
                    id: 100,
                    template_name: 0,
                    scale: 0.0,
                    members: vec![
                        SetMember { kit: 10, state: 1 },
                        SetMember { kit: 11, state: 1 },
                    ],
                    tags: char_tags.clone(),
                },
                SetKit {
                    id: 200,
                    template_name: 0,
                    scale: 0.0,
                    members: vec![
                        SetMember { kit: 10, state: 1 },
                        SetMember { kit: 12, state: 1 },
                    ],
                    tags: char_tags,
                },
            ]],
        };
        let model = |name: &str| crate::state::Gta6Model {
            name: name.to_string(),
            archive: PathBuf::new(),
            offset: 0,
        };
        let m_shirt = model("tshirt_mr1_000_full");
        let m_head = model("head_mr1_base_000_m_full");
        let models = std::collections::HashMap::from([(shirt, &m_shirt), (head, &m_head)]);
        let picked = pick_character(&catalogue, &models).expect("a character is picked");
        assert_eq!(picked.id, 200);
    }

    #[test]
    fn kit_look_faces_humans_and_uses_three_quarter_camera_for_animals() {
        assert_eq!(kit_look(PedKind::Male), HUMAN_PED_LOOK);
        assert_eq!(kit_look(PedKind::Female), HUMAN_PED_LOOK);
        assert_eq!(kit_look(PedKind::Other), ANIMAL_PED_LOOK);
        assert_ne!(HUMAN_PED_LOOK[0], ANIMAL_PED_LOOK[0]);
    }
}
