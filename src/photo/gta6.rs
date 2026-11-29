//! The photographs of a GTA VI build: the tables a run is given, the models under a path, and what
//! a weapon's parts and a vehicle's surfaces and wheels are drawn in.

use super::*;
use crate::render::meshes::MeshUpload;

/// Read and keep the tables the run was given, each for the rest of the run.
pub(super) fn take_tables(
    layers: Option<&Path>,
    surfaces: Option<&Path>,
    wheels: Option<&Path>,
    parts: Option<&Path>,
) -> Result<(), String> {
    if let Some(file) = parts {
        let wrong = |e: String| format!("{}: {e}", file.display());
        let text = std::fs::read_to_string(file).map_err(|e| wrong(e.to_string()))?;
        let table: std::collections::HashMap<String, Vec<String>> =
            serde_json::from_str(&text).map_err(|e| wrong(e.to_string()))?;
        println!("{} weapons with the parts their records fit", table.len());
        crate::state::gta6_weapon_parts::state_parts(table);
    }
    if let Some(file) = wheels {
        let wrong = |e: String| format!("{}: {e}", file.display());
        let text = std::fs::read_to_string(file).map_err(|e| wrong(e.to_string()))?;
        let table: WheelTable = serde_json::from_str(&text).map_err(|e| wrong(e.to_string()))?;
        println!("{} models with their wheels", table.len());
        let _ = WHEELS.set(table);
    }
    if let Some(file) = surfaces {
        let table = surfaces_from(file)?;
        println!("{} models with their surfaces' colours", table.len());
        let _ = SURFACES.set(table);
    }
    if let Some(file) = layers {
        let table = layers_from(file)?;
        println!("{} part models with their layers' colours", table.len());
        let _ = LAYERS.set(table);
    }
    Ok(())
}

type WheelTable = std::collections::HashMap<String, Vec<crate::render::gta6_drawable::Wheel>>;

/// The wheels of each model `--wheels` gave, and where the build keeps each wheel model, for the run.
static WHEELS: std::sync::OnceLock<WheelTable> = std::sync::OnceLock::new();
static WHEEL_MODELS: std::sync::OnceLock<
    std::collections::HashMap<String, crate::state::Gta6Model>,
> = std::sync::OnceLock::new();

/// Where the build's wheel models are kept.
const WHEELS_UNDER: &str = "levels/americas/vehicles/vehicles_wheels/";

/// The colour of each surface id of each model `--surfaces` gave, for the run.
static SURFACES: std::sync::OnceLock<std::collections::HashMap<String, Vec<[u8; 3]>>> =
    std::sync::OnceLock::new();

/// The table a `--surfaces` file holds: `{ "<model>": [[r, g, b], ...] }`, a colour for each surface id.
fn surfaces_from(file: &Path) -> Result<std::collections::HashMap<String, Vec<[u8; 3]>>, String> {
    let wrong = |what: &str| format!("{}: {what}", file.display());
    let text = std::fs::read_to_string(file).map_err(|e| wrong(&e.to_string()))?;
    serde_json::from_str(&text).map_err(|e| wrong(&e.to_string()))
}

/// The layers of each weapon part model `--layers` gave, for the run.
static LAYERS: std::sync::OnceLock<LayerTable> = std::sync::OnceLock::new();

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
const LATER_SETTLE: Duration = Duration::from_secs(30);

/// Every model of the GTA VI build in the preferences whose path starts with `under`, photographed.
pub(super) fn photograph(
    state: &mut AppState,
    bridge: &mut RenderBridge,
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
    let models = crate::photo_timing::time("04 gta6: models", || {
        crate::state::gta6_models(&root, under, only.as_ref())
    })?;
    println!(
        "{} models under {under} in {}",
        models.len(),
        root.display()
    );
    if WHEELS.get().is_some() {
        let found = crate::state::gta6_models(&root, WHEELS_UNDER, None)?;
        println!("{} wheel models", found.len());
        let _ = WHEEL_MODELS.set(found.into_iter().map(|m| (m.name.clone(), m)).collect());
    }
    let mut settle = FIRST_SETTLE;
    for model in &models {
        let target = options.out.join(format!("{}.webp", model.name));
        if target.exists() {
            tally.kept += 1;
            continue;
        }
        let made = state.hold_gta6_model(model, &root).and_then(|id| {
            state.active_document = Some(id);
            let drawn = draw_gta6(state, bridge, id, options.size, settle);
            settle = LATER_SETTLE;
            state.let_go(&[id]);
            drawn.and_then(|image| save(&image, &target))
        });
        tally.record(&model.name, made);
    }
    Ok(())
}

/// The active GTA VI model drawn as Material, once the texture packs its maps are in are indexed
/// and open, or `limit` has passed.
///
/// ⚠ Not in Shaded: a weapon's own model is a stand-in of a hundred vertices, which is all the
/// game's programs draw of it, and its parts hold no colour map.
fn draw_gta6(
    state: &mut AppState,
    bridge: &mut RenderBridge,
    model: crate::state::DocumentId,
    size: u32,
    limit: Duration,
) -> Result<image::RgbaImage, String> {
    let until = Instant::now() + limit;
    let mut quiet = 0;
    while quiet < 2 && state.wants_texture_packs() && Instant::now() < until {
        state.poll_jobs();
        state.try_open_texture_pack();
        if state.texture_packs_indexed() > 0 && !state.texture_packs_opening() {
            quiet += 1;
        } else {
            quiet = 0;
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    draw(state, bridge, model, size)
}

/// `doc`'s meshes as a GTA VI model is drawn where the run was given tables: a weapon's parts in
/// their layers' colours, a vehicle's surfaces in theirs, and its wheels beside them.
pub(super) fn dress(state: &AppState, doc: &crate::state::Document, uploads: &mut Vec<MeshUpload>) {
    // A GTA VI weapon's parts hold no colour map: each vertex takes the colour of its material's
    // layer where the run was given them, else every part the one tone of the weapon's stand-in.
    let layered = LAYERS.get().and_then(|table| {
        crate::render::gta6_drawable::layered_parts(state, doc, &|model| table.get(model).cloned())
    });
    let parts = crate::render::gta6_drawable::parts_drawn(state, doc).is_some();
    let surfaced = (SURFACES.get().filter(|_| !parts))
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
    let fitted = (WHEELS.get().zip(WHEEL_MODELS.get()))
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
}
