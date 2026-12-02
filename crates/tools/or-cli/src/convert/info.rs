use std::fs;
use std::path::Path;

use serde_json::{json, Value};

use or_io::container::resource::{ResourceEnvelope, ResourceType, Rsc7, YBD_FILE_VERSION};
use or_io::decl::{Gen8, Gen9, Raw, View};
use or_io::distant_lights::DistantLights;
use or_io::gta5::data::water::CWaterData;
use or_io::gta5::drawable::DrawableTarget;
use or_io::gta5::pose_db::PoseMatcherDatabase;
use or_io::gta5::script::ScrProgram;
use or_io::gta5::shaders::fxc::{FxcArchive, GrcEffect};
use or_io::gta5::text::Gxt2;
use or_io::gta5::{
    CNavMesh, CNavMeshQuadTree, CPathRegion, CVehicleRecording, CrClipAny, CrClipDictionary,
    CrExpressions, CrExpressionsDictionary, CrFrameFilterAny, CrFrameFilterDictionary,
    EFrameFilterType, File, FwWaypointRecordingRoute, GtaDrawable, GtaFragType, PgDictionary,
    PhBoundAny, PtxFxList,
};
use or_io::height_map::HeightMap;
use or_io::mrf::{MvNetworkDef, NodeBody};
use or_io::nav_precalc::NavPrecalc;
use or_io::water_map::WaterMap;
use or_io::world_blanket::WorldBlanket;
use or_io::Generation;

use crate::format_summary::{
    active_lods, animation_count, bound_header, cloth_report, effect_names, entries_of,
    fragment_bones, has_models, truncate_name, YldValidation,
};
use crate::texture::Listing;

use super::{dat_table_json, no_reader, print_json_doc, Subject};

// Which edition a file came from, read from its own RSC7 header.
struct FileProvenance {
    version: Option<u32>,
    generation: Option<Generation>,
}

impl FileProvenance {
    fn detect(subject: Subject, data: &[u8]) -> Self {
        // GXT2 and other non-RSC7 formats have no resource version.
        let Ok(header) = Rsc7::peek(data) else {
            return Self {
                version: None,
                generation: None,
            };
        };
        let generation = subject
            .as_resource()
            .and_then(|rt| rt.generation_of_version(header.version()));
        Self {
            version: Some(header.version()),
            generation,
        }
    }
}

pub(super) fn cmd_info(path: &Path, json: bool) -> Result<(), String> {
    let data = fs::read(path).map_err(|e| format!("Failed to read file: {}", e))?;

    let resource_type = Subject::from_extension(path)
        .ok_or_else(|| format!("Unknown file type: {}", path.display()))?;

    let provenance = FileProvenance::detect(resource_type, &data);

    if !json {
        println!("File: {}", path.display());
        println!("Type: {}", resource_type.name());
        println!("Size: {} bytes", data.len());
        if let Some(version) = provenance.version {
            match provenance.generation {
                Some(generation) => {
                    println!(
                        "Edition: {} (version {version})",
                        generation.edition_label()
                    )
                }
                None => println!("Edition: unrecognised (version {version})"),
            }
        }
        println!();
    }

    let mut doc = info(resource_type, path, &data, !json)?;
    if json {
        if let Some(m) = doc.as_object_mut() {
            m.insert("file".into(), json!(path.display().to_string()));
            m.insert("type".into(), json!(resource_type.name()));
            m.insert("size".into(), json!(data.len()));
            if let Some(version) = provenance.version {
                m.insert("version".into(), json!(version));
            }
            if let Some(generation) = provenance.generation {
                m.insert("generation".into(), json!(generation.slug()));
                m.insert("edition".into(), json!(generation.edition_label()));
            }
        }
        print_json_doc(&doc);
    }
    Ok(())
}

/// What `info` reports of a file, as `--json` prints it; with `text`, also printed for a person.
pub(super) fn info(
    subject: Subject,
    path: &Path,
    data: &[u8],
    text: bool,
) -> Result<Value, String> {
    if subject.target(data).is_gen9() {
        info_at::<Gen9>(subject, path, data, text)
    } else {
        info_at::<Gen8>(subject, path, data, text)
    }
}

/// The refusal for a file that does not open as `what`.
fn failed_to_parse<E: std::fmt::Display>(what: &'static str) -> impl FnOnce(E) -> String {
    move |e| format!("Failed to parse {what}: {e}")
}

