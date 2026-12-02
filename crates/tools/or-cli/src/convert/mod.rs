use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tracing::error;

use or_io::audio_world_sectors::{AudSector, AudioWorldSectors};
use or_io::cache_loader::CacheFile;
use or_io::container::resource::ResourceType;
use or_io::decl::{Gen8, Gen9};
use or_io::distant_lights::DistantLights;
use or_io::gta5::data::water::CWaterData;
use or_io::gta5::drawable::DrawableTarget;
use or_io::gta5::pose_db::PoseMatcherDatabase;
use or_io::gta5::text::Gxt2;
use or_io::gta5::{
    CNavMesh, CPathRegion, CVehicleRecording, CharacterCloth, CrClipDictionary,
    CrExpressionsDictionary, CrFrameFilterDictionary, File, FwWaypointRecordingRoute, GtaDrawable,
    GtaFragType, PgDictionary, PhBoundAny, PtxFxList,
};
use or_io::height_map::HeightMap;
use or_io::mrf::MvNetworkDef;
use or_io::nav_precalc::NavPrecalc;
use or_io::social_club_metadata::SocialClubMetadata;
use or_io::water_map::WaterMap;
use or_io::world_blanket::WorldBlanket;
use or_io::Generation;

use crate::format_summary::{
    animation_count, bound_header, effect_names, entries_of, fragment_bones, has_models,
};
use crate::texture::Listing;

mod batch;
mod info;
mod reencode;
mod repair;
mod verify;

// A `ResourceType`, or a format with no RSC7 header and so no version, no
// generation and no paged layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Subject {
    Resource(ResourceType),
    Gxt2,
    Ypdb,
    Fxc,
    HeightMap,
    DistantLights,
    WaterMap,
    WaterData,
    WorldBlanket,
    NavPrecalc,
    Mrf,
    CacheFile,
    SocialClubMetadata,
    AudioWorldSectors,
}

impl Subject {
    pub(super) fn from_extension(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();
        if name.ends_with(".dat") {
            if name.starts_with("heightmap") {
                return Some(Self::HeightMap);
            }
            if name.starts_with("distantlights") {
                return Some(Self::DistantLights);
            }
            if name.starts_with("waterheight") {
                return Some(Self::WaterMap);
            }
            if name.starts_with("worldblanket") {
                return Some(Self::WorldBlanket);
            }
            if name.starts_with("navprecalc") {
                return Some(Self::NavPrecalc);
            }
            if name.ends_with("_cache_y.dat") {
                return Some(Self::CacheFile);
            }
            if name == "metadata.dat" {
                return Some(Self::SocialClubMetadata);
            }
            if name == "audioworldsectorsinfo.dat" {
                return Some(Self::AudioWorldSectors);
            }
        }
        if or_io::gta5::data::water::is_water_file(&name) {
            return Some(Self::WaterData);
        }
        let extension = path.extension().and_then(OsStr::to_str)?;
        if extension.eq_ignore_ascii_case("gxt2") {
            return Some(Self::Gxt2);
        }
        if extension.eq_ignore_ascii_case("ypdb") {
            return Some(Self::Ypdb);
        }
        if extension.eq_ignore_ascii_case("fxc") {
            return Some(Self::Fxc);
        }
        if extension.eq_ignore_ascii_case("mrf") {
            return Some(Self::Mrf);
        }
        ResourceType::from_extension(extension).map(Self::Resource)
    }

    pub(super) fn as_resource(self) -> Option<ResourceType> {
        match self {
            Self::Resource(resource) => Some(resource),
            Self::Gxt2 | Self::Ypdb | Self::Fxc | Self::HeightMap | Self::DistantLights => None,
            Self::WaterMap | Self::WorldBlanket | Self::NavPrecalc | Self::Mrf => None,
            Self::WaterData => None,
            Self::CacheFile | Self::SocialClubMetadata | Self::AudioWorldSectors => None,
        }
    }

    /// The target `data`'s own RSC7 version names; Legacy for a format with no RSC7 header.
    pub(super) fn target(self, data: &[u8]) -> Generation {
        self.as_resource()
            .map_or(Generation::Gen8, |r| crate::target_of_resource(r, data))
    }

