//! The facts GTA VI's headerless resource reader reads from a scanned body, as the text the body
//! opens to and as a drawable's inspector shows them, and a navigation mesh as the model the `.ynv`
//! view draws.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use or_io::container::rpf::{Rpf9Resource, Rpf9Role, Rpf9Signature};
use or_io::gta5::shaders::sgd5::{
    drawable_parameter, holds_floats, holds_integers, parameter_names, shader_definitions, Sgd5File,
};
use or_io::gta5::shaders::shader_defs::{self, ShaderDef, ShaderDefinitions};
use or_io::gta5::{
    AiSplitArray, CAdjacentNavmeshLookups, CNavMesh, CNavMeshCompressedVertex, CNavMeshQuadTree,
    CSpecialLinkInfo, SubArray, TNavMeshPoly, TNavMeshQuadTreeLeafData, TShortMinMax, Vector3,
};
use or_io::gta6::headerless::{
    read, read_navmesh, Bound, ChildBound, DictionaryTexture, Drawable, DrawableWithBound, Entry,
    HeaderlessError, NavNode, ParameterValue, Primitive, Resource, Shader, UnknownShape,
};

/// The role's name, or that it is not known.
pub(crate) fn role_name(role: Option<Rpf9Role>) -> &'static str {
    match role {
        Some(Rpf9Role::Bound) => tr!("bound"),
        Some(Rpf9Role::Drawable) => tr!("drawable"),
        Some(Rpf9Role::Dictionary) => tr!("dictionary"),
        Some(Rpf9Role::DrawableWithBound) => tr!("fragment"),
        Some(Rpf9Role::NavMesh) => tr!("navigation mesh"),
        Some(Rpf9Role::NavOctree) => tr!("navigation octree"),
        Some(Rpf9Role::AccelerationStructure) => tr!("acceleration structure"),
        Some(Rpf9Role::Cloth) => tr!("cloth"),
        Some(Rpf9Role::MorphTarget) => tr!("morph target"),
        Some(Rpf9Role::VertexBuffers) => tr!("vertex buffers"),
        Some(Rpf9Role::KeyedBlob) => tr!("keyed blob"),
        Some(Rpf9Role::KeyedBlobDescriptor) => tr!("keyed-blob descriptor"),
        Some(Rpf9Role::AssetIndex) => tr!("asset index"),
        Some(Rpf9Role::NeighbourTable) => tr!("neighbour table"),
        Some(Rpf9Role::ParticleEffects) => tr!("particle effects"),
        None => tr!("not known"),
    }
}

/// What the reader reads from `bytes`, a read of `resource`: its virtual, then its physical section.
pub(in crate::state) fn facts(
    resource: &Rpf9Resource,
    signature: Rpf9Signature,
    bytes: &[u8],
) -> Result<String, String> {
    let mut lines = vec![match signature.role() {
        Some(role) => tr!(
            "A headerless GTA VI resource of signature {signature}, whose role, inferred from its layout, is {role}.",
            signature = signature,
            role = role_name(Some(role)),
        ),
        None => tr!(
            "A headerless GTA VI resource of signature {signature}, whose role is not known.",
            signature = signature,
        ),
    }];
    let (virtual_section, physical) = resource.sections(bytes);
    lines.push(tr!(
        "Its block map counts {virtual_blocks} virtual and {physical_blocks} physical blocks, which hold {virtual_size} and {physical_size}.",
        virtual_blocks = resource.virtual_blocks,
        physical_blocks = resource.physical_blocks,
        virtual_size = or_job::human_bytes(virtual_section.len() as u64),
        physical_size = or_job::human_bytes(physical.len() as u64),
    ));
    let resource = read(signature, virtual_section, Some(physical)).map_err(|e| {
        tr!(
            "GTA VI's headerless resource reader does not read this body: {e}",
            e = e
        )
    })?;
    match resource {
        Resource::Bound(b) => bound_lines(&b, false, &mut lines),
        Resource::Drawable(d) => drawable_lines(&d, true, &mut lines),
        Resource::Dictionary(dict) => {
            let drawables = (dict.entries.iter())
                .filter(|(_, e)| matches!(e, Ok(Entry::Drawable(_))))
                .count();
            lines.push(tr!(
                "A dictionary of {entries} entries, {drawables} of them drawables.",
                entries = dict.entries.len(),
                drawables = drawables,
            ));
            for (code, entry) in &dict.entries {
                match entry {
                    Ok(Entry::Drawable(d)) => drawable_lines(d, true, &mut lines),
                    entry => lines.extend(entry_line(*code, entry)),
                }
            }
        }
        Resource::DrawableWithBound(r) => fragment_lines(&r, true, &mut lines),
        Resource::Instances(set) => {
            let structures = set.instances.iter().filter_map(|i| i.structure.as_ref());
            lines.push(tr!(
                "{instances} ray-tracing instances of key {key}, whose {structures} serialized acceleration structures hold {primitives} primitives in all.",
                instances = set.instances.len(),
                key = format!("{:016X}", set.key),
                structures = structures.clone().count(),
                primitives = structures.map(|s| u64::from(s.primitives)).sum::<u64>(),
            ));
            lines.push(tr!("Each structure's nodes are the console driver's, so no geometry is read from them.").to_string());
        }
        Resource::MorphTarget(m) => crate::state::gta6_morph::morph_lines(&m, &mut lines),
        Resource::NavMesh(m) => {
            lines.push(tr!(
                "A navigation mesh of cell {cell}: {vertices} vertices, {polygons} polygons and {sides} side records, in a quadtree of {nodes} nodes.",
                cell = m.cell,
                vertices = m.vertices.len(),
                polygons = m.polygons_proper,
                sides = m.polygons.len().saturating_sub(m.polygons_proper),
                nodes = m.nodes,
            ));
            lines.extend(crate::state::gta6_navmesh::cell_lines(&m));
        }
        Resource::NavOctree(t) => lines.push(tr!(
            "A navigation octree of cell {cell}: {nodes} nodes, {internal} of them internal, and {placeholder} placeholder, {open} open and {surface} surface leaves.",
            cell = t.cell,
            nodes = t.nodes,
            internal = t.internal,
            placeholder = t.placeholder,
            open = t.open,
            surface = t.surface,
        )),
        Resource::Cloth(c) => crate::state::gta6_fragment::cloth_lines(&c, &mut lines),
        Resource::VertexBuffers(set) => lines.push(tr!(
            "{buffers} vertex buffers of {vertices} vertices in all, with no index buffer: which drawable's they are is not known.",
            buffers = set.buffers.len(),
            vertices = set.buffers.iter().map(|(n, _)| u64::from(*n)).sum::<u64>(),
        )),
        Resource::KeyedBlob(b) => lines.push(tr!(
            "A blob of {size} under the key {key}. What the key hashes and what the bytes hold are not known.",
            size = or_job::human_bytes(b.len),
            key = format!("{:016X}", b.key),
        )),
        Resource::KeyedBlobDescriptor(d) => crate::state::gta6_small::descriptor_lines(&d, &mut lines),
        Resource::AssetIndex(a) => crate::state::gta6_small::index_lines(&a, &mut lines),
        Resource::NeighbourTable(n) => crate::state::gta6_small::neighbour_lines(&n, &mut lines),
        Resource::ParticleEffects(list) => lines.extend(crate::state::gta6_particles::lines(&list)),
    }
    Ok(lines.join("\n"))
}

