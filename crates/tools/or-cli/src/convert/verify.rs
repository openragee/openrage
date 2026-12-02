use std::fs;
use std::path::Path;

use serde_json::{json, Value};

use or_io::container::resource::ResourceType;
use or_io::decl::{Gen8, Gen9};
use or_io::distant_lights::DistantLights;
use or_io::gta5::data::water::CWaterData;
use or_io::gta5::drawable::DrawableTarget;
use or_io::gta5::pose_db::PoseMatcherDatabase;
use or_io::gta5::script::ScrProgram;
use or_io::gta5::shaders::fxc::{FxcArchive, GrcEffect};
use or_io::gta5::text::Gxt2;
use or_io::gta5::{
    CNavMesh, CPathRegion, CVehicleRecording, CrClipDictionary, CrFrameFilterDictionary, File,
    FwWaypointRecordingRoute, GtaDrawable, GtaFragType, PgDictionary, PhBoundAny, PtxFxList,
};
use or_io::height_map::HeightMap;
use or_io::mrf::MvNetworkDef;
use or_io::nav_precalc::NavPrecalc;
use or_io::water_map::WaterMap;
use or_io::world_blanket::WorldBlanket;

use crate::format_summary::{
    animation_count, bound_header, cloth_report, effect_names, entries_of, fragment_bones,
    has_models,
};
use crate::texture::Listing;

use super::info::{
    compact_clips, expression_summaries, filter_rows, state_machines, FilterSummary, MeshSummary,
};
use super::{dat_table_json, no_reader, print_json_doc, Subject};

/// A file's `verify --json` fields, what `verify` says of it after its kind, and its warnings.
type Verdict = (Value, String, Vec<String>);

pub(super) fn cmd_verify(path: &Path, json: bool) -> Result<(), String> {
    let data = fs::read(path).map_err(|e| format!("Failed to read file: {}", e))?;

    let resource_type = Subject::from_extension(path)
        .ok_or_else(|| format!("Unknown file type: {}", path.display()))?;

    if json {
        let mut doc = serde_json::Map::new();
        doc.insert("file".into(), json!(path.display().to_string()));
        doc.insert("type".into(), json!(resource_type.name()));
        doc.insert("size".into(), json!(data.len()));
        let verified = verify(resource_type, path, &data, false);
        match &verified {
            Ok(stats) => {
                doc.insert("valid".into(), json!(true));
                if let Value::Object(s) = stats {
                    doc.extend(s.clone());
                }
                if let Some(fixups) = fixup_summary(path, &data) {
                    doc.insert("fixups".into(), fixups);
                }
            }
            Err(e) => {
                doc.insert("valid".into(), json!(false));
                doc.insert("error".into(), json!(e));
            }
        }
        print_json_doc(&Value::Object(doc));
        return verified.map(|_| ());
    }

    println!("Verifying: {}", path.display());
    println!("Type: {}", resource_type.name());
    println!("Size: {} bytes", data.len());

    verify(resource_type, path, &data, true)?;

    if let Ok(report) = crate::fixups::scan_bytes(path, &data) {
        if report.is_clean() {
            println!("  OK - no aliased geometry buffers, no page over the game's limit");
        }
        if !report.aliased_blocks.is_empty() {
            println!(
                "  WARNING - {} aliased geometry block(s); the game would reject this file",
                report.aliased_blocks.len()
            );
            for block in &report.aliased_blocks {
                println!("    {block}");
            }
            println!("    Repair with: openrage-cli convert repair <in> <out>");
        }
        for page in &report.oversized_pages {
            println!("  WARNING - {page}; the game would reject this file");
        }
        if !report.oversized_pages.is_empty() {
            println!("    Repair with: openrage-cli convert repair <in> <out> --drop-copies");
        }
    }

    println!();
    println!("Verification passed!");

    Ok(())
}

fn fixup_summary(path: &Path, data: &[u8]) -> Option<Value> {
    let report = crate::fixups::scan_bytes(path, data).ok()?;
    Some(json!({
        "clean": report.is_clean(),
        "aliasedBlocks": report.aliased_blocks.len(),
        "oversizedPages": report.oversized_pages.iter().map(|p| p.to_string()).collect::<Vec<_>>(),
        "blocks": report
            .aliased_blocks
            .iter()
            .map(|b| json!({
                "sourceAddress": format!("{:#X}", b.source_address),
                "kind": b.kind.to_string(),
                "sites": b.sites.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            }))
            .collect::<Vec<_>>(),
    }))
}