    /// What `verify` calls the format in its `OK` line.
    pub(super) fn label(self) -> String {
        match self {
            Self::Resource(resource) => resource.extension().to_uppercase(),
            Self::Gxt2 => "GXT2".to_string(),
            Self::Ypdb => "YPDB".to_string(),
            Self::Fxc => "FXC".to_string(),
            other => other.name(),
        }
    }

    pub(super) fn name(&self) -> String {
        match self {
            Self::Resource(resource) => {
                format!("{} ({})", resource, resource.description())
            }
            Self::Gxt2 => "GXT2 (Global Text Table)".to_string(),
            Self::Ypdb => "YPDB (Pose matcher database)".to_string(),
            Self::Fxc => "FXC (Shader effect archive)".to_string(),
            Self::HeightMap => "Height map (terrain height grid)".to_string(),
            Self::DistantLights => "Distant lights (far traffic and street lights)".to_string(),
            Self::WaterMap => "Water height map (river, lake and pool tiles)".to_string(),
            Self::WaterData => "Water (water, calming and wave quads)".to_string(),
            Self::WorldBlanket => "World blanket (a square grid of 16-bit cells)".to_string(),
            Self::NavPrecalc => "Nav precalc (NAVP cells and a BITS block)".to_string(),
            Self::Mrf => "MRF (Move network definition)".to_string(),
            Self::CacheFile => "Cache file (streaming store extents)".to_string(),
            Self::SocialClubMetadata => "Social Club metadata (metadata.dat)".to_string(),
            Self::AudioWorldSectors => "Audio world sectors (100 x 100 grid)".to_string(),
        }
    }
}

/// The refusal for a format OpenRage reads and never writes: a `.fxc` is
/// `fxc.exe`'s output, which `or-shader-tool` bakes rather than rewrites, and
/// nothing here authors `.ysc` bytecode. Not "no reader": the reader produced
/// the report the caller just saw.
pub(super) fn no_writer(subject: Subject) -> String {
    format!(
        "{}: OpenRage reads this and does not write it",
        subject.name()
    )
}

pub(super) fn no_reader(subject: Subject) -> String {
    format!(
        "{}: recognised, but OpenRage cannot read it yet",
        subject.name()
    )
}

pub(super) fn print_json_doc(doc: &Value) {
    match serde_json::to_string_pretty(doc) {
        Ok(s) => println!("{s}"),
        Err(e) => eprintln!("Error: serialize: {e}"),
    }
}

/// A cache file's, `metadata.dat`'s or the audio sector grid's summary.
pub(super) fn dat_table_json(subject: Subject, data: &[u8]) -> Result<Value, String> {
    match subject {
        Subject::CacheFile => {
            let cache = CacheFile::from_bytes(data).map_err(|e| e.to_string())?;
            Ok(json!({
                "version": cache.version,
                "fileDates": cache.file_dates.len(),
                "mapDataStore": cache.map_data_store.len(),
                "interiorProxies": cache.interior_proxies.len(),
                "boundsStore": cache.bounds_store.len(),
            }))
        }
        Subject::SocialClubMetadata => {
            let metadata = SocialClubMetadata::from_bytes(data).map_err(|e| e.to_string())?;
            Ok(json!({
                "formatWord": metadata.format_word,
                "built": metadata.built,
                "bodyBytes": metadata.body.len(),
            }))
        }
        Subject::AudioWorldSectors => {
            let grid = AudioWorldSectors::from_bytes(data).map_err(|e| e.to_string())?;
            let count = |f: fn(&AudSector) -> bool| grid.sectors.iter().filter(|s| f(s)).count();
            Ok(json!({
                "sectors": grid.sectors.len(),
                "waterSectors": count(|s| s.is_water_sector),
                "withBuildings": count(|s| s.num_buildings != 0),
                "withTrees": count(|s| s.num_trees != 0),
                "withHighwayNodes": count(|s| s.num_highway_nodes != 0),
            }))
        }
        other => Err(format!("{} is not a .dat table", other.name())),
    }
}