/// What a dictionary's entry other than a drawable is; `None` for a drawable.
fn entry_line(code: u32, entry: &Result<Entry, HeaderlessError>) -> Option<String> {
    let code = format!("{code:#010X}");
    Some(match entry {
        Ok(Entry::Drawable(_)) => return None,
        Ok(Entry::Texture(t)) => texture_line(t),
        Ok(Entry::FrameFilter { name, tracks }) => filter_lines(name, tracks),
        Ok(Entry::AnimationRecord { name, bones }) => record_lines(name, bones),
        Ok(Entry::Word64(word)) => tr!(
            "Entry {code} holds the 64-bit word {word}, whose role is not known.",
            code = code,
            word = format!("{word:016X}"),
        ),
        Err(e) => tr!("Entry {code} is not read: {e}", code = code, e = e),
    })
}

/// A frame filter's name, then a line per track: what it names, its weight, its group and its word at 0x2C.
fn filter_lines(name: &str, tracks: &[or_io::gta6::headerless::FilterTrack]) -> String {
    use or_io::gta6::anim::track_label;
    let mut lines = vec![tr_n!(
        "A frame filter named {name}, of {count} track:",
        "A frame filter named {name}, of {count} tracks:",
        tracks.len(),
        name = name
    )];
    lines.extend(tracks.iter().map(|t| {
        tr!(
            "Track {track}: weight {weight}, group {group}, word at 0x2C {word}.",
            track = track_label(t.track),
            weight = t.weight,
            group = track_label(t.group),
            word = format!("{:#010X}", t.word_2c),
        )
    }));
    lines.join("\n")
}

/// An animation record's name, then a line per bone: its name hash, its kind, its flags and its floats.
fn record_lines(name: &str, bones: &[or_io::gta6::headerless::BoneRecord]) -> String {
    let mut lines = vec![tr_n!(
        "An animation record named {name}, with settings for {count} skeleton bone.",
        "An animation record named {name}, with settings for {count} skeleton bones.",
        bones.len(),
        name = name
    )];
    lines.extend(bones.iter().map(|b| {
        let values: Vec<String> = b.values.iter().map(f32::to_string).collect();
        tr!(
            "Bone {bone}: kind {kind}, flags {flags}, values {values}.",
            bone = crate::state::gta6_names::said32(b.bone),
            kind = b.kind,
            flags = format!("{:#010X}", b.flags),
            values = values.join(", "),
        )
    }));
    lines.join("\n")
}

fn fragment_lines(r: &DrawableWithBound, shaders: bool, lines: &mut Vec<String>) {
    lines.push(tr!("Its name is {name}.", name = r.name));
    drawable_lines(&r.drawable, shaders, lines);
    match &r.bound {
        Some(bound) => bound_lines(bound, false, lines),
        None => lines.push(tr!("It has no bound: its record at 0x10 is null.").to_string()),
    }
    crate::state::gta6_fragment::fragment_lines(&r.fragment, lines);
}