/// What `verify` reports of a file, as `--json` prints it; with `text`, also printed for a person.
pub(super) fn verify(
    subject: Subject,
    path: &Path,
    data: &[u8],
    text: bool,
) -> Result<Value, String> {
    let target = subject.target(data);
    let (mut stats, said, warnings) = if target.is_gen9() {
        verify_at::<Gen9>(subject, path, data)?
    } else {
        verify_at::<Gen8>(subject, path, data)?
    };
    let mut label = subject.label();
    // Only an Enhanced file names its edition, so a Legacy report keeps the fields it always had.
    if target.is_gen9() {
        label = format!("{label}, {}", target.edition_label());
        if let Some(m) = stats.as_object_mut() {
            m.insert("edition".into(), json!(target.edition_label()));
        }
    }
    if text {
        println!("  OK - Valid {label} ({said})");
        for warning in &warnings {
            println!("  {warning}");
        }
    }
    Ok(stats)
}

fn parse_failed<E: std::fmt::Display>(e: E) -> String {
    format!("Parse failed: {e}")
}

fn tabled(stats: Value) -> Verdict {
    let said = stats.to_string();
    (stats, said, Vec::new())
}

/// [`verify`] at the target `T` the file's RSC7 version names.
fn verify_at<T: DrawableTarget>(
    subject: Subject,
    path: &Path,
    data: &[u8],
) -> Result<Verdict, String>
where
    GtaDrawable<T>: File,
    PgDictionary<GtaDrawable<T>>: File,
    GtaFragType<T>: File,
    PtxFxList<T>: File,
{
    match subject {
        Subject::Resource(rt) => verify_resource::<T>(rt, path, data),
        Subject::Gxt2 => {
            let entries = Gxt2::from_bytes(data).map_err(parse_failed)?.len();
            Ok((
                json!({ "entries": entries }),
                format!("{entries} entries"),
                Vec::new(),
            ))
        }
        Subject::Fxc => verify_fxc(data),
        Subject::Ypdb => verify_ypdb(data),
        Subject::HeightMap => {
            let map = HeightMap::from_bytes(data).map_err(parse_failed)?;
            Ok(tabled(
                json!({ "columns": map.num_cols, "rows": map.num_rows }),
            ))
        }
        Subject::DistantLights => {
            let lights = DistantLights::from_bytes(data).map_err(parse_failed)?;
            Ok(tabled(
                json!({ "points": lights.points.len(), "groups": lights.groups.len() }),
            ))
        }
        Subject::WaterMap => {
            let map = WaterMap::from_bytes(data).map_err(parse_failed)?;
            Ok(tabled(
                json!({ "columns": map.num_tile_cols, "rows": map.num_tile_rows() }),
            ))
        }
        Subject::WaterData => {
            let water = CWaterData::open(data).map_err(parse_failed)?;
            Ok(tabled(json!({
                "waterQuads": water.water_quads.len(),
                "calmingQuads": water.calming_quads.len(),
                "waveQuads": water.wave_quads.len(),
            })))
        }
        Subject::WorldBlanket => {
            let blanket = WorldBlanket::from_bytes(data).map_err(parse_failed)?;
            Ok(tabled(json!({ "side": blanket.side() })))
        }
        Subject::NavPrecalc => {
            let precalc = NavPrecalc::from_bytes(data).map_err(parse_failed)?;
            Ok(tabled(
                json!({ "cells": precalc.cells.len(), "bitsBytes": precalc.bits.len() }),
            ))
        }
        Subject::Mrf => {
            let network = MvNetworkDef::from_bytes(data).map_err(parse_failed)?;
            Ok(tabled(json!({
                "nodes": network.nodes.len(),
                "stateMachines": state_machines(&network).len(),
            })))
        }
        Subject::CacheFile | Subject::SocialClubMetadata | Subject::AudioWorldSectors => {
            Ok(tabled(dat_table_json(subject, data).map_err(parse_failed)?))
        }
    }
}