/// A cache file, `metadata.dat` or the audio sector grid, opened and saved back.
pub(super) fn resave_dat_table(subject: Subject, data: &[u8]) -> Result<Vec<u8>, String> {
    match subject {
        Subject::CacheFile => CacheFile::from_bytes(data).and_then(|c| c.to_bytes()),
        Subject::SocialClubMetadata => {
            SocialClubMetadata::from_bytes(data).and_then(|m| m.to_bytes())
        }
        Subject::AudioWorldSectors => {
            AudioWorldSectors::from_bytes(data).and_then(|g| g.to_bytes())
        }
        other => return Err(format!("{} is not a .dat table", other.name())),
    }
    .map_err(|e| e.to_string())
}

fn cmd_convert(input: &Path, output: &Path) -> Result<(), String> {
    let t_total = Instant::now();

    let t0 = Instant::now();
    let input_data = fs::read(input).map_err(|e| format!("Failed to read input: {}", e))?;

    let resource_type = Subject::from_extension(input)
        .ok_or_else(|| format!("Unknown input file type: {}", input.display()))?;

    if let Some(out_type) = Subject::from_extension(output) {
        if out_type != resource_type {
            return Err(format!(
                "Output type ({:?}) must match input type ({:?})",
                out_type, resource_type
            ));
        }
    }

    println!("Converting: {} -> {}", input.display(), output.display());
    println!("Type: {}", resource_type.name());
    let t_read_file = t0.elapsed();
    println!("Input size: {} bytes", input_data.len());

    let enhanced = resource_type.target(&input_data).is_gen9();
    let output_data = match resource_type {
        Subject::Resource(ResourceType::Ytd) => convert_ytd(input, &input_data)?,
        Subject::Resource(ResourceType::Ydr) if enhanced => convert_ydr::<Gen9>(&input_data)?,
        Subject::Resource(ResourceType::Ydr) => convert_ydr::<Gen8>(&input_data)?,
        Subject::Resource(ResourceType::Ydd) if enhanced => convert_ydd::<Gen9>(&input_data)?,
        Subject::Resource(ResourceType::Ydd) => convert_ydd::<Gen8>(&input_data)?,
        Subject::Resource(ResourceType::Yft) if enhanced => convert_yft::<Gen9>(&input_data)?,
        Subject::Resource(ResourceType::Yft) => convert_yft::<Gen8>(&input_data)?,
        Subject::Resource(ResourceType::Ypt) if enhanced => convert_ypt::<Gen9>(&input_data)?,
        Subject::Resource(ResourceType::Ypt) => convert_ypt::<Gen8>(&input_data)?,
        Subject::Resource(ResourceType::Ybn) => convert_ybn(&input_data)?,
        Subject::Resource(ResourceType::Yld) => convert_yld(&input_data)?,
        Subject::Resource(ResourceType::Ycd) => convert_ycd(&input_data)?,
        Subject::Resource(ResourceType::Yed) => convert_yed(&input_data)?,
        Subject::Resource(ResourceType::Yfd) => convert_yfd(&input_data)?,
        Subject::Resource(ResourceType::Ybd) => convert_ybd(&input_data)?,
        Subject::Resource(ResourceType::Ynd) => CPathRegion::from_bytes(&input_data)
            .map_err(|e| format!("Failed to parse YND: {}", e))?
            .to_bytes()
            .map_err(|e| format!("Failed to write YND: {}", e))?,
        Subject::Resource(ResourceType::Ynv) => CNavMesh::from_bytes(&input_data)
            .map_err(|e| format!("Failed to parse YNV: {}", e))?
            .to_bytes()
            .map_err(|e| format!("Failed to write YNV: {}", e))?,
        Subject::Resource(ResourceType::Yvr) => CVehicleRecording::from_bytes(&input_data)
            .map_err(|e| format!("Failed to parse YVR: {}", e))?
            .to_bytes()
            .map_err(|e| format!("Failed to write YVR: {}", e))?,
        Subject::Resource(ResourceType::Ywr) => FwWaypointRecordingRoute::from_bytes(&input_data)
            .map_err(|e| format!("Failed to parse YWR: {}", e))?
            .to_bytes()
            .map_err(|e| format!("Failed to write YWR: {}", e))?,
        unread @ Subject::Resource(ResourceType::Ypm) => {
            return Err(no_reader(unread));
        }
        Subject::Gxt2 => convert_gxt2(input, &input_data)?,
        Subject::Ypdb => convert_ypdb(input, &input_data)?,
        Subject::HeightMap => HeightMap::from_bytes(&input_data)
            .and_then(|map| map.to_bytes())
            .map_err(|e| e.to_string())?,
        Subject::DistantLights => DistantLights::from_bytes(&input_data)
            .and_then(|lights| lights.to_bytes())
            .map_err(|e| e.to_string())?,
        Subject::WaterMap => WaterMap::from_bytes(&input_data)
            .and_then(|map| map.to_bytes())
            .map_err(|e| e.to_string())?,
        Subject::WaterData => CWaterData::open(&input_data)
            .and_then(|water| water.save())
            .map_err(|e| e.to_string())?,
        Subject::WorldBlanket => WorldBlanket::from_bytes(&input_data)
            .and_then(|blanket| blanket.to_bytes())
            .map_err(|e| e.to_string())?,
        Subject::NavPrecalc => NavPrecalc::from_bytes(&input_data)
            .and_then(|precalc| precalc.to_bytes())
            .map_err(|e| e.to_string())?,
        Subject::Mrf => MvNetworkDef::from_bytes(&input_data)
            .and_then(|network| network.to_bytes())
            .map_err(|e| e.to_string())?,
        Subject::CacheFile | Subject::SocialClubMetadata | Subject::AudioWorldSectors => {
            resave_dat_table(resource_type, &input_data)?
        }
        // ⚠ `.ysc` reads and has no writer, deliberately: nothing here can
        // author bytecode, so a writer would only echo what the reader just
        // read. See `or_io::gta5::script`.
        readonly @ (Subject::Fxc | Subject::Resource(ResourceType::Ysc)) => {
            return Err(no_writer(readonly))
        }
    };

    println!("Output size: {} bytes", output_data.len());

    let size_diff = output_data.len() as i64 - input_data.len() as i64;
    let size_pct = (output_data.len() as f64 / input_data.len() as f64) * 100.0;
    println!(
        "Size difference: {:+} bytes ({:.1}% of original)",
        size_diff, size_pct
    );

    let t0 = Instant::now();
    fs::write(output, &output_data).map_err(|e| format!("Failed to write output: {}", e))?;
    let t_write_file = t0.elapsed();

    println!();
    println!("Verification: Re-reading output...");
    let t0 = Instant::now();
    verify::verify(resource_type, output, &output_data, true)?;
    let t_verify = t0.elapsed();

    println!();
    println!("Timing:");
    print_step_timing("read file", t_read_file);
    print_step_timing("write file", t_write_file);
    print_step_timing("verify", t_verify);
    print_step_timing("total", t_total.elapsed());

    println!();
    println!("Success! Output written to: {}", output.display());

    Ok(())
}