/// The drawable a scanned body shows: its own, its fragment's, or the dictionary entry `selection` names.
pub(crate) fn drawable_of(
    resource: &Resource,
    selection: Option<crate::state::SelectionKey>,
) -> Option<&Drawable> {
    match resource {
        Resource::Drawable(d) => Some(d),
        Resource::DrawableWithBound(r) => Some(&r.drawable),
        Resource::Dictionary(dict) => {
            let code = selection?.dict_hash()?;
            (dict.entries.iter()).find_map(|(c, e)| match e {
                Ok(Entry::Drawable(d)) if *c == code => Some(&**d),
                _ => None,
            })
        }
        _ => None,
    }
}

/// Each drawable of a scanned dictionary, with the code that keys it, walked and not collected.
pub(crate) fn dictionary_drawables(
    resource: &Resource,
) -> impl Iterator<Item = (u32, &Drawable)> + '_ {
    let entries = match resource {
        Resource::Dictionary(dict) => dict.entries.as_slice(),
        _ => &[],
    };
    entries.iter().filter_map(|(code, e)| match e {
        Ok(Entry::Drawable(d)) => Some((*code, &**d)),
        _ => None,
    })
}

/// What the inspector says of a scanned body the model view draws, and of the drawable `selection`
/// shows, whose shaders it lists as [`material_rows`].
pub(crate) fn body_lines(
    resource: &Resource,
    selection: Option<crate::state::SelectionKey>,
) -> Vec<String> {
    let mut lines = Vec::new();
    match resource {
        Resource::Bound(b) => bound_lines(b, true, &mut lines),
        Resource::DrawableWithBound(r) => fragment_lines(r, false, &mut lines),
        Resource::Dictionary(dict) => {
            for (code, entry) in &dict.entries {
                lines.extend(entry_line(*code, entry));
            }
            match drawable_of(resource, selection) {
                Some(d) => drawable_lines(d, false, &mut lines),
                None => lines.push(
                    tr!("No drawable is chosen: click one of the list to draw it.").to_string(),
                ),
            }
        }
        Resource::Drawable(d) => drawable_lines(d, false, &mut lines),
        Resource::Cloth(c) => crate::state::gta6_fragment::cloth_lines(c, &mut lines),
        _ => {}
    }
    lines
}

fn texture_line(t: &DictionaryTexture) -> String {
    let what = format!(
        "{}\u{00d7}{}\u{00d7}{}, DXGI {}",
        t.width, t.height, t.depth, t.format
    );
    match &t.texture {
        Ok(_) => tr!(
            "A texture named {name}, {what}, of {mips} mips, which reads.",
            name = t.name,
            what = what,
            mips = t.mip_levels,
        ),
        Err(e) => tr!(
            "A texture named {name}, {what}, of {mips} mips, which does not read: {why}",
            name = t.name,
            what = what,
            mips = t.mip_levels,
            why = e,
        ),
    }
}

/// A scanned navigation mesh as the model the `.ynv` view draws, the cell kept for the inspector
/// under `path`; `None` where it does not read or fit.
pub(in crate::state) fn as_ynv(
    path: &std::path::Path,
    resource: &Rpf9Resource,
    signature: Rpf9Signature,
    bytes: &[u8],
) -> Option<CNavMesh> {
    if signature.role() != Some(Rpf9Role::NavMesh) {
        return None;
    }
    let m = read_navmesh(resource.sections(bytes).0).ok()?;
    let mesh = cell_view(&m)?;
    crate::state::gta6_navmesh::remember(path, m);
    Some(mesh)
}

/// A cell as the model the `.ynv` view draws; `None` where it does not fit.
pub(in crate::state) fn cell_view(m: &or_io::gta6::headerless::NavMesh) -> Option<CNavMesh> {
    let vertices = (m.vertices.iter()).map(|q| CNavMeshCompressedVertex {
        data: *q,
        ..Default::default()
    });
    // ⚠ GTA V's edge names a polygon in fifteen bits: one past them leads nowhere in the view.
    let edges = (0..m.edges.len()).map(|i| crate::state::gta6_navmesh_edit::view_edge(m, i));
    let mut runs = crate::state::gta6_navmesh::link_runs(m);
    let mut polygons = Vec::with_capacity(m.polygons.len());
    for (p, run) in m.polygons.iter().zip(&mut runs) {
        let mut polygon = TNavMeshPoly {
            min_max: min_max(p.min_max),
            ..Default::default()
        };
        polygon.set_num_vertices(usize::from(p.corners)).ok()?;
        // Bits 0 and 7 are GTA V's small and water bits.
        polygon.set_as_integer1(p.flags);
        // ponytail: GTA V counts a polygon's links in three bits; the inspector lists them all.
        run.truncate(7);
        polygon.set_num_special_links(run.len()).ok()?;
        polygons.push(polygon);
    }
    let mut cells = [0; 32];
    cells[0] = m.cell;
    // Positions are quantised in the same box as the vertices; the heading has no field here.
    let links = (m.special_links.iter()).map(|l| CSpecialLinkInfo {
        link_from_pos_x: l.from[0],
        link_from_pos_y: l.from[1],
        link_from_pos_z: l.from[2],
        link_to_pos_x: l.to[0],
        link_to_pos_y: l.to[1],
        link_to_pos_z: l.to[2],
        original_link_from_poly: l.from_polygon,
        link_from_poly: l.from_polygon,
        original_link_to_poly: l.to_polygon,
        link_to_poly: l.to_polygon,
        ..Default::default()
    });
    let mesh = CNavMesh {
        index_of_mesh: m.cell,
        adjacent_meshes: CAdjacentNavmeshLookups {
            navmesh_indices: cells,
            ..Default::default()
        },
        compressed_vertex_array: Some(split(vertices.collect(), 6)),
        vertex_index_array: Some(split(m.indices.clone(), 2)),
        adjacent_polys_array: Some(split(edges.collect::<Result<_, _>>().ok()?, 8)),
        polys_array: Some(split(polygons, 48)),
        quad_tree: Some(Box::new(quad_tree(&m.tree))),
        special_links: links.collect(),
        special_links_indices: runs.concat(),
        ..Default::default()
    };
    Some(mesh)
}