/// [`info`] at the target `T` the file's RSC7 version names.
fn info_at<T: DrawableTarget>(
    subject: Subject,
    path: &Path,
    data: &[u8],
    text: bool,
) -> Result<Value, String>
where
    GtaDrawable<T>: File,
    PgDictionary<GtaDrawable<T>>: File,
    GtaFragType<T>: File,
    PtxFxList<T>: File,
{
    let value = match subject {
        Subject::Resource(ResourceType::Ytd) => info_ytd(
            &Listing::from_bytes(path, data).map_err(failed_to_parse("YTD"))?,
            text,
        ),
        Subject::Resource(ResourceType::Ydr) => info_ydr(
            &GtaDrawable::<T>::from_bytes(data).map_err(failed_to_parse("YDR"))?,
            text,
        ),
        Subject::Resource(ResourceType::Ydd) => info_ydd(
            &PgDictionary::<GtaDrawable<T>>::from_bytes(data).map_err(failed_to_parse("YDD"))?,
            text,
        ),
        Subject::Resource(ResourceType::Yft) => info_yft(
            &GtaFragType::<T>::from_bytes(data).map_err(failed_to_parse("YFT"))?,
            text,
        ),
        Subject::Resource(ResourceType::Ypt) => info_ypt(
            &PtxFxList::<T>::from_bytes(data).map_err(failed_to_parse("YPT"))?,
            rsc7_version(data),
            text,
        ),
        Subject::Resource(ResourceType::Ybn) => info_ybn(
            &PhBoundAny::from_bytes(data).map_err(failed_to_parse("YBN"))?,
            text,
        ),
        Subject::Resource(ResourceType::Yld) => {
            info_yld(&cloth_report(data).map_err(failed_to_parse("YLD"))?, text)
        }
        Subject::Resource(ResourceType::Ycd) => info_ycd(
            &CrClipDictionary::from_bytes(data).map_err(failed_to_parse("YCD"))?,
            text,
        ),
        Subject::Resource(ResourceType::Yed) => info_yed(
            &expression_summaries(data).map_err(failed_to_parse("YED"))?,
            text,
        ),
        Subject::Resource(ResourceType::Ybd) => {
            let dict = PgDictionary::<PhBoundAny>::from_bytes(data).map_err(|e| {
                // ⚠ The seal's message names the version; this adds what it cannot
                // say, which is that the refusal is about the bounds rather than the
                // dictionary around them.
                match rsc7_version(data).and_then(why_a_version_is_refused) {
                    Some(why) => format!("{e}\n  {why}"),
                    None => format!("Failed to parse YBD: {e}"),
                }
            })?;
            info_ybd(&dict, text)
        }
        Subject::Resource(ResourceType::Ynv) => info_ynv(
            &CNavMesh::from_bytes(data).map_err(failed_to_parse("YNV"))?,
            text,
        ),
        Subject::Resource(ResourceType::Yfd) => info_yfd(
            &CrFrameFilterDictionary::from_bytes(data).map_err(failed_to_parse("YFD"))?,
            text,
        ),
        Subject::Resource(ResourceType::Ynd) => info_ynd(
            &CPathRegion::from_bytes(data).map_err(failed_to_parse("YND"))?,
            text,
        ),
        Subject::Resource(ResourceType::Yvr) => info_yvr(
            &CVehicleRecording::from_bytes(data).map_err(failed_to_parse("YVR"))?,
            text,
        ),
        Subject::Resource(ResourceType::Ywr) => info_ywr(
            &FwWaypointRecordingRoute::from_bytes(data).map_err(failed_to_parse("YWR"))?,
            text,
        ),
        Subject::Resource(ResourceType::Ysc) => info_ysc(
            &ScrProgram::from_bytes(data).map_err(failed_to_parse("YSC"))?,
            text,
        ),
        Subject::Gxt2 => info_gxt2(
            &Gxt2::from_bytes(data).map_err(failed_to_parse("GXT2"))?,
            text,
        ),
        Subject::Ypdb => info_ypdb(
            &PoseMatcherDatabase::from_bytes(data).map_err(failed_to_parse("YPDB"))?,
            text,
        ),
        Subject::Fxc => info_fxc(
            &GrcEffect::parse(data).map_err(failed_to_parse("FXC"))?,
            &FxcArchive::parse(data).map_err(|e| format!("Failed to scan FXC: {}", e))?,
            data,
            text,
        ),
        Subject::HeightMap => info_height_map(
            &HeightMap::from_bytes(data).map_err(failed_to_parse("height map"))?,
            text,
        ),
        Subject::DistantLights => info_distant_lights(
            &DistantLights::from_bytes(data).map_err(failed_to_parse("distant lights"))?,
            text,
        ),
        Subject::WaterMap => info_water_map(
            &WaterMap::from_bytes(data).map_err(failed_to_parse("water height map"))?,
            text,
        ),
        Subject::WaterData => info_water_data(
            &CWaterData::open(data).map_err(failed_to_parse("water"))?,
            text,
        ),
        Subject::WorldBlanket => info_world_blanket(
            &WorldBlanket::from_bytes(data).map_err(failed_to_parse("world blanket"))?,
            text,
        ),
        Subject::NavPrecalc => info_nav_precalc(
            &NavPrecalc::from_bytes(data).map_err(failed_to_parse("nav precalc"))?,
            text,
        ),
        Subject::Mrf => info_mrf(
            &MvNetworkDef::from_bytes(data).map_err(failed_to_parse("move network"))?,
            text,
        ),
        Subject::CacheFile | Subject::SocialClubMetadata | Subject::AudioWorldSectors => {
            let table = dat_table_json(subject, data)?;
            if text {
                println!("{}:", subject.name());
                for (key, value) in table.as_object().into_iter().flatten() {
                    println!("  {key}: {value}");
                }
            }
            table
        }
        unread @ Subject::Resource(ResourceType::Ypm) => return Err(no_reader(unread)),
    };
    Ok(value)
}

/// A state machine node, as `convert info` lists it.
pub(super) struct Machine {
    id: u32,
    kind: &'static str,
    /// Each state's name hash and how many transitions leave it.
    states: Vec<(u32, usize)>,
}

pub(super) fn state_machines(network: &MvNetworkDef) -> Vec<Machine> {
    let edges = network.edges();
    network
        .nodes
        .iter()
        .zip(&edges)
        .filter_map(|(node, node_edges)| {
            let states = match &node.body {
                NodeBody::StateMachine(sm) => &sm.states,
                NodeBody::InlinedStateMachine(ism) => &ism.states,
                _ => return None,
            };
            let states = states
                .iter()
                .zip(&node_edges.states)
                .map(|(s, at)| (s.id, at.map_or(0, |n| edges[n].transitions.len())))
                .collect();
            Some(Machine {
                id: node.id,
                kind: node.node_type.name(),
                states,
            })
        })
        .collect()
}

fn info_ytd(dict: &Listing, text: bool) -> Value {
    let textures = dict.textures();

    if text {
        println!("Texture Dictionary Contents:");
        println!("  Texture count: {}", textures.len());
        println!();

        if textures.is_empty() {
            println!("  (empty dictionary)");
        } else {
            println!(
                "  {:<40} {:>8} {:>8} {:>6} {:>12} {:>12}",
                "Name", "Width", "Height", "Mips", "Format", "Data Size"
            );
            println!("  {}", "-".repeat(92));

            for texture in &textures {
                let format_str = format!("{:?}", texture.pixels.pixel_format());
                println!(
                    "  {:<40} {:>8} {:>8} {:>6} {:>12} {:>12}",
                    truncate_name(texture.name, 40),
                    texture.width,
                    texture.height,
                    texture.mip_count,
                    format_str,
                    texture.pixels.payload().len()
                );
            }
        }
    }

    let rows: Vec<Value> = textures
        .iter()
        .map(|t| {
            json!({
                "name": t.name,
                "width": t.width,
                "height": t.height,
                "mips": t.mip_count,
                "format": format!("{:?}", t.pixels.pixel_format()),
                "dataSize": t.pixels.payload().len(),
            })
        })
        .collect();
    json!({ "textureCount": rows.len(), "textures": rows })
}

fn info_ydr<T: DrawableTarget>(drawable: &GtaDrawable<T>, text: bool) -> Value {
    let sphere = &drawable.lod_group.bounds_sphere.center_and_radius;
    let bbox = &drawable.lod_group.bounds_box;
    let lods: Vec<(usize, usize)> = (drawable.lod_group.lods.iter().enumerate())
        .filter(|(_, lod)| !lod.models.is_empty())
        .map(|(i, lod)| (i, lod.models.len()))
        .collect();

    if text {
        println!("Drawable Contents:");
        println!("  Name: {}", drawable.name);
        println!("  Has geometry: {}", has_models(drawable));
        println!();

        println!("  Bounding Sphere:");
        println!(
            "    Center: ({:.3}, {:.3}, {:.3})",
            sphere.x, sphere.y, sphere.z
        );
        println!("    Radius: {:.3}", sphere.w);
        println!();

        println!("  Bounding Box:");
        println!(
            "    Min: ({:.3}, {:.3}, {:.3})",
            bbox.min.x, bbox.min.y, bbox.min.z
        );
        println!(
            "    Max: ({:.3}, {:.3}, {:.3})",
            bbox.max.x, bbox.max.y, bbox.max.z
        );
        println!();

        println!("  LOD Levels:");
        for (i, models) in &lods {
            println!("    LOD {}: {} model(s)", i, models);
        }
    }

    json!({
        "name": drawable.name,
        "hasGeometry": has_models(drawable),
        "boundsSphere": {
            "center": [sphere.x, sphere.y, sphere.z],
            "radius": sphere.w,
        },
        "boundsBox": {
            "min": [bbox.min.x, bbox.min.y, bbox.min.z],
            "max": [bbox.max.x, bbox.max.y, bbox.max.z],
        },
        "lods": lods
            .iter()
            .map(|(level, models)| json!({ "level": level, "models": models }))
            .collect::<Vec<_>>(),
    })
}