fn convert_ytd(path: &Path, data: &[u8]) -> Result<Vec<u8>, String> {
    let t0 = Instant::now();
    let dict =
        Listing::from_bytes(path, data).map_err(|e| format!("Failed to parse YTD: {}", e))?;
    let t_parse = t0.elapsed();

    tracing::info!(
        texture_count = dict.textures().len(),
        "Parsed texture dictionary"
    );

    let t_write = Instant::now();
    let output = dict
        .to_bytes()
        .map_err(|e| format!("Failed to write YTD: {}", e))?;
    let t_write = t_write.elapsed();

    print_convert_timing(Duration::ZERO, t_parse, t_write);
    Ok(output)
}

fn convert_ydr<T: DrawableTarget>(data: &[u8]) -> Result<Vec<u8>, String>
where
    GtaDrawable<T>: File,
{
    let t0 = Instant::now();
    let drawable =
        GtaDrawable::<T>::from_bytes(data).map_err(|e| format!("Failed to parse YDR: {}", e))?;
    let t_parse = t0.elapsed();

    tracing::info!(name = %drawable.name, has_geometry = has_models(&drawable), "Parsed drawable");

    let t_write = Instant::now();
    let output = drawable
        .to_bytes()
        .map_err(|e| format!("Failed to write YDR: {}", e))?;
    let t_write = t_write.elapsed();

    print_convert_timing(Duration::ZERO, t_parse, t_write);
    Ok(output)
}