/// `items` in sub-arrays of 16 KiB of `stride`-byte items, as a split array holds them.
fn split<T: or_io::decl::Owned + Clone>(items: Vec<T>, stride: usize) -> Box<AiSplitArray<T>>
where
    or_io::decl::Raw<T>: or_io::decl::Plain + or_io::decl::Element + or_io::decl::Param,
{
    let sub_arrays = (items.chunks(16384 / stride))
        .map(|chunk| SubArray {
            elements: chunk.to_vec(),
            ..Default::default()
        })
        .collect();
    Box::new(AiSplitArray {
        sub_arrays,
        ..Default::default()
    })
}

fn min_max([min_x, max_x, min_y, max_y, min_z, max_z]: [i16; 6]) -> TShortMinMax {
    TShortMinMax {
        min_x,
        max_x,
        min_y,
        max_y,
        min_z,
        max_z,
        ..Default::default()
    }
}

fn quad_tree(node: &NavNode) -> CNavMeshQuadTree {
    let vector = |[x, y, z]: [f32; 3]| Vector3 {
        x,
        y,
        z,
        ..Default::default()
    };
    let leaf = |polygons: &Vec<u16>| TNavMeshQuadTreeLeafData {
        polys: polygons.clone(),
        ..Default::default()
    };
    CNavMeshQuadTree {
        mins: vector(node.box_min),
        maxs: vector(node.box_max),
        leaf_data: node.polygons.as_ref().map(|p| Box::new(leaf(p))),
        children: (node.children.each_ref()).map(|c| c.as_deref().map(|c| Box::new(quad_tree(c)))),
        ..Default::default()
    }
}

/// A primitive child's shape; `None` for a geometry.
pub(crate) fn shape_name(shape: &ChildBound) -> Option<&'static str> {
    Some(match shape {
        ChildBound::Geometry(_) => return None,
        ChildBound::Sphere { .. } => tr!("sphere"),
        ChildBound::Capsule { .. } => tr!("capsule"),
        ChildBound::Box { .. } => tr!("box"),
        ChildBound::TaperedCapsule { .. } => tr!("tapered capsule"),
        ChildBound::Disc { .. } => tr!("disc"),
        ChildBound::Cylinder { .. } => tr!("cylinder"),
        ChildBound::Hull { .. } => tr!("hull of eight corners"),
        ChildBound::Frustum { .. } => tr!("frustum of two radii"),
    })
}

/// A bound's counts, its primitive children's dimensions and what is not read; where it is
/// `drawn`, also each geometry's primitives the view does not draw.
fn bound_lines(b: &Bound, drawn: bool, lines: &mut Vec<String>) {
    let (mut vertices, mut triangles, mut others, mut shapes) = (0, 0, 0, 0);
    let mut refused = Vec::new();
    let mut not_drawn = Vec::new();
    for (i, child) in b.children.iter().enumerate() {
        let g = match &child.bound {
            Some(Ok(ChildBound::Geometry(g))) => g,
            Some(Ok(shape)) => {
                shapes += 1;
                if let (Some(name), Some(([x, y, z], radius))) = (shape_name(shape), shape.extent())
                {
                    refused.push(tr!(
                        "Child {child} is a {shape}: half extents {x}, {y} and {z} m about its centre, radius {radius} m.",
                        child = i,
                        shape = name,
                        x = format!("{x:.4}"),
                        y = format!("{y:.4}"),
                        z = format!("{z:.4}"),
                        radius = format!("{radius:.4}"),
                    ));
                }
                continue;
            }
            Some(Err(e)) => {
                refused.push(tr!("Child {child}: {why}", child = i, why = e));
                continue;
            }
            None => continue,
        };
        vertices += g.vertices.len();
        let shapes = g.primitives.iter();
        let round = shapes.filter(|p| !matches!(p, Primitive::Triangle { .. }));
        let count = round.count();
        triangles += g.primitives.len() - count;
        others += count;
        if !g.unknown_shapes.is_empty() {
            let ends = (g.unknown_shapes.iter())
                .filter(|(_, why)| *why == UnknownShape::EndsOnOneVertex)
                .count();
            not_drawn.push(tr!(
                "Child {child}: {ends} cylinders name one vertex as both ends, so they state no axis and are drawn as a point marker; the BVH leaf of {off} cylinders disagrees with the box their fields give, and they are drawn from their ends.",
                child = i,
                ends = ends,
                off = g.unknown_shapes.len() - ends,
            ));
        }
    }
    if drawn {
        refused.extend(not_drawn);
    }
    lines.push(tr!(
        "A bound of {children} children: {vertices} vertices, {triangles} triangles and {others} spheres, capsules, boxes and cylinders.",
        children = b.children.len(),
        vertices = vertices,
        triangles = triangles,
        others = others,
    ));
    if shapes > 0 {
        lines.push(tr_n!(
            "{count} child is a primitive bound, drawn from its fields.",
            "{count} children are primitive bounds, drawn from their fields.",
            shapes
        ));
    }
    lines.extend(refused);
}