fn info_ydd<T: DrawableTarget>(dict: &PgDictionary<GtaDrawable<T>>, text: bool) -> Value {
    let geometries = |d: &GtaDrawable<T>| -> usize {
        (d.lod_group.lods.iter())
            .flat_map(|l| l.models.iter())
            .map(|m| m.geometries.len())
            .sum()
    };

    if text {
        println!("Drawable Dictionary Contents:");
        println!("  Drawable count: {}", entries_of(dict).count());
        println!();

        if entries_of(dict).next().is_none() {
            println!("  (empty dictionary)");
        } else {
            println!(
                "  {:<40} {:>12} {:>6} {:>6} {:>8} {:>7} {:>7}",
                "Name", "Hash", "LODs", "Geoms", "Skeleton", "Bound", "Lights"
            );
            println!("  {}", "-".repeat(92));

            for (hash, d) in entries_of(dict) {
                println!(
                    "  {:<40} {:>12} {:>6} {:>6} {:>8} {:>7} {:>7}",
                    truncate_name(&d.name, 40),
                    format!("{:#010X}", hash),
                    active_lods(d),
                    geometries(d),
                    d.skeleton.is_some(),
                    d.bound.is_some(),
                    d.lights.len()
                );
            }
        }
    }

    let entries: Vec<Value> = entries_of(dict)
        .map(|(hash, d)| {
            json!({
                "hash": format!("{:#010X}", hash),
                "name": d.name,
                "hasGeometry": has_models(d),
                "hasSkeleton": d.skeleton.is_some(),
                "hasBound": d.bound.is_some(),
                "lights": d.lights.len(),
                "lods": active_lods(d),
                "geometries": geometries(d),
            })
        })
        .collect();
    json!({ "drawableCount": entries.len(), "drawables": entries })
}

fn info_yft<T: DrawableTarget>(frag: &GtaFragType<T>, text: bool) -> Value {
    if text {
        println!("Fragment Contents:");
        println!("  Name: {}", frag.tune_name);
        println!(
            "  Common drawable: {}",
            frag.common_drawable
                .as_deref()
                .map(|d| {
                    if d.name.is_empty() {
                        "(unnamed)".to_string()
                    } else {
                        d.name.clone()
                    }
                })
                .unwrap_or_else(|| "(none)".to_string())
        );
        println!("  Extra drawables: {}", frag.extra_drawables.len());
        println!("  Env cloth: {}", frag.env_cloth.len());
        println!("  Lights: {}", frag.lights.len());
        println!("  Glass windows: {}", frag.glass_pane_model_infos.len());
        println!("  Has physics: {}", frag.physics_lod_group.is_some());
        println!("  Physics children: {}", frag.child_count());
        println!("  Bones: {}", fragment_bones(frag));
        println!(
            "  Bounding sphere: center=({:.3}, {:.3}, {:.3}) radius={:.3}",
            frag.bounding_sphere.x,
            frag.bounding_sphere.y,
            frag.bounding_sphere.z,
            frag.bounding_sphere.w
        );
    }

    json!({
        "name": frag.tune_name,
        "hasCommonDrawable": frag.common_drawable.is_some(),
        "extraDrawables": frag.extra_drawables.len(),
        "drawableCount": frag.drawables().len(),
        "hasPhysics": frag.physics_lod_group.is_some(),
        "physicsChildren": frag.child_count(),
        "boneCount": fragment_bones(frag),
        "lights": frag.lights.len(),
        "envCloth": frag.env_cloth.len(),
        "glassWindows": frag.glass_pane_model_infos.len(),
    })
}

fn info_ypt<T: DrawableTarget>(list: &PtxFxList<T>, version: Option<u32>, text: bool) -> Value {
    let effects = effect_names(list);

    if text {
        println!("Particle Effects List:");
        println!("  Version: {}", version.unwrap_or(0));
        println!("  Effect rules: {}", effects.len());
        println!();

        if !effects.is_empty() {
            println!("  Effect Rules (first 20):");
            for (i, effect) in effects.iter().enumerate() {
                if i >= 20 {
                    println!("    ... and {} more", effects.len() - 20);
                    break;
                }
                println!("    - {}", effect);
            }
        }
    }

    json!({
        "version": version,
        "effectCount": effects.len(),
        "effects": effects,
    })
}

/// What one path region holds, as a flat row.
struct RegionSummary {
    nodes: usize,
    vehicle_nodes: usize,
    ped_nodes: usize,
    links: usize,
    /// Links whose target region is not this one.
    outbound_links: usize,
    junctions: usize,
    junction_refs: usize,
    heightmap_bytes: usize,
    /// The region every node in the file names, where they agree.
    area_id: Option<u16>,
}

impl RegionSummary {
    fn of(region: &CPathRegion) -> Self {
        let mut areas: Vec<u16> = region.nodes.iter().map(|n| n.address.region).collect();
        areas.sort_unstable();
        areas.dedup();
        let area_id = match areas.as_slice() {
            [only] => Some(*only),
            _ => None,
        };
        Self {
            nodes: region.nodes.len(),
            vehicle_nodes: region.num_nodes_car_nodes as usize,
            ped_nodes: region.num_nodes_ped_nodes as usize,
            links: region.links.len(),
            outbound_links: area_id.map_or(0, |area| {
                (region.links.iter())
                    .filter(|l| l.other_node.region != area)
                    .count()
            }),
            junctions: region.virtual_junctions.len(),
            junction_refs: region.junction_map.junction_map.data.len(),
            heightmap_bytes: region.height_samples.len(),
            area_id,
        }
    }
}

/// What one navmesh cell holds, as a flat row.
pub(super) struct MeshSummary {
    pub(super) vertices: usize,
    pub(super) indices: usize,
    adjacency: usize,
    pub(super) polys: usize,
    /// Nodes in the sector quadtree, and how many of them are leaves.
    sectors: usize,
    sector_leaves: usize,
    /// Polygon ids the leaves list, a polygon once per leaf it is in.
    sector_poly_ids: usize,
    portals: usize,
    portal_links: usize,
    /// The size of the box a vertex quantises into, from the quadtree's root.
    box_size: Option<[f32; 3]>,
}

impl MeshSummary {
    pub(super) fn of(mesh: &CNavMesh) -> Self {
        fn walk(node: &CNavMeshQuadTree, s: &mut MeshSummary) {
            s.sectors += 1;
            if let Some(leaf) = &node.leaf_data {
                s.sector_leaves += 1;
                s.sector_poly_ids += leaf.polys.len();
            }
            for child in node.children.iter().flatten() {
                walk(child, s);
            }
        }
        let mut s = Self {
            vertices: mesh.compressed_vertex_array.as_ref().map_or(0, |a| a.len()),
            indices: mesh.vertex_index_array.as_ref().map_or(0, |a| a.len()),
            adjacency: mesh.adjacent_polys_array.as_ref().map_or(0, |a| a.len()),
            polys: mesh.polys_array.as_ref().map_or(0, |a| a.len()),
            sectors: 0,
            sector_leaves: 0,
            sector_poly_ids: 0,
            portals: mesh.special_links.len(),
            portal_links: mesh.special_links_indices.len(),
            box_size: mesh.quad_tree.as_ref().map(|t| {
                [
                    t.maxs.x - t.mins.x,
                    t.maxs.y - t.mins.y,
                    t.maxs.z - t.mins.z,
                ]
            }),
        };
        if let Some(root) = &mesh.quad_tree {
            walk(root, &mut s);
        }
        s
    }
}