fn verify_resource<T: DrawableTarget>(
    rt: ResourceType,
    path: &Path,
    data: &[u8],
) -> Result<Verdict, String>
where
    GtaDrawable<T>: File,
    PgDictionary<GtaDrawable<T>>: File,
    GtaFragType<T>: File,
    PtxFxList<T>: File,
{
    match rt {
        ResourceType::Ytd => verify_ytd(path, data),
        ResourceType::Ydr => verify_ydr::<T>(data),
        ResourceType::Ydd => verify_ydd::<T>(data),
        ResourceType::Yft => verify_yft::<T>(data),
        ResourceType::Ypt => verify_ypt::<T>(data),
        ResourceType::Ybn => verify_ybn(data),
        ResourceType::Ynd => verify_ynd(data),
        ResourceType::Yld => verify_yld(data),
        ResourceType::Ycd => verify_ycd(data),
        ResourceType::Yed => verify_yed(data),
        ResourceType::Ybd => verify_ybd(data),
        ResourceType::Ynv => verify_ynv(data),
        ResourceType::Yfd => verify_yfd(data),
        ResourceType::Yvr => verify_yvr(data),
        ResourceType::Ywr => verify_ywr(data),
        ResourceType::Ysc => verify_ysc(data),
        ResourceType::Ypm => Err(no_reader(Subject::Resource(ResourceType::Ypm))),
    }
}

fn verify_ytd(path: &Path, data: &[u8]) -> Result<Verdict, String> {
    let dict = Listing::from_bytes(path, data).map_err(parse_failed)?;
    let n = dict.textures().len();
    Ok((
        json!({ "textures": n }),
        format!("{n} textures"),
        Vec::new(),
    ))
}

fn verify_ydr<T: DrawableTarget>(data: &[u8]) -> Result<Verdict, String>
where
    GtaDrawable<T>: File,
{
    let d = GtaDrawable::<T>::from_bytes(data).map_err(parse_failed)?;
    let geometry = has_models(&d);
    Ok((
        json!({ "name": d.name, "hasGeometry": geometry }),
        format!("name: {}, has_geometry: {geometry}", d.name),
        Vec::new(),
    ))
}

fn verify_ydd<T: DrawableTarget>(data: &[u8]) -> Result<Verdict, String>
where
    PgDictionary<GtaDrawable<T>>: File,
{
    let dict = PgDictionary::<GtaDrawable<T>>::from_bytes(data).map_err(parse_failed)?;
    let drawables = entries_of(&dict).count();
    let with_geometry = entries_of(&dict).filter(|(_, d)| has_models(d)).count();
    Ok((
        json!({ "drawables": drawables, "withGeometry": with_geometry }),
        format!("{drawables} drawables, {with_geometry} with geometry"),
        Vec::new(),
    ))
}

fn verify_yft<T: DrawableTarget>(data: &[u8]) -> Result<Verdict, String>
where
    GtaFragType<T>: File,
{
    let frag = GtaFragType::<T>::from_bytes(data).map_err(parse_failed)?;
    let drawables = frag.drawables().len();
    let bones = fragment_bones(&frag);
    let children = frag.child_count();
    Ok((
        json!({
            "name": frag.tune_name,
            "drawables": drawables,
            "bones": bones,
            "physicsChildren": children,
        }),
        format!(
            "name: {}, drawables: {drawables}, bones: {bones}, physics children: {children}",
            frag.tune_name
        ),
        Vec::new(),
    ))
}

fn verify_ypt<T: DrawableTarget>(data: &[u8]) -> Result<Verdict, String>
where
    PtxFxList<T>: File,
{
    let list = PtxFxList::<T>::from_bytes(data).map_err(parse_failed)?;
    let effects = effect_names(&list).len();
    let textures = list.texture_dict.as_ref().map_or(0, |d| d.entries.len());
    let drawables = list.model_dict.as_ref().map_or(0, |d| d.entries.len());
    Ok((
        json!({ "effects": effects, "textures": textures, "drawables": drawables }),
        format!("{effects} effects, textures: {textures}, drawables: {drawables}"),
        Vec::new(),
    ))
}