struct EffectsCache {
    loaded_from: Option<Option<std::path::PathBuf>>,
    defs: Option<ShaderDefinitions>,
}

impl EffectsCache {
    /// Ensures `defs` reflects `path`, reloading whenever the config root path changes.
    /// Returns `true` when a load/reload happened.
    fn ensure_loaded(&mut self, path: Option<std::path::PathBuf>) -> bool {
        if self.loaded_from.as_ref() == Some(&path) {
            return false;
        }
        let initial = self.loaded_from.is_none();
        if !initial || self.defs.is_none() {
            self.defs = path.as_deref().and_then(kept_effects);
        }
        self.loaded_from = Some(path);
        true
    }
}

/// GTA VI's effects from each `SGD5` container the app has read, which name a drawable's shaders.
// ponytail: one database for the whole app, which no view empties.
static EFFECTS: Mutex<EffectsCache> = Mutex::new(EffectsCache {
    loaded_from: None,
    defs: None,
});
/// How many times [`EFFECTS`] has learned a container's effects.
static EFFECTS_LEARNED: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct KeptState {
    started_for: Option<Option<std::path::PathBuf>>,
    loaded_for: Option<Option<std::path::PathBuf>>,
}

/// Tracks which `config_root()` path has started and finished loading kept effects, without holding [`EFFECTS`].
static KEPT_STATE: Mutex<KeptState> = Mutex::new(KeptState {
    started_for: None,
    loaded_for: None,
});

/// Where the effects the app has read are kept across runs.
// ⚠ Named anew when a kept effect gains a field an older file lacks: `gta6_effects.json` predates
// each constant's drawable place, which an absent value cannot tell from a buffer the engine fills.
fn kept_effects_path() -> Option<std::path::PathBuf> {
    crate::state::prefs::config_root().map(|root| root.join("gta6_effects_placed.json"))
}

fn effects() -> MutexGuard<'static, EffectsCache> {
    let path = kept_effects_path();
    let mut cache = EFFECTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if cache.ensure_loaded(path.clone()) {
        let mut kept = KEPT_STATE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        kept.loaded_for = Some(path);
    }
    cache
}

/// Whether the effects an earlier run kept have been read; the first call for a config folder starts reading them on a worker.
///
/// ⚠ The kept file is tens of megabytes of JSON: read on the UI thread it held a frame half a second.
pub(in crate::state) fn kept_effects_ready() -> bool {
    let path = kept_effects_path();
    let mut kept = KEPT_STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if kept.loaded_for.as_ref() == Some(&path) {
        return true;
    }
    if kept.started_for.as_ref() != Some(&path) {
        kept.started_for = Some(path);
        drop(kept);
        std::thread::spawn(|| drop(effects()));
    }
    false
}

/// The effects kept at `path`; `None` where there are none or they do not read.
fn kept_effects(path: &std::path::Path) -> Option<ShaderDefinitions> {
    let text = std::fs::read_to_string(path).ok()?;
    ShaderDefinitions::from_json(&text)
        .inspect_err(|e| tracing::warn!("{}: {e}", path.display()))
        .ok()
}