fn info_ynd(region: &CPathRegion, text: bool) -> Value {
    let summary = RegionSummary::of(region);

    if text {
        println!("Path node region:");
        match summary.area_id {
            Some(area) => println!("  Area: {area}"),
            None => println!("  Area: mixed (its nodes do not agree on one)"),
        }
        println!(
            "  Nodes: {} ({} vehicle, {} pedestrian)",
            summary.nodes, summary.vehicle_nodes, summary.ped_nodes
        );
        println!(
            "  Links: {} ({} leaving this region)",
            summary.links, summary.outbound_links
        );
        println!(
            "  Junctions: {} ({} references, {} heightmap bytes)",
            summary.junctions, summary.junction_refs, summary.heightmap_bytes
        );
        println!();
    }

    json!({
        "areaId": summary.area_id,
        "nodeCount": summary.nodes,
        "vehicleNodes": summary.vehicle_nodes,
        "pedNodes": summary.ped_nodes,
        "linkCount": summary.links,
        "outboundLinks": summary.outbound_links,
        "junctionCount": summary.junctions,
        "junctionRefCount": summary.junction_refs,
        "heightmapBytes": summary.heightmap_bytes,
    })
}

/// Milliseconds from a recording's start to its last frame.
fn recording_duration(recording: &CVehicleRecording) -> u32 {
    recording
        .states
        .last()
        .map_or(0, |state| state.time_in_recording)
}

fn info_yvr(recording: &CVehicleRecording, text: bool) -> Value {
    if text {
        println!("Vehicle recording:");
        println!("  Frames: {}", recording.states.len());
        println!("  Duration: {} ms", recording_duration(recording));
        println!();
    }
    json!({
        "frameCount": recording.states.len(),
        "durationMs": recording_duration(recording),
    })
}

fn info_ywr(route: &FwWaypointRecordingRoute, text: bool) -> Value {
    if text {
        println!("Waypoint recording:");
        println!("  Waypoints: {}", route.waypoints.len());
        println!();
    }
    json!({ "waypointCount": route.waypoints.len() })
}

fn info_ynv(mesh: &CNavMesh, text: bool) -> Value {
    let s = MeshSummary::of(mesh);

    if text {
        println!("Navigation mesh:");
        println!("  Vertices: {}", s.vertices);
        println!("  Polygons: {}", s.polys);
        println!(
            "  Indices: {} ({} adjacency entries)",
            s.indices, s.adjacency
        );
        println!(
            "  Sectors: {} ({} leaves, {} polygon ids)",
            s.sectors, s.sector_leaves, s.sector_poly_ids
        );
        println!("  Portals: {} ({} links)", s.portals, s.portal_links);
        if let Some(size) = s.box_size {
            println!("  Cell: {:.1} x {:.1} x {:.1}", size[0], size[1], size[2]);
        }
        println!();
    }

    json!({
        "vertexCount": s.vertices,
        "indexCount": s.indices,
        "adjacencyCount": s.adjacency,
        "polyCount": s.polys,
        "sectorCount": s.sectors,
        "sectorLeafCount": s.sector_leaves,
        "portalCount": s.portals,
    })
}

fn info_ybn(bound: &PhBoundAny, text: bool) -> Value {
    let kind = bound_header(bound).r#type;
    if text {
        println!("Physics bound:");
        println!("  Type: {:?}", kind);
        println!();
    }
    json!({ "boundType": format!("{:?}", kind) })
}