fn convert_ydd<T: DrawableTarget>(data: &[u8]) -> Result<Vec<u8>, String>
where
    PgDictionary<GtaDrawable<T>>: File,
{
    let t0 = Instant::now();
    let dict = PgDictionary::<GtaDrawable<T>>::from_bytes(data)
        .map_err(|e| format!("Failed to parse YDD: {}", e))?;
    let t_parse = t0.elapsed();

    tracing::info!(
        drawable_count = dict.entries.len(),
        with_geometry = entries_of(&dict).filter(|(_, d)| has_models(d)).count(),
        "Parsed drawable dictionary"
    );

    let t_write = Instant::now();
    let output = dict
        .to_bytes()
        .map_err(|e| format!("Failed to write YDD: {}", e))?;
    let t_write = t_write.elapsed();

    print_convert_timing(Duration::ZERO, t_parse, t_write);
    Ok(output)
}

fn convert_yft<T: DrawableTarget>(data: &[u8]) -> Result<Vec<u8>, String>
where
    GtaFragType<T>: File,
{
    let t0 = Instant::now();
    let frag =
        GtaFragType::<T>::from_bytes(data).map_err(|e| format!("Failed to parse YFT: {}", e))?;
    let t_parse = t0.elapsed();

    tracing::info!(
        name = %frag.tune_name,
        drawables = frag.drawables().len(),
        bones = fragment_bones(&frag),
        physics_children = frag.child_count(),
        "Parsed fragment"
    );

    let t_write = Instant::now();
    let output = frag
        .to_bytes()
        .map_err(|e| format!("Failed to write YFT: {}", e))?;
    let t_write = t_write.elapsed();

    print_convert_timing(Duration::ZERO, t_parse, t_write);
    Ok(output)
}

fn convert_ybn(data: &[u8]) -> Result<Vec<u8>, String> {
    let t0 = Instant::now();
    let bound = PhBoundAny::from_bytes(data).map_err(|e| format!("Failed to parse YBN: {}", e))?;
    let t_parse = t0.elapsed();

    tracing::info!(
        bound_type = ?bound_header(&bound).r#type,
        "Parsed physics bound"
    );

    let t_write = Instant::now();
    let output = bound
        .to_bytes()
        .map_err(|e| format!("Failed to write YBN: {}", e))?;
    let t_write = t_write.elapsed();

    print_convert_timing(Duration::ZERO, t_parse, t_write);
    Ok(output)
}

fn convert_yld(data: &[u8]) -> Result<Vec<u8>, String> {
    let t0 = Instant::now();
    let dict = PgDictionary::<CharacterCloth>::from_bytes(data)
        .map_err(|e| format!("Failed to parse YLD: {}", e))?;
    let t_parse = t0.elapsed();

    tracing::info!(cloth_count = dict.entries.len(), "Parsed cloth dictionary");

    let t_write = Instant::now();
    let output = dict
        .to_bytes()
        .map_err(|e| format!("Failed to write YLD: {}", e))?;
    let t_write = t_write.elapsed();

    print_convert_timing(Duration::ZERO, t_parse, t_write);
    Ok(output)
}

fn convert_yed(data: &[u8]) -> Result<Vec<u8>, String> {
    let t0 = Instant::now();
    let dict = CrExpressionsDictionary::from_bytes(data)
        .map_err(|e| format!("Failed to parse YED: {}", e))?;
    let t_parse = t0.elapsed();

    tracing::info!(
        expression_count = dict.entries.len(),
        "Parsed expression dictionary"
    );

    let t_write = Instant::now();
    let output = dict
        .to_bytes()
        .map_err(|e| format!("Failed to write YED: {}", e))?;
    let t_write = t_write.elapsed();

    print_convert_timing(Duration::ZERO, t_parse, t_write);
    Ok(output)
}

fn convert_yfd(data: &[u8]) -> Result<Vec<u8>, String> {
    let t0 = Instant::now();
    let dict = CrFrameFilterDictionary::from_bytes(data)
        .map_err(|e| format!("Failed to parse YFD: {}", e))?;
    let t_parse = t0.elapsed();

    tracing::info!(
        filter_count = dict.entries.len(),
        "Parsed frame filter dictionary"
    );

    let t_write = Instant::now();
    let output = dict
        .to_bytes()
        .map_err(|e| format!("Failed to write YFD: {}", e))?;
    let t_write = t_write.elapsed();

    print_convert_timing(Duration::ZERO, t_parse, t_write);
    Ok(output)
}