/// Keep effects, as `text` states them, at `path` for the next run.
fn keep_effects(path: &std::path::Path, text: serde_json::Result<String>) -> Result<(), String> {
    let text = text.map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Whether the app knows any GTA VI effect, read this run or kept from an earlier one.
pub(in crate::state) fn effects_known() -> bool {
    effects()
        .defs
        .as_ref()
        .is_some_and(|e| !e.shaders.is_empty())
}

/// The effect a shader's name hash names among those the app has read, else `hash_` and the hash.
pub(crate) fn effect_name(hash: u32) -> String {
    known_effect(hash).unwrap_or_else(|| format!("hash_{hash:08X}"))
}

/// The effect a shader's name hash names among those the app has read.
pub(crate) fn known_effect(hash: u32) -> Option<String> {
    (effects().defs.as_ref()).and_then(|e| e.name_material(hash, &[]).shader)
}

/// The effect whose name hashes to `hash`, among those the app has read.
pub(crate) fn effect_def(hash: u32) -> Option<ShaderDef> {
    (effects().defs.as_ref()).and_then(|e| e.shader(hash).cloned())
}

/// Keep the effects of `bytes`, an `SGD5` container, for the drawables' shaders; how many it holds.
pub(in crate::state) fn learn_effects(
    bytes: &[u8],
    platform: or_io::Platform,
) -> Result<usize, String> {
    let file = Sgd5File::open(bytes, platform).map_err(|e| e.to_string())?;
    let learned = shader_definitions("gta6", "gta6", std::slice::from_ref(&file));
    let count = learned.shaders.len();
    let fresh: HashSet<u32> = learned.shaders.iter().map(|s| s.name_hash).collect();
    let mut effects = effects();
    let known = effects
        .defs
        .get_or_insert_with(|| ShaderDefinitions::new("gta6", "gta6"));
    known.shaders.retain(|s| !fresh.contains(&s.name_hash));
    known.shaders.extend(learned.shaders);
    EFFECTS_LEARNED.fetch_add(1, Ordering::Relaxed);
    let text = (!known.shaders.is_empty()).then(|| known.to_json());
    drop(effects);
    if let (Some(path), Some(text)) = (kept_effects_path(), text) {
        if let Err(why) = keep_effects(&path, text) {
            tracing::warn!("the GTA VI effects read are not kept: {why}");
        }
    }
    Ok(count)
}

/// A stamp of what a drawable's lines read beside it: the effects, GTA V's parameter names and the texture names learned, the packs indexed, and the documents open.
pub(crate) fn drawable_lines_stamp(state: &crate::state::AppState) -> u64 {
    let mut hasher = DefaultHasher::new();
    EFFECTS_LEARNED.load(Ordering::Relaxed).hash(&mut hasher);
    shader_defs::is_installed().hash(&mut hasher);
    crate::state::ttpf_document::names_known().hash(&mut hasher);
    state.texture_packs_indexed().hash(&mut hasher);
    for doc in &state.documents {
        (doc.id, doc.payload_epoch()).hash(&mut hasher);
    }
    hasher.finish()
}

/// The name a texture key is looked up and drawn by: the one the app has learned, else `hash_` and the key.
pub(crate) fn texture_name(key: u64) -> String {
    crate::state::ttpf_document::known_name(key)
        .map_or_else(|| format!("hash_{key:016X}"), |n| n.to_ascii_lowercase())
}

/// GTA V's parameter names by hash, from the shader database installed; empty with none.
fn gta5_names() -> HashMap<u32, String> {
    shader_defs::with_installed(parameter_names).unwrap_or_default()
}

/// A parameter's name where GTA V's names hash to `hash`, else `hash_` and the hash.
fn parameter_name(names: &HashMap<u32, String>, hash: u32) -> String {
    names
        .get(&hash)
        .cloned()
        .unwrap_or_else(|| format!("hash_{hash:08X}"))
}

/// A shader's heading, then each parameter as the inspector lists it: its name, what it holds, and
/// whether that is a warning.
pub(crate) type Material = (String, Vec<(String, String, bool)>);

/// Each shader of `d`, the drawable of `doc`, as GTA V's material inspector lists a material: its
/// effect, then a row per parameter, a texture with what its key resolves to as the model view
/// binds it, a constant with its words and place.
pub(crate) fn material_rows(
    state: &crate::state::AppState,
    doc: crate::state::DocumentId,
    d: &Drawable,
) -> Vec<Material> {
    let names = gta5_names();
    let effects = effects();
    let mut out = Vec::new();
    for (i, s) in d.shaders.iter().enumerate() {
        let effect = (effects.defs.as_ref()).and_then(|e| e.shader(s.name_hash));
        let hash = format!("{:08X}", s.name_hash);
        let heading = match effect {
            Some(effect) => tr!(
                "Shader {index}: the effect {effect}, hash_{hash}",
                index = i,
                effect = effect.name,
                hash = hash,
            ),
            None => tr!(
                "Shader {index}: hash_{hash}, named only by its hash",
                index = i,
                hash = hash,
            ),
        };
        let mut rows = Vec::new();
        for (slot, key) in s.texture_keys.iter().enumerate() {
            let parameter = (s.parameters.iter()).find(|p| {
                matches!(p.value, ParameterValue::Texture { slot: at } if usize::from(at) == slot)
            });
            let name =
                parameter.map_or_else(|| "-".to_string(), |p| parameter_name(&names, p.hash));
            let (detail, warn) = texture_detail(state, doc, slot, *key);
            rows.push((name, detail, warn));
        }
        for p in &s.parameters {
            let (detail, warn) = match &p.value {
                ParameterValue::Texture { .. } => continue,
                ParameterValue::Constant {
                    buffer,
                    offset,
                    words,
                } => {
                    let (values, undeclared) = constant_values(words, effect, p.hash);
                    let at = tr!(
                        "buffer {buffer} +{offset}",
                        buffer = buffer,
                        offset = format!("{offset:#x}"),
                    );
                    match undeclared {
                        true => (
                            tr!(
                                "{values} · {at} · its effect does not declare it",
                                values = values,
                                at = at,
                            ),
                            true,
                        ),
                        false => (format!("{values} · {at}"), false),
                    }
                }
            };
            rows.push((parameter_name(&names, p.hash), detail, warn));
        }
        out.push((heading, rows));
    }
    out
}

/// Texture slot `slot` of `doc`'s drawable bound to `key`: the name the key is known by, and where
/// it resolves, or that none holds it. A key no pack of its install holds is no warning: nothing
/// the reader does would load it.
fn texture_detail(
    state: &crate::state::AppState,
    doc: crate::state::DocumentId,
    slot: usize,
    key: Option<u64>,
) -> (String, bool) {
    let Some(key) = key else {
        return (tr!("texture slot {slot} · unbound", slot = slot), false);
    };
    let known = texture_name(key);
    let found = crate::state::texture_resolution::probe(state, None, None, &known).found;
    let name = match known.starts_with("hash_") {
        true => known.clone(),
        false => format!("{known} ({key:016X})"),
    };
    match (found, state.held_by_no_pack(doc, &known)) {
        (Some(origin), _) => (
            tr!(
                "texture slot {slot} · {name}, from {source}",
                slot = slot,
                name = name,
                source = origin.describe(),
            ),
            false,
        ),
        (None, Some(folder)) => (
            tr!(
                "texture slot {slot} · {name} is in no texture pack under {folder}: there is no texture to load for this key.",
                slot = slot,
                name = name,
                folder = folder.display(),
            ),
            false,
        ),
        (None, None) => (
            tr!(
                "texture slot {slot} · {name} is unresolved: no open texture pack and no dictionary the app has read holds it.",
                slot = slot,
                name = name,
            ),
            true,
        ),
    }
}

/// A constant's words, as floats or unsigned integers where its effect declares them so and in
/// hex elsewhere, beside the effect's default where it sets one; and whether a known effect leaves
/// it undeclared.
fn constant_values(words: &[u32], effect: Option<&ShaderDef>, hash: u32) -> (String, bool) {
    use crate::state::gta6_constant_types as types;
    use or_io::gta5::shaders::shader_defs::ShaderParamValue;
    let def = effect.map(|e| drawable_parameter(e, hash));
    let declared = def.flatten();
    if let Some(stale) = declared.and_then(|d| types::stale(words, d)) {
        return (stale, false);
    }
    // Type 0x03 holds a table of 16 entries, which reads entry by entry.
    let remap = declared.is_some_and(types::is_remap);
    let integers = declared.is_some_and(|d| holds_integers(d) && !types::is_remap(d));
    let floats = declared.is_some_and(holds_floats);
    let shown = |words: &[u32]| {
        if let Some(entries) = types::remap_shown(words).filter(|_| remap) {
            return entries;
        }
        (words.iter())
            .map(|w| match (floats, integers) {
                (true, _) => f32::from_bits(*w).to_string(),
                (_, true) => w.to_string(),
                _ => format!("{w:#010X}"),
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let default = declared.and_then(|d| d.default.as_ref()).map(|d| match d {
        ShaderParamValue::Floats(f) => f.iter().map(|f| f.to_bits()).collect(),
        ShaderParamValue::Uints(w) => w.clone(),
    });
    let values = match default {
        Some(default) if default == words => {
            tr!("{values}, the effect's default", values = shown(words))
        }
        Some(default) => tr!(
            "{values}, where the effect's default is {default}",
            values = shown(words),
            default = shown(&default),
        ),
        None => shown(words),
    };
    (values, matches!(def, Some(None)))
}

/// Each parameter of each of `shaders`: its name, and whether its effect declares it as floats.
pub(crate) fn parameter_rows(shaders: &[Shader]) -> Vec<Vec<(String, bool)>> {
    let (names, effects) = (gta5_names(), effects());
    let row = |s: &Shader, hash| {
        let effect = (effects.defs.as_ref()).and_then(|e| e.shader(s.name_hash));
        let def = effect.and_then(|e| drawable_parameter(e, hash));
        (parameter_name(&names, hash), def.is_some_and(holds_floats))
    };
    (shaders.iter())
        .map(|s| s.parameters.iter().map(|p| row(s, p.hash)).collect())
        .collect()
}

/// Each constant of `s`, shader `index`, with its buffer, offset and words, as floats where its
/// effect declares floats; and whether the effect declares it, where the effect is known.
fn constant_lines(
    index: usize,
    s: &Shader,
    effect: Option<&ShaderDef>,
    names: &HashMap<u32, String>,
    lines: &mut Vec<String>,
) {
    for p in &s.parameters {
        let ParameterValue::Constant {
            buffer,
            offset,
            words,
        } = &p.value
        else {
            continue;
        };
        let (values, undeclared) = constant_values(words, effect, p.hash);
        let parameter = parameter_name(names, p.hash);
        lines.push(match undeclared {
            true => tr!(
                "Shader {shader}, constant {parameter}: buffer {buffer}, offset {offset}, {values}; its effect does not declare it.",
                shader = index,
                parameter = parameter,
                buffer = buffer,
                offset = offset,
                values = values,
            ),
            false => tr!(
                "Shader {shader}, constant {parameter}: buffer {buffer}, offset {offset}, {values}.",
                shader = index,
                parameter = parameter,
                buffer = buffer,
                offset = offset,
                values = values,
            ),
        });
    }
}

/// A drawable's counts, its shaders' lines where `shaders`, and what is not read.
fn drawable_lines(d: &Drawable, shaders: bool, lines: &mut Vec<String>) {
    let (mut geometries, mut triangles, mut positions) = (0, 0, 0);
    let mut refused = Vec::new();
    for (l, models) in d.levels.iter().enumerate() {
        for (m, model) in models.iter().flatten().enumerate() {
            for (g, geometry) in model.geometries.iter().enumerate() {
                geometries += 1;
                let why = match geometry {
                    Ok(geometry) => {
                        triangles += geometry.triangles.len();
                        match &geometry.positions {
                            Ok(_) => {
                                positions += 1;
                                continue;
                            }
                            Err(e) => e.to_string(),
                        }
                    }
                    Err(e) => e.to_string(),
                };
                refused.push(tr!(
                    "Level {level}, model {model}, geometry {geometry}: {why}",
                    level = l,
                    model = m,
                    geometry = g,
                    why = why,
                ));
            }
        }
    }
    let keys: usize = d
        .shaders
        .iter()
        .map(|s| s.texture_keys.iter().flatten().count())
        .sum();
    lines.push(tr!(
        "A drawable named {name}: {shaders} shaders with {keys} texture keys, {geometries} geometries, {triangles} triangles, and positions read in {positions} of the geometries.",
        name = d.name,
        shaders = d.shaders.len(),
        keys = keys,
        geometries = geometries,
        triangles = triangles,
        positions = positions,
    ));
    let effects = effects();
    let gta5 = gta5_names();
    let listed = if shaders { d.shaders.as_slice() } else { &[] };
    for (i, s) in listed.iter().enumerate() {
        let effect = (effects.defs.as_ref()).and_then(|e| e.shader(s.name_hash));
        match effect {
            None => lines.push(tr!(
                "Shader {index} is named only by its hash, hash_{hash}, and binds {keys} texture keys.",
                index = i,
                hash = format!("{:08X}", s.name_hash),
                keys = s.texture_keys.iter().flatten().count(),
            )),
            Some(effect) => {
                let named = (s.parameters.iter())
                    .filter(|p| drawable_parameter(effect, p.hash).is_some())
                    .count();
                let names: Vec<String> = (s.parameters.iter())
                    .map(|p| parameter_name(&gta5, p.hash))
                    .collect();
                lines.push(tr!(
                    "Shader {index} is the effect {effect}, hash_{hash}, and binds {keys} texture keys. The effect declares {named} of its {count} parameters: {names}.",
                    index = i,
                    effect = effect.name,
                    hash = format!("{:08X}", s.name_hash),
                    keys = s.texture_keys.iter().flatten().count(),
                    named = named,
                    count = s.parameters.len(),
                    names = names.join(", "),
                ));
            }
        }
        constant_lines(i, s, effect, &gta5, lines);
    }
    drop(effects);
    lines.extend(
        d.embedded
            .as_deref()
            .map(crate::state::gta6_fragment::surfaces_line),
    );
    lines.extend(refused);
}

#[cfg(test)]
mod tests {
    use super::*;
    use or_io::gta5::shaders::shader_defs::{ShaderDef, ShaderParamDef, ShaderParamKind};
    use or_io::gta6::hash::name_hash32;

    fn param(name_hash: u32, semantic_hash: Option<u32>, kind: ShaderParamKind) -> ShaderParamDef {
        ShaderParamDef {
            name: format!("hash_{name_hash:08X}"),
            name_hash,
            kind,
            array_len: 1,
            register: 0,
            cbuffer: None,
            drawable_place: None,
            semantic: None,
            semantic_hash,
            ui_name: None,
            default: None,
            preset_default: None,
        }
    }

    #[test]
    fn effects_kept_by_one_run_are_read_back_by_the_next_and_a_damaged_file_is_none() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let path = dir.path().join("kept").join("gta6_effects.json");
        assert!(kept_effects(&path).is_none(), "nothing is kept yet");
        let mut defs = ShaderDefinitions::new("gta6", "gta6");
        defs.shaders.push(ShaderDef {
            name: "effect_kept".to_string(),
            name_hash: name_hash32(b"effect_kept"),
            effect: "effect_kept".to_string(),
            draw_bucket: None,
            vertex_type: 0,
            traits: Vec::new(),
            parameters: vec![param(0x1111_0001, None, ShaderParamKind::Texture)],
        });
        keep_effects(&path, defs.to_json()).expect("kept");
        let read = kept_effects(&path).expect("read back");
        assert_eq!(read.shaders.len(), 1);
        assert_eq!(read.shaders[0].name, "effect_kept");
        assert_eq!(read.shaders[0].parameters[0].name_hash, 0x1111_0001);
        std::fs::write(&path, b"{ not json").expect("damaged");
        assert!(kept_effects(&path).is_none());
    }

    #[test]
    fn effects_cache_reloads_when_the_config_path_changes() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let write_one = |name: &str| {
            let path = dir.path().join(name).join("gta6_effects_placed.json");
            let mut defs = ShaderDefinitions::new("gta6", "gta6");
            defs.shaders.push(ShaderDef {
                name: name.to_string(),
                name_hash: name_hash32(name.as_bytes()),
                effect: name.to_string(),
                draw_bucket: None,
                vertex_type: 0,
                traits: Vec::new(),
                parameters: Vec::new(),
            });
            keep_effects(&path, defs.to_json()).expect("kept");
            path
        };
        let first = write_one("first_effect");
        let second = write_one("second_effect");
        let mut cache = EffectsCache {
            loaded_from: None,
            defs: None,
        };
        assert!(cache.ensure_loaded(Some(first.clone())));
        assert_eq!(cache.defs.as_ref().unwrap().shaders[0].name, "first_effect");
        assert!(!cache.ensure_loaded(Some(first)));
        assert!(cache.ensure_loaded(Some(second)));
        assert_eq!(
            cache.defs.as_ref().unwrap().shaders[0].name,
            "second_effect"
        );
    }
}