/// A bound slot's type, or `(none)` for an empty one.
fn owned_bound_type(bound: Option<&PhBoundAny>) -> String {
    bound.map_or("(none)".into(), |b| format!("{:?}", bound_header(b).r#type))
}

fn info_yld(report: &YldValidation, text: bool) -> Value {
    if text {
        print_yld(report);
    }
    let entries: Vec<Value> = report
        .entries
        .iter()
        .map(|e| {
            json!({
                "hash": format!("{:#010X}", e.name_hash),
                "name": e.name,
                "lods": e.populated_lods,
                "vertices": e.vertex_count,
                "edges": e.edge_count,
                "customEdges": e.custom_edge_count,
                "pinnedVertices": e.pinned_vertex_count,
                "boneIds": e.bone_id_count,
                "bindings": e.binding_count,
                "poses": e.pose_count,
                "triIndices": e.tri_index_count,
                "hasBoundComposite": e.has_bound_composite,
                "hasBridge": e.has_bridge,
                "hasMorphController": e.has_morph_controller,
                "hasClothBound": e.has_cloth_bound,
            })
        })
        .collect();
    json!({
        "clothCount": report.entry_count,
        "hashesSorted": report.hashes_sorted,
        "virtualSize": report.virtual_size,
        "cloths": entries,
        "warnings": report.diagnostics.messages()
            .iter()
            .map(|d| json!({ "key": d.key, "message": d.message, "at": d.location }))
            .collect::<Vec<_>>(),
    })
}

fn print_yld(report: &YldValidation) {
    println!("Cloth dictionary:");
    println!("  Entries:      {}", report.entry_count);
    println!("  Virtual heap: {} bytes", report.virtual_size);
    println!("  Hashes sorted: {}", report.hashes_sorted);
    println!();

    if report.entries.is_empty() {
        println!("  (empty dictionary)");
        return;
    }

    println!(
        "  {:<10} {:<20} {:>5} {:>7} {:>7} {:>6} {:>6}",
        "Hash", "Name", "LODs", "Verts", "Edges", "Pinned", "Bones"
    );
    println!("  {}", "-".repeat(74));
    for entry in &report.entries {
        let lods = entry
            .populated_lods
            .iter()
            .map(|l| l.to_string())
            .collect::<Vec<_>>()
            .join(",");
        println!(
            "  {:#010X} {:<20} {:>5} {:>7} {:>7} {:>6} {:>6}",
            entry.name_hash,
            truncate_name(&entry.name, 20),
            if lods.is_empty() { "-".into() } else { lods },
            entry.vertex_count,
            entry.edge_count,
            entry.pinned_vertex_count,
            entry.bone_id_count,
        );
    }
    println!();

    for entry in &report.entries {
        println!(
            "  {}: bound={} bridge={} morph={} clothBound={} bindings={} tris={} poses={} customEdges={}",
            if entry.name.is_empty() {
                format!("{:#010X}", entry.name_hash)
            } else {
                entry.name.clone()
            },
            entry.has_bound_composite,
            entry.has_bridge,
            entry.has_morph_controller,
            entry.has_cloth_bound,
            entry.binding_count,
            entry.tri_index_count,
            entry.pose_count,
            entry.custom_edge_count,
        );
    }

    if !report.diagnostics.is_empty() {
        println!();
        println!("Warnings:");
        for finding in report.diagnostics.messages() {
            println!("  - {finding}");
        }
    }
    println!();
}

/// What an expression set states about itself without decoding a single opcode.
pub(super) struct ExpressionSummary {
    key: u32,
    name: String,
    pub(super) short_name: String,
    pub(super) track_count: usize,
    bone_count: usize,
    variable_count: usize,
    spring_count: usize,
    pub(super) stream_count: usize,
    instruction_count: usize,
    pub(super) longest_stream: usize,
    pub(super) declared_max_stream_size: u32,
}

impl ExpressionSummary {
    fn of(expr: &CrExpressions, instruction_count: usize) -> Self {
        let name = expr.name.data.as_str();
        let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let short_name = file.rfind('.').map_or(file, |dot| &file[..dot]);
        let mut bones: Vec<u16> = expr.tracks.iter().map(|t| t.id).collect();
        bones.sort_unstable();
        bones.dedup();
        let streams = || expr.expression_streams.iter().flatten();
        Self {
            key: or_io::gta5::expression_dict::key_of(name),
            name: name.to_string(),
            short_name: short_name.to_ascii_lowercase(),
            track_count: expr.tracks.len(),
            bone_count: bones.len(),
            variable_count: expr.variables.len(),
            spring_count: expr.motions.len(),
            stream_count: expr.expression_streams.len(),
            instruction_count,
            longest_stream: streams().map(|s| s.size()).max().unwrap_or(0),
            declared_max_stream_size: expr.max_packed_size,
        }
    }
}

/// Every expression set of a `.yed`, in dictionary order.
pub(super) fn expression_summaries(data: &[u8]) -> Result<Vec<ExpressionSummary>, String> {
    let dict = CrExpressionsDictionary::from_bytes(data).map_err(|e| e.to_string())?;
    let operations = operation_counts(data)?;
    Ok((dict.entries.iter().flatten())
        .zip(operations)
        .map(|(expr, ops)| ExpressionSummary::of(expr, ops))
        .collect())
}

/// Each expression set's operations, one per instruction.
///
/// ⚠ Read from the file: a program's header states its operation count, and
/// the owned value keeps it hidden because the runs are carried as one.
fn operation_counts(data: &[u8]) -> Result<Vec<usize>, String> {
    let (pages, virtual_size) = crate::pages(data)?;
    let image = or_io::desc::Image::new(pages.bytes(), virtual_size);
    let e = |e: or_io::decl::Error| e.to_string();
    let dict = View::<Raw<CrExpressionsDictionary>>::at_offset(image, 0).map_err(e)?;
    let entries = dict.entries().map_err(e)?;
    let mut out = Vec::new();
    for i in 0..entries.len() {
        let Some(set) = entries.follow(i).map_err(e)? else {
            continue;
        };
        let streams = set.expression_streams().map_err(e)?;
        let mut operations = 0;
        for j in 0..streams.len() {
            if let Some(stream) = streams.follow(j).map_err(e)? {
                operations += usize::from(stream.num_operations);
            }
        }
        out.push(operations);
    }
    Ok(out)
}

fn info_yed(summaries: &[ExpressionSummary], text: bool) -> Value {
    if text {
        print_yed(summaries);
    }
    let expressions: Vec<Value> = summaries
        .iter()
        .map(|s| {
            json!({
                "key": format!("{:#010X}", s.key),
                "name": s.name,
                "shortName": s.short_name,
                "tracks": s.track_count,
                "bones": s.bone_count,
                "variables": s.variable_count,
                "springs": s.spring_count,
                "streams": s.stream_count,
                "instructions": s.instruction_count,
                "maxStreamSize": s.declared_max_stream_size,
            })
        })
        .collect();
    json!({ "expressionCount": expressions.len(), "expressions": expressions })
}

fn print_yed(summaries: &[ExpressionSummary]) {
    println!("Expression dictionary:");
    println!("  Expressions: {}", summaries.len());
    println!();

    if summaries.is_empty() {
        println!("  (empty dictionary)");
        return;
    }

    println!(
        "  {:<10} {:<28} {:>7} {:>6} {:>5} {:>7} {:>8} {:>9}",
        "Key", "Name", "Tracks", "Bones", "Vars", "Springs", "Programs", "Instrs"
    );
    println!("  {}", "-".repeat(88));
    for s in summaries {
        println!(
            "  {:#010X} {:<28} {:>7} {:>6} {:>5} {:>7} {:>8} {:>9}",
            s.key,
            truncate_name(&s.short_name, 28),
            s.track_count,
            s.bone_count,
            s.variable_count,
            s.spring_count,
            s.stream_count,
            s.instruction_count,
        );
    }
    println!();
    println!("  The compiled programs are carried verbatim and are not disassembled.");
}

fn info_ybd(dict: &PgDictionary<PhBoundAny>, text: bool) -> Value {
    if text {
        println!();
        println!("Bound dictionary:");
        println!("  Bounds:       {}", dict.entries.len());
        println!(
            "  Keys sorted:  {}",
            dict.codes.windows(2).all(|w| w[0] <= w[1])
        );
        println!();
        println!("  Name hash    Type");
        println!("  {}", "-".repeat(34));
        for (hash, bound) in dict.codes.iter().zip(&dict.entries) {
            println!("  {hash:#010X}   {}", owned_bound_type(bound.as_deref()));
        }
    }
    let bounds: Vec<Value> = (dict.codes.iter().zip(&dict.entries))
        .map(|(hash, b)| {
            json!({
                "nameHash": format!("{hash:#010X}"),
                "boundType": owned_bound_type(b.as_deref()),
            })
        })
        .collect();
    json!({ "format": "ybd", "bounds": bounds })
}

/// What to tell a user whose `.ybd` is at a version this build does not read:
/// the refusal is about the bounds rather than the dictionary around them.
fn why_a_version_is_refused(version: u32) -> Option<String> {
    (version != YBD_FILE_VERSION).then(|| {
        format!(
            "a .ybd at version {version} holds phBound at version {version}, and only \
             version {YBD_FILE_VERSION} is described. The dictionary around it would read at \
             any version, which is why this is refused rather than attempted."
        )
    })
}

/// The RSC7 version, for a message about a file this build will not open.
fn rsc7_version(data: &[u8]) -> Option<u32> {
    (data.len() >= 8 && &data[0..4] == b"RSC7")
        .then(|| u32::from_le_bytes(data[4..8].try_into().expect("four bytes")))
}

/// What one frame filter masks, as a flat row.
pub(super) struct FilterSummary {
    pub(super) name_hash: u32,
    filter_type_name: &'static str,
    pub(super) entry_count: usize,
    weight_count: usize,
    bone_count: usize,
    pub(super) entries_sorted: bool,
}

/// Each filter of a `.yfd` with its hash, in dictionary order.
pub(super) fn filter_rows(
    dict: &CrFrameFilterDictionary,
) -> impl Iterator<Item = FilterSummary> + '_ {
    use EFrameFilterType as T;
    (dict.codes.iter().zip(&dict.entries)).filter_map(|(hash, filter)| {
        let filter: &CrFrameFilterAny = filter.as_deref()?;
        let multi = filter.as_multi_weight();
        let kind = match filter {
            CrFrameFilterAny::CrFrameFilterMultiWeight(f) => f.base.r#type,
            CrFrameFilterAny::Base(f) => f.r#type,
        };
        let mut bones: Vec<u16> = multi
            .map(|f| f.track_id_indices.iter().map(|e| e.id).collect())
            .unwrap_or_default();
        bones.sort_unstable();
        bones.dedup();
        Some(FilterSummary {
            name_hash: *hash,
            filter_type_name: match kind.get() {
                T::Bone => "bone",
                T::BoneBasic => "bone-basic",
                T::BoneMultiWeight => "bone-multi-weight",
                T::MultiWeight => "multi-weight",
                T::TrackMultiWeight => "track-multi-weight",
                T::Mover => "mover",
                _ => "unknown",
            },
            entry_count: multi.map_or(0, |f| f.track_id_indices.len()),
            weight_count: multi.map_or(0, |f| f.weights.len()),
            bone_count: bones.len(),
            entries_sorted: multi.is_none_or(|f| {
                (f.track_id_indices.windows(2)).all(|w| w[0].sort_key() <= w[1].sort_key())
            }),
        })
    })
}

fn info_yfd(dict: &CrFrameFilterDictionary, text: bool) -> Value {
    if text {
        println!("Frame filter dictionary:");
        println!("  Filters: {}", dict.entries.len());
        println!();

        if dict.entries.is_empty() {
            println!("  (empty dictionary)");
        } else {
            println!(
                "  {:<10} {:<20} {:>8} {:>8} {:>6} {:>7}",
                "Hash", "Type", "Entries", "Weights", "Bones", "Sorted"
            );
            println!("  {}", "-".repeat(66));
            for s in filter_rows(dict) {
                println!(
                    "  {:#010X} {:<20} {:>8} {:>8} {:>6} {:>7}",
                    s.name_hash,
                    s.filter_type_name,
                    s.entry_count,
                    s.weight_count,
                    s.bone_count,
                    s.entries_sorted,
                );
            }
        }
    }
    let filters: Vec<Value> = filter_rows(dict)
        .map(|s| {
            json!({
                "nameHash": format!("{:#010X}", s.name_hash),
                "type": s.filter_type_name,
                "entries": s.entry_count,
                "weights": s.weight_count,
                "bones": s.bone_count,
                "entriesSorted": s.entries_sorted,
            })
        })
        .collect();
    json!({ "filterCount": dict.entries.len(), "filters": filters })
}

/// ⚠ **Legacy only, by nature.** A retail Enhanced install ships **zero**
/// `.fxc` (`openrage-cli formats --ext=fxc`), because Gen9 moved the shader
/// parameter model into the resource itself, so nothing here takes a target
/// parameter.
fn info_fxc(effect: &GrcEffect, archive: &FxcArchive, data: &[u8], text: bool) -> Value {
    if text {
        print_fxc(effect, archive, data);
    }
    let variables: Vec<Value> = effect
        .variables
        .iter()
        .map(|v| {
            json!({
                "name": v.name,
                "semantic": v.semantic,
                "type": format!("{:?}", v.var_type),
                "count": v.count,
                "slot": v.slot,
                "cbuffer": format!("{:#010X}", v.cbuffer),
            })
        })
        .collect();
    json!({
        "vertexType": effect.vertex_type,
        "drawBucket": effect.draw_bucket(),
        "presets": effect.presets.iter().map(|p| &p.name).collect::<Vec<_>>(),
        "programs": effect.programs.len(),
        "cbuffers": effect.cbuffers.len(),
        "techniques": effect.techniques.len(),
        "variables": variables,
        "dxbcBlobs": archive.len(),
        "trailingBytes": GrcEffect::trailing_bytes(data).unwrap_or(0),
    })
}

fn print_fxc(effect: &GrcEffect, archive: &FxcArchive, data: &[u8]) {
    println!("Shader effect:");
    println!("  Vertex type:  {:#010X}", effect.vertex_type);
    if let Some(bucket) = effect.draw_bucket() {
        println!("  Draw bucket:  {bucket}");
    }
    println!("  Presets:      {}", effect.presets.len());
    println!("  Programs:     {}", effect.programs.len());
    println!("  Cbuffers:     {}", effect.cbuffers.len());
    println!("  Variables:    {}", effect.variables.len());
    println!("  Techniques:   {}", effect.techniques.len());
    println!(
        "  DXBC blobs:   {} ({} bytes)",
        archive.len(),
        archive.total_bytes()
    );
    match GrcEffect::trailing_bytes(data) {
        Ok(0) => println!("  Consumed:     every byte"),
        Ok(n) => println!("  Consumed:     all but {n} trailing byte(s)"),
        Err(_) => {}
    }
    println!();

    let counts = archive.stage_counts(data);
    println!(
        "  Blobs by stage: VS {} · PS {} · GS {} · HS {} · DS {} · CS {} · ?? {}",
        counts[0], counts[1], counts[2], counts[3], counts[4], counts[5], counts[6]
    );
    println!();

    if effect.variables.is_empty() {
        println!("  (no declared variables)");
        return;
    }

    println!(
        "  {:<28} {:<28} {:<12} {:>5} {:>5}",
        "Name", "Semantic", "Type", "Count", "Slot"
    );
    println!("  {}", "-".repeat(84));
    for var in &effect.variables {
        println!(
            "  {:<28} {:<28} {:<12} {:>5} {:>5}",
            truncate_name(&var.name, 28),
            truncate_name(&var.semantic, 28),
            format!("{:?}", var.var_type),
            var.count,
            var.slot,
        );
    }
}

/// ⚠ A native prints as a hash because that is all this build can recover.
/// See `openrage-cli script --natives`, which says so on the same output.
fn info_ysc(program: &ScrProgram, text: bool) -> Value {
    if text {
        println!("Script program:");
        println!("  Name:      {}", program.name);
        println!("  Name hash: {:#010X}", program.name_hash);
        println!("  Globals:   signature {:#010X}", program.globals_signature);
        println!(
            "  Code:      {} bytes over {} page(s)",
            program.code_length,
            ScrProgram::pages_for(program.code_length as usize)
        );
        println!(
            "  Statics:   {} ({} argument(s))",
            program.statics.len(),
            program.parameter_count
        );
        println!("  Natives:   {} call site(s)", program.natives.len());
        println!(
            "  Strings:   {} over {} byte(s)",
            program.strings.len(),
            program.strings_length
        );
    }
    // ⚠ Natives are hashes and the key says so, because a consumer
    // reading `natives` as names would be silently wrong.
    json!({
        "name": program.name,
        "nameHash": format!("{:#010X}", program.name_hash),
        "globalsSignature": format!("{:#010X}", program.globals_signature),
        "codeLength": program.code_length,
        "staticCount": program.statics.len(),
        "parameterCount": program.parameter_count,
        "nativeHashes": program
            .native_hashes()
            .iter()
            .map(|h| format!("{h:#018X}"))
            .collect::<Vec<_>>(),
        "stringCount": program.strings.len(),
    })
}

fn info_ypdb(db: &PoseMatcherDatabase, text: bool) -> Value {
    if text {
        print_ypdb(db);
    }
    let samples: Vec<Value> = db
        .samples
        .iter()
        .map(|s| {
            json!({
                "clipSet": format!("{:#010X}", s.clip_set),
                "clip": format!("{:#010X}", s.clip),
                "offset": s.offset,
                "points": s.cloud.points.len(),
            })
        })
        .collect();
    json!({
        "signature": format!("{:#010X}", db.signature),
        "boneTags": db.bone_tags,
        "sampleCount": db.samples.len(),
        "samples": samples,
    })
}

fn print_ypdb(db: &PoseMatcherDatabase) {
    println!("Pose matcher database:");
    println!("  Signature:   {:#010X}", db.signature);
    println!("  Samples:     {}", db.samples.len());
    println!("  Cloud points:{:>5}", db.point_count());
    println!("  Bone tags:   {}", db.bone_tags.len());
    println!();

    if db.samples.is_empty() {
        println!("  (no samples)");
        return;
    }

    println!(
        "  {:<12} {:<12} {:>8} {:>8}",
        "Clip set", "Clip", "Offset", "Points"
    );
    println!("  {}", "-".repeat(44));
    for sample in &db.samples {
        println!(
            "  {:#010X}   {:#010X}   {:>7.3}s {:>8}",
            sample.clip_set,
            sample.clip,
            sample.offset,
            sample.cloud.points.len()
        );
    }
}

/// The clips whose first animation is compact, which nothing decodes.
pub(super) fn compact_clips(dict: &CrClipDictionary) -> usize {
    or_anim::clip::clips(dict)
        .filter(|(_, clip)| {
            or_anim::clip::primary(dict, clip).is_some_and(or_anim::clip::is_compact)
        })
        .count()
}

fn info_ycd(dict: &CrClipDictionary, text: bool) -> Value {
    if text {
        print_ycd(dict);
    }
    let clips: Vec<Value> = or_anim::clip::clips(dict)
        .map(|(key, clip)| {
            let header = or_anim::clip::header(clip);
            let animation = or_anim::clip::primary(dict, clip);
            json!({
                "key": format!("{:#010X}", key),
                "name": header.name.data,
                "type": header.r#type.raw(),
                "duration": or_anim::clip::duration(clip),
                "looped": or_anim::clip::is_looped(clip),
                "tags": header.tags.as_ref().map_or(0, |t| t.tags.len()),
                "properties": header
                    .properties
                    .as_ref()
                    .map_or(0, |p| p.properties.entries().count()),
                "frames": animation.map_or(0, |a| a.num_frames),
                "dofs": animation.map_or(0, |a| a.dofs.len()),
                "bones": animation.map_or(0, |a| or_anim::clip::bone_ids(a).len()),
                "compact": animation.is_some_and(or_anim::clip::is_compact),
            })
        })
        .collect();
    json!({
        "clipCount": clips.len(),
        "animationCount": animation_count(dict),
        "bucketCount": dict.clips.hash.len(),
        "baseNameKeys": dict.base_name_keys.get(),
        "clips": clips,
    })
}

fn print_ycd(dict: &CrClipDictionary) {
    let clips: Vec<(u32, &CrClipAny)> = or_anim::clip::clips(dict).collect();

    println!("Clip dictionary:");
    println!("  Clips:          {}", clips.len());
    println!("  Animations:     {}", animation_count(dict));
    println!("  Hash buckets:   {}", dict.clips.hash.len());
    println!("  Base-name keys: {}", dict.base_name_keys.get());
    println!();

    if clips.is_empty() {
        println!("  (empty dictionary)");
        return;
    }

    println!(
        "  {:<10} {:<28} {:>8} {:>7} {:>5} {:>6} {:>5}",
        "Key", "Name", "Duration", "Frames", "DOFs", "Bones", "Tags"
    );
    println!("  {}", "-".repeat(80));
    for (key, clip) in &clips {
        let header = or_anim::clip::header(clip);
        let animation = or_anim::clip::primary(dict, clip);
        println!(
            "  {:#010X} {:<28} {:>7.3}s {:>7} {:>5} {:>6} {:>5}",
            key,
            truncate_name(&header.name.data, 28),
            or_anim::clip::duration(clip),
            animation.map_or(0, |a| a.num_frames),
            animation.map_or(0, |a| a.dofs.len()),
            animation.map_or(0, |a| or_anim::clip::bone_ids(a).len()),
            header.tags.as_ref().map_or(0, |t| t.tags.len()),
        );
    }
    println!();

    let compact = compact_clips(dict);
    if compact > 0 {
        println!(
            "  Note: {compact} clip(s) use compact (compressed) animation blocks. They read and \
             write verbatim but cannot be decoded or sampled."
        );
        println!();
    }
}

fn info_height_map(map: &HeightMap, text: bool) -> Value {
    let cells_with_height = map.max.iter().filter(|&&h| h != 0).count();
    if text {
        let [cell_x, cell_y] = map.cell_size();
        println!("Height map:");
        println!(
            "  Grid: {} x {} cells of {cell_x} x {cell_y}",
            map.num_cols, map.num_rows
        );
        println!("  Bounds min: {:?}", map.bounds_min);
        println!("  Bounds max: {:?}", map.bounds_max);
        println!("  Cells with a height: {}", cells_with_height);
        println!(
            "  Stored: {}{}",
            if map.flags & HeightMap::RLE_DATA != 0 {
                "one span per row"
            } else {
                "the whole grid"
            },
            if map.water_mask.is_empty() {
                ""
            } else {
                ", with a water mask"
            }
        );
    }
    json!({
        "columns": map.num_cols,
        "rows": map.num_rows,
        "cellSize": map.cell_size(),
        "boundsMin": map.bounds_min,
        "boundsMax": map.bounds_max,
        "flags": map.flags,
        "cellsWithHeight": cells_with_height,
        "waterMask": !map.water_mask.is_empty(),
    })
}

fn info_mrf(network: &MvNetworkDef, text: bool) -> Value {
    let machines = state_machines(network);
    if text {
        let counts: Vec<String> = network
            .node_counts()
            .into_iter()
            .map(|(kind, n)| format!("{} {n}", kind.name()))
            .collect();
        println!("Move network:");
        println!("  Nodes: {} ({})", network.nodes.len(), counts.join(", "));
        println!(
            "  Requests: {}, flags: {}",
            network.requests.len(),
            network.flags.len()
        );
        println!("  State machines: {}", machines.len());
        for m in machines.iter().take(50) {
            println!("    {:#010x} {}, {} states", m.id, m.kind, m.states.len());
            for (id, transitions) in &m.states {
                println!("      {id:#010x} ({transitions} transitions)");
            }
        }
        if machines.len() > 50 {
            println!("    ... and {} more", machines.len() - 50);
        }
    }
    let counts: serde_json::Map<String, Value> = network
        .node_counts()
        .into_iter()
        .map(|(kind, n)| (kind.name().to_string(), json!(n)))
        .collect();
    let machines: Vec<Value> = machines
        .into_iter()
        .map(|m| {
            json!({
                "id": format!("{:#010x}", m.id),
                "kind": m.kind,
                "states": m.states.iter().map(|&(id, transitions)| json!({
                    "id": format!("{id:#010x}"),
                    "transitions": transitions,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "nodeCount": network.nodes.len(),
        "nodeCounts": counts,
        "requests": network.requests.len(),
        "flags": network.flags.len(),
        "stateMachines": machines,
    })
}

fn info_distant_lights(lights: &DistantLights, text: bool) -> Value {
    let groups = &lights.groups;
    if text {
        println!("Distant lights:");
        println!("  Blocks: {0} x {0}", lights.blocks());
        println!("  Points: {}", lights.points.len());
        println!(
            "  Groups: {} ({} two-way, {} with street lights)",
            groups.len(),
            groups.iter().filter(|g| g.two_way()).count(),
            groups.iter().filter(|g| g.use_streetlights()).count()
        );
        println!();
        println!(
            "  {:>18} {:>6} {:>6} {:>5}  Kind",
            "Centre", "Radius", "Points", "Lanes"
        );
        for g in groups.iter().take(50) {
            println!(
                "  {:>18} {:>6} {:>6} {:>5}  {}",
                format!("{},{},{}", g.centre_x, g.centre_y, g.centre_z),
                g.radius,
                g.point_count,
                g.num_lanes(),
                match (g.use_streetlights(), g.two_way()) {
                    (true, _) => "street lights",
                    (false, true) => "two-way traffic",
                    (false, false) => "one-way traffic",
                }
            );
        }
        if groups.len() > 50 {
            println!("    ... and {} more", groups.len() - 50);
        }
    }
    let rows: Vec<Value> = groups
        .iter()
        .map(|g| {
            json!({
                "centre": [g.centre_x, g.centre_y, g.centre_z],
                "radius": g.radius,
                "points": g.point_count,
                "lanes": g.num_lanes(),
                "twoWay": g.two_way(),
                "streetLights": g.use_streetlights(),
            })
        })
        .collect();
    json!({
        "blocks": lights.blocks(),
        "pointCount": lights.points.len(),
        "groupCount": rows.len(),
        "groups": rows,
    })
}

/// The tiles that hold at least one reference.
fn water_tiles(map: &WaterMap) -> usize {
    (0..map.num_tile_rows())
        .flat_map(|row| (0..map.num_tile_cols).map(move |col| (col, row)))
        .filter(|&(col, row)| map.tile_refs(col, row).is_some())
        .count()
}

fn info_water_map(map: &WaterMap, text: bool) -> Value {
    let tiles_with_water = water_tiles(map);
    if text {
        println!("Water height map:");
        println!(
            "  Grid: {} x {} tiles of {} x {} from ({}, {}), rows running south",
            map.num_tile_cols,
            map.num_tile_rows(),
            map.tile_size_x,
            map.tile_size_y,
            map.offset_x,
            map.offset_y
        );
        println!("  Tiles with water: {}", tiles_with_water);
        println!(
            "  Rivers: {} ({} points), lakes: {} ({} boxes), pools: {}",
            map.rivers.len(),
            map.river_points.len(),
            map.lakes.len(),
            map.lake_boxes.len(),
            map.pools.len()
        );
    }
    json!({
        "columns": map.num_tile_cols,
        "rows": map.num_tile_rows(),
        "tileSize": [map.tile_size_x, map.tile_size_y],
        "offset": [map.offset_x, map.offset_y],
        "tilesWithWater": tiles_with_water,
        "riverPoints": map.river_points.len(),
        "rivers": map.rivers.len(),
        "lakeBoxes": map.lake_boxes.len(),
        "lakes": map.lakes.len(),
        "pools": map.pools.len(),
    })
}

/// The lowest and the highest surface among the water quads, or `None` with none.
fn water_heights(water: &CWaterData) -> Option<[f32; 2]> {
    let heights = water.water_quads.iter().map(|quad| quad.z);
    heights.fold(None, |range, z| match range {
        None => Some([z, z]),
        Some([low, high]) => Some([low.min(z), high.max(z)]),
    })
}

fn info_water_data(water: &CWaterData, text: bool) -> Value {
    if text {
        println!("Water:");
        println!("  Water quads: {}", water.water_quads.len());
        if let Some([low, high]) = water_heights(water) {
            println!("  Surfaces from {low} to {high}");
        }
        println!("  Calming quads: {}", water.calming_quads.len());
        println!("  Wave quads: {}", water.wave_quads.len());
        for path in water.unnamed() {
            println!("  Kept as it came: {path}");
        }
    }
    json!({
        "waterQuads": water.water_quads.len(),
        "calmingQuads": water.calming_quads.len(),
        "waveQuads": water.wave_quads.len(),
        "heights": water_heights(water),
        "unnamed": water.unnamed(),
    })
}

fn info_world_blanket(blanket: &WorldBlanket, text: bool) -> Value {
    let non_zero = blanket.cells.iter().filter(|&&c| c != 0).count();
    if text {
        println!("World blanket:");
        println!("  Grid: {0} x {0} cells", blanket.side());
        println!(
            "  Non-zero cells: {} (the file states no meaning for a cell)",
            non_zero
        );
    }
    json!({ "side": blanket.side(), "nonZeroCells": non_zero })
}

fn info_nav_precalc(precalc: &NavPrecalc, text: bool) -> Value {
    let with_entries = precalc.cells.iter().filter(|c| c.entries() > 0).count();
    let entries = precalc.cells.iter().map(|c| c.entries()).sum::<usize>();
    if text {
        println!("Nav precalc:");
        println!("  Header values: {:?}", precalc.header);
        println!(
            "  Cells: {} ({} with entries, {} entries)",
            precalc.cells.len(),
            with_entries,
            entries
        );
        println!("  BITS block: {} bytes", precalc.bits.len());
    }
    json!({
        "header": precalc.header,
        "cells": precalc.cells.len(),
        "cellsWithEntries": with_entries,
        "entries": entries,
        "bitsBytes": precalc.bits.len(),
    })
}

fn info_gxt2(table: &Gxt2, text: bool) -> Value {
    if text {
        println!("Global Text Table:");
        println!("  Entry count: {}", table.len());
        println!();

        if table.is_empty() {
            println!("  (empty table)");
        } else {
            println!("  {:<12} Value", "Hash");
            println!("  {}", "-".repeat(60));
            for entry in table.entries.iter().take(50) {
                println!(
                    "  {:#010X}  {}",
                    entry.hash,
                    truncate_name(&entry.value, 48)
                );
            }
            if table.len() > 50 {
                println!("    ... and {} more", table.len() - 50);
            }
        }
    }
    let entries: Vec<Value> = table
        .entries
        .iter()
        .map(|e| json!({ "hash": format!("{:#010X}", e.hash), "value": e.value }))
        .collect();
    json!({ "entryCount": table.len(), "entries": entries })
}