fn convert_ybd(data: &[u8]) -> Result<Vec<u8>, String> {
    let dict = PgDictionary::<PhBoundAny>::from_bytes(data)
        .map_err(|e| format!("Failed to parse YBD: {e}"))?;
    println!("  {} bounds", dict.entries.len());
    dict.to_bytes()
        .map_err(|e| format!("Failed to write YBD: {e}"))
}

fn convert_ypdb(_path: &Path, data: &[u8]) -> Result<Vec<u8>, String> {
    let t0 = Instant::now();
    let db = PoseMatcherDatabase::from_bytes(data)
        .map_err(|e| format!("Failed to parse YPDB: {}", e))?;
    let t_parse = t0.elapsed();

    tracing::info!(
        sample_count = db.samples.len(),
        "Parsed pose matcher database"
    );

    let t_write = Instant::now();
    let output = db
        .to_bytes()
        .map_err(|e| format!("Failed to write YPDB: {}", e))?;
    let t_write = t_write.elapsed();

    print_convert_timing(Duration::ZERO, t_parse, t_write);
    Ok(output)
}

fn convert_ycd(data: &[u8]) -> Result<Vec<u8>, String> {
    let t0 = Instant::now();
    let dict =
        CrClipDictionary::from_bytes(data).map_err(|e| format!("Failed to parse YCD: {}", e))?;
    let t_parse = t0.elapsed();

    tracing::info!(
        clip_count = or_anim::clip::clips(&dict).count(),
        animation_count = animation_count(&dict),
        "Parsed clip dictionary"
    );

    let t_write = Instant::now();
    let output = dict
        .to_bytes()
        .map_err(|e| format!("Failed to write YCD: {}", e))?;
    let t_write = t_write.elapsed();

    print_convert_timing(Duration::ZERO, t_parse, t_write);
    Ok(output)
}

fn convert_ypt<T: DrawableTarget>(data: &[u8]) -> Result<Vec<u8>, String>
where
    PtxFxList<T>: File,
{
    let t0 = Instant::now();
    let list =
        PtxFxList::<T>::from_bytes(data).map_err(|e| format!("Failed to parse YPT: {}", e))?;
    let t_parse = t0.elapsed();

    tracing::info!(
        effect_count = effect_names(&list).len(),
        has_texture_dictionary = list.texture_dict.is_some(),
        has_drawable_dictionary = list.model_dict.is_some(),
        "Parsed particle effects"
    );

    let t_write = Instant::now();
    let output = list
        .to_bytes()
        .map_err(|e| format!("Failed to write YPT: {}", e))?;
    let t_write = t_write.elapsed();

    print_convert_timing(Duration::ZERO, t_parse, t_write);
    Ok(output)
}

fn convert_gxt2(_path: &Path, data: &[u8]) -> Result<Vec<u8>, String> {
    // GXT2 is a plain binary blob (not RSC7), so there's no decompress step.
    let t0 = Instant::now();
    let table = Gxt2::from_bytes(data).map_err(|e| format!("Failed to parse GXT2: {}", e))?;
    let t_parse = t0.elapsed();

    tracing::info!(entry_count = table.len(), "Parsed global text table");

    let t_write = Instant::now();
    let output = table
        .to_bytes()
        .map_err(|e| format!("Failed to write GXT2: {}", e))?;
    let t_write = t_write.elapsed();

    print_convert_timing(Duration::ZERO, t_parse, t_write);
    Ok(output)
}

fn print_step_timing(label: &str, duration: Duration) {
    let ms = duration.as_secs_f64() * 1000.0;
    println!("  {:<14} {:>8.1}ms", label, ms);
}

fn print_convert_timing(decompress: Duration, parse: Duration, write: Duration) {
    println!("  Step timing:");
    print_step_timing("  decompress", decompress);
    print_step_timing("  parse", parse);
    print_step_timing("  serialize", write);
    print_step_timing("  subtotal", decompress + parse + write);
}

fn take_json_flag(args: &[String]) -> (bool, Vec<&String>) {
    let mut json = false;
    let rest = args
        .iter()
        .filter(|a| {
            if a.as_str() == "--json" {
                json = true;
                false
            } else {
                true
            }
        })
        .collect();
    (json, rest)
}