fn verify_ybn(data: &[u8]) -> Result<Verdict, String> {
    let bound = PhBoundAny::from_bytes(data).map_err(parse_failed)?;
    let kind = format!("{:?}", bound_header(&bound).r#type);
    Ok((
        json!({ "boundType": kind }),
        format!("type: {kind}"),
        Vec::new(),
    ))
}

fn verify_ynd(data: &[u8]) -> Result<Verdict, String> {
    let region = CPathRegion::from_bytes(data).map_err(parse_failed)?;
    // The reader does not run these checks; only a write does.
    checked(data, or_io::gta5::path_region::validate)?;
    let nodes = region.nodes.len();
    let links = region.links.len();
    let junctions = region.virtual_junctions.len();
    Ok((
        json!({ "nodes": nodes, "links": links, "junctions": junctions }),
        format!("{nodes} nodes, {links} links, {junctions} junctions"),
        Vec::new(),
    ))
}

fn verify_yld(data: &[u8]) -> Result<Verdict, String> {
    let r = cloth_report(data).map_err(parse_failed)?;
    Ok((
        json!({
            "cloths": r.entry_count,
            "vertices": r.total_vertices(),
            "edges": r.total_edges(),
            "warnings": r.diagnostics.len(),
        }),
        format!(
            "{} cloth, {} vertices, {} constraints",
            r.entry_count,
            r.total_vertices(),
            r.total_edges()
        ),
        (r.diagnostics.messages().iter())
            .map(|finding| format!("WARN - {finding}"))
            .collect(),
    ))
}

fn verify_ycd(data: &[u8]) -> Result<Verdict, String> {
    let dict = CrClipDictionary::from_bytes(data).map_err(parse_failed)?;
    checked(data, or_io::gta5::clip_dict::validate)?;
    let clips = or_anim::clip::clips(&dict).count();
    let animations = animation_count(&dict);
    let buckets = dict.clips.hash.len();
    let compact = compact_clips(&dict);
    Ok((
        json!({ "clips": clips, "animations": animations, "buckets": buckets }),
        format!("{clips} clips, {animations} animations, {buckets} hash buckets"),
        (compact > 0)
            .then(|| format!("WARN - {compact} clip(s) use compact blocks and cannot be decoded"))
            .into_iter()
            .collect(),
    ))
}

fn verify_yed(data: &[u8]) -> Result<Verdict, String> {
    let summaries = expression_summaries(data).map_err(parse_failed)?;
    let streams: usize = summaries.iter().map(|s| s.stream_count).sum();
    let tracks: usize = summaries.iter().map(|s| s.track_count).sum();
    // The engine allocates one scratch buffer of this size per
    // expression, so a stream longer than the declared maximum
    // overruns it at evaluation time rather than at load.
    let warnings: Vec<String> = (summaries.iter())
        .filter(|s| s.longest_stream > s.declared_max_stream_size as usize)
        .map(|s| {
            format!(
                "WARN - {}: a program is {} bytes and max_stream_size is {}",
                s.short_name, s.longest_stream, s.declared_max_stream_size
            )
        })
        .collect();
    Ok((
        json!({ "expressions": summaries.len(), "streams": streams, "tracks": tracks }),
        format!("{} expressions, {streams} programs", summaries.len()),
        warnings,
    ))
}

fn verify_ybd(data: &[u8]) -> Result<Verdict, String> {
    let dict = PgDictionary::<PhBoundAny>::from_bytes(data).map_err(parse_failed)?;
    // The engine binary-searches the key table, so an unsorted one
    // loads and reports bounds it holds as absent.
    let unsorted = dict.codes.windows(2).any(|w| w[0] > w[1]);
    Ok((
        json!({ "bounds": dict.entries.len() }),
        format!("{} bounds", dict.entries.len()),
        (unsorted.then(|| "WARNING: keys are not ascending; lookups will miss".to_string()))
            .into_iter()
            .collect(),
    ))
}

fn verify_ynv(data: &[u8]) -> Result<Verdict, String> {
    let mesh = CNavMesh::from_bytes(data).map_err(parse_failed)?;
    // The reader does not run these checks; only a write does.
    checked(data, or_io::gta5::navmesh::validate)?;
    let s = MeshSummary::of(&mesh);
    Ok((
        json!({ "vertices": s.vertices, "polys": s.polys, "indices": s.indices }),
        format!(
            "{} polygons, {} vertices, {} indices",
            s.polys, s.vertices, s.indices
        ),
        Vec::new(),
    ))
}

fn verify_yfd(data: &[u8]) -> Result<Verdict, String> {
    let dict = CrFrameFilterDictionary::from_bytes(data).map_err(parse_failed)?;
    let rows: Vec<FilterSummary> = filter_rows(&dict).collect();
    let entries: usize = rows.iter().map(|s| s.entry_count).sum();
    // The engine binary-searches the entry table, so an unsorted one
    // loads and masks the wrong bones.
    let warnings: Vec<String> = (rows.iter())
        .filter(|s| !s.entries_sorted)
        .map(|s| format!("WARN - {:#010X}: entry table is not sorted", s.name_hash))
        .collect();
    Ok((
        json!({ "filters": dict.entries.len(), "entries": entries }),
        format!("{} filters, {entries} entries", dict.entries.len()),
        warnings,
    ))
}

fn verify_yvr(data: &[u8]) -> Result<Verdict, String> {
    let recording = CVehicleRecording::from_bytes(data).map_err(parse_failed)?;
    let frames = recording.states.len();
    Ok((
        json!({ "frames": frames }),
        format!("{frames} frames"),
        Vec::new(),
    ))
}

fn verify_ywr(data: &[u8]) -> Result<Verdict, String> {
    let route = FwWaypointRecordingRoute::from_bytes(data).map_err(parse_failed)?;
    let waypoints = route.waypoints.len();
    Ok((
        json!({ "waypoints": waypoints }),
        format!("{waypoints} waypoints"),
        Vec::new(),
    ))
}

fn verify_ysc(data: &[u8]) -> Result<Verdict, String> {
    let program = ScrProgram::from_bytes(data).map_err(parse_failed)?;
    Ok((
        json!({
            "name": program.name,
            "codeLength": program.code_length,
            "statics": program.statics.len(),
            "natives": program.natives.len(),
            "strings": program.strings.len(),
        }),
        format!(
            "name: {}, {} bytes of code, {} native call(s)",
            program.name,
            program.code_length,
            program.natives.len()
        ),
        Vec::new(),
    ))
}

fn verify_fxc(data: &[u8]) -> Result<Verdict, String> {
    let effect = GrcEffect::parse(data).map_err(parse_failed)?;
    let archive = FxcArchive::parse(data).map_err(|e| format!("Scan failed: {}", e))?;
    // A `.fxc` carries no table of contents, so the only thing that
    // says the parse landed on the right fields is that it consumed
    // the file exactly.
    let warnings = match GrcEffect::trailing_bytes(data) {
        Ok(0) => Vec::new(),
        Ok(n) => vec![format!("WARN - {n} byte(s) past the end of the effect")],
        Err(e) => vec![format!("WARN - could not measure the consume: {e}")],
    };
    Ok((
        json!({
            "programs": effect.programs.len(),
            "variables": effect.variables.len(),
            "dxbcBlobs": archive.len(),
        }),
        format!(
            "{} programs, {} variables, {} DXBC blobs",
            effect.programs.len(),
            effect.variables.len(),
            archive.len()
        ),
        warnings,
    ))
}

fn verify_ypdb(data: &[u8]) -> Result<Verdict, String> {
    let db = PoseMatcherDatabase::from_bytes(data).map_err(parse_failed)?;
    Ok((
        json!({
            "samples": db.samples.len(),
            "points": db.point_count(),
            "boneTags": db.bone_tags.len(),
        }),
        format!(
            "{} samples, {} cloud points, {} bone tags",
            db.samples.len(),
            db.point_count(),
            db.bone_tags.len()
        ),
        Vec::new(),
    ))
}

/// A format's structural checks over a file's own pages, which an open does not run.
fn checked<E: std::fmt::Display>(
    data: &[u8],
    check: impl FnOnce(or_io::desc::Image<'_>, usize) -> Result<(), E>,
) -> Result<(), String> {
    let (pages, virtual_size) = crate::pages(data)?;
    check(or_io::desc::Image::new(pages.bytes(), virtual_size), 0)
        .map_err(|e| format!("Validation failed: {e}"))
}