fn print_usage(program: &str) {
    eprintln!("RAGE Resource Tool - Load and write GTA V resource files");
    eprintln!();
    eprintln!("Usage:");
    eprintln!(
        "  {} <input> <output>         Convert/roundtrip a file",
        program
    );
    eprintln!(
        "  {} info <file> [--json]     Show file information",
        program
    );
    eprintln!(
        "  {} verify <file> [--json]   Verify file can be read",
        program
    );
    eprintln!(
        "  {} batch <dir> [options]    Roundtrip every supported file under <dir>",
        program
    );
    eprintln!(
        "  {} repair <in> <out> [--drop-copies]  Strip aliased LOD levels from a drawable; with --drop-copies also a level that copies the high one",
        program
    );
    eprintln!(
        "  {} retarget <dir> --out <dir>  Convert a folder between Legacy and Enhanced",
        program
    );
    eprintln!();
    eprintln!("Batch options:");
    eprintln!("  --ext=<a,b,...>   Only these extensions (default: all supported)");
    eprintln!("  --out <dir>       Keep converted output here (default: discard)");
    eprintln!("  --json            Machine-readable per-file results");
    eprintln!();
    eprintln!("Supported formats:");
    eprintln!("  .ytd  Texture Dictionary (v13)");
    eprintln!("  .ydr  Drawable/Model (v165)");
    eprintln!("  .ydd  Drawable Dictionary (v165)");
    eprintln!("  .yft  Fragment (v162)");
    eprintln!("  .ypt  Particle Template (v68)");
    eprintln!("  .ybn  Physics bounds (v43)");
    eprintln!("  .yld  Cloth dictionary (v8)");
    eprintln!("  .ycd  Clip dictionary (v46)");
    eprintln!("  .yed  Expression dictionary");
    eprintln!("  .yfd  Frame filter dictionary");
    eprintln!("  .ybd  Bound dictionary");
    eprintln!("  .ynd  Path node region");
    eprintln!("  .ynv  Navigation mesh");
    eprintln!("  .yvr  Vehicle recording");
    eprintln!("  .ywr  Waypoint recording");
    eprintln!("  .ysc  Script program (read only)");
    eprintln!("  .gxt2 Global text table (hash-keyed strings)");
    eprintln!("  .ypdb Pose matcher database");
    eprintln!("  .fxc  Shader effect archive (read only)");
    eprintln!("  .mrf  Move network definition");
    eprintln!("  heightmap*.dat      Terrain height map");
    eprintln!("  distantlights*.dat  Distant lights");
    eprintln!("  waterheight.dat     Water height map");
    eprintln!("  water.xml, water_*.xml  Water, calming and wave quads");
    eprintln!("  worldblanket.dat    World blanket");
    eprintln!("  navprecalc.dat      Nav precalc");
    eprintln!("  *_cache_y.dat       Cache file (map data, interior proxy and bounds extents)");
    eprintln!("  metadata.dat        Social Club metadata");
    eprintln!("  audioworldsectorsinfo.dat  Audio world sectors");
    eprintln!();
    eprintln!("Examples:");
    eprintln!("  {} original.ytd converted.ytd", program);
    eprintln!("  {} info textures.ytd", program);
    eprintln!("  {} verify particles.ypt", program);
    eprintln!("  {} batch ./corpus --ext=yft", program);
    eprintln!();
    eprintln!("Testing workflow:");
    eprintln!("  1. Extract a file from GTA V using OpenIV or CodeWalker");
    eprintln!("  2. Run: {} original.ytd converted.ytd", program);
    eprintln!("  3. Open converted.ytd in CodeWalker to verify");
    eprintln!("  4. Place in mods folder and test in GTA V");
}

pub fn run(args: &[String]) -> ExitCode {
    let program = "openrage-cli convert";

    if args.is_empty() {
        print_usage(program);
        return ExitCode::from(2);
    }

    let result = match args[0].as_str() {
        "info" => {
            let (json, rest) = take_json_flag(&args[1..]);
            let Some(file) = rest.first() else {
                eprintln!("Error: Missing file argument");
                eprintln!("Usage: {} info <file> [--json]", program);
                return ExitCode::from(2);
            };
            info::cmd_info(Path::new(file), json)
        }
        "verify" => {
            let (json, rest) = take_json_flag(&args[1..]);
            let Some(file) = rest.first() else {
                eprintln!("Error: Missing file argument");
                eprintln!("Usage: {} verify <file> [--json]", program);
                return ExitCode::from(2);
            };
            verify::cmd_verify(Path::new(file), json)
        }
        "batch" => {
            let (json, rest) = take_json_flag(&args[1..]);
            return batch::cmd_batch(&rest, json);
        }
        "as-prop" => return repair::run_as_prop(program, args),
        "retarget" => return crate::retarget::run(&args[1..]),
        "repair" => return repair::run_repair(program, args),
        "reencode" => {
            if args.len() < 2 {
                eprintln!("Error: Missing arguments");
                eprintln!(
                    "Usage: {} reencode <input.ycd> [output.ycd] [--policy raw|quantize[:bits]]",
                    program
                );
                return ExitCode::from(2);
            }
            reencode::cmd_reencode(&args[1..])
        }
        "-h" | "--help" | "help" => {
            print_usage(program);
            return ExitCode::SUCCESS;
        }
        input => {
            if args.len() < 2 {
                eprintln!("Error: Missing output argument");
                eprintln!("Usage: {} <input> <output>", program);
                return ExitCode::from(2);
            }
            cmd_convert(Path::new(input), Path::new(&args[1]))
        }
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            error!("{}", e);
            eprintln!("Error: {}", e);
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vehicle_and_a_waypoint_recording_report_convert_and_verify() {
        use or_io::gta5::{CVehicleStateEachFrame, RouteData};

        let recording = CVehicleRecording {
            states: (0..3)
                .map(|i| CVehicleStateEachFrame {
                    time_in_recording: i * 100,
                    coors_x: i as f32,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let route = FwWaypointRecordingRoute {
            waypoints: (0..4)
                .map(|i| RouteData {
                    xyz: [i as f32, 1.0, 2.0],
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };

        let dir = tempfile::tempdir().expect("tempdir");
        for (ext, bytes, key, count) in [
            ("yvr", recording.to_bytes().expect("saves"), "frameCount", 3),
            ("ywr", route.to_bytes().expect("saves"), "waypointCount", 4),
        ] {
            let path = dir.path().join(format!("a.{ext}"));
            fs::write(&path, &bytes).expect("written");
            let subject = Subject::from_extension(&path).expect("recognised");
            let reported = info::info(subject, &path, &bytes, false).expect("info reads it");
            assert_eq!(reported[key], json!(count), "{ext}: {reported}");
            info::cmd_info(&path, false).expect("info reads it");
            verify::cmd_verify(&path, false).expect("verify passes");
            assert_eq!(
                batch::roundtrip_one(subject, &path, None),
                Ok((bytes.len(), bytes.len()))
            );

            let out = dir.path().join(format!("b.{ext}"));
            cmd_convert(&path, &out).expect("convert round-trips");
            assert_eq!(fs::read(&out).expect("converted"), bytes, "{ext}");
        }
    }

    /// ⚠ An Enhanced file opened at the Legacy layout is refused, so `info`
    /// and `verify` read every drawable-bearing format at its own version's.
    #[test]
    fn an_enhanced_drawable_reports_at_its_own_layout() {
        for (ext, bytes) in [
            ("ydr", GtaDrawable::<Gen9>::default().to_bytes()),
            (
                "ydd",
                PgDictionary::<GtaDrawable<Gen9>>::default().to_bytes(),
            ),
            ("yft", GtaFragType::<Gen9>::default().to_bytes()),
            ("ypt", PtxFxList::<Gen9>::default().to_bytes()),
        ] {
            let bytes = bytes.expect("saves");
            let path = std::path::PathBuf::from(format!("a.{ext}"));
            let subject = Subject::from_extension(&path).expect("recognised");
            info::info(subject, &path, &bytes, false).expect("info reads it");
            let stats = verify::verify(subject, &path, &bytes, false).expect("verify reads it");
            assert_eq!(
                stats["edition"],
                json!(Generation::Gen9.edition_label()),
                "{ext}: {stats}"
            );
        }
    }
}
