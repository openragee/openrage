//! GTA VI strand hair (scalp hair, beards, eyebrows, eyelashes) loaded from
//! `packs/base/secondary_motion/characters_secondary_motion_asset_map`,
//! `packs/base/secondary_motion/characters_secondary_motion`, and
//! `packs/base/secondary_motion/material_databases/hair_color_database`.
//!
//! Guide strands are skinned to the active `PedPose`, interpolated across their root triangles
//! into dense tapered ribbons, and uploaded to `MeshletScene` so the game's deferred lighting
//! pipeline shades them alongside the ped's meshlet surfaces.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use glam::Vec3;
use or_io::container::rpf::{read_rpf9_body, Gta6Mount, GtaViKeys, Rpf9Sections, RPF9_SLOT};
use or_io::gta6::hash::name_hash64;
use or_io::gta6::headerless::{self, ClothKind, ClothMesh};
use or_io::gta6::ped_catalogue::{PedCatalogue, SetKit};
use or_io::meta::{MetaInstance, SchemaLibrary, Value};
use or_io::string_hash;
use or_renderer::game_shaders::meshlets::HairVertex;

use super::gta6_ped_pose::PedPose;

const ASSET_MAP_ARCHIVE: &str = "packs/base/secondary_motion/characters_secondary_motion_asset_map";
const CLOTH_ARCHIVE: &str = "packs/base/secondary_motion/characters_secondary_motion";
const COLOR_DB_ARCHIVE: &str = "packs/base/secondary_motion/material_databases/hair_color_database";

/// PropertyTag key on a hair/beard/brow/lash AssetKit naming its default hair colour.
const TAG_DEFAULT_COLOR: u32 = 0xF7B1_4EB8;
/// PropertyTag key on a character's colour-override AssetKit: `[category_hash, color_hash]`.
const TAG_COLOR_OVERRIDE: u32 = 0xB28C_2B3F;

const CAT_BEARD: u32 = 0x44D2_709F;
const CAT_BROWS: u32 = 0x7C50_AD43;
const CAT_LASHES: u32 = 0x83A6_64E7;

/// Fallback natural dark-brown sRGB gradient when no colour tag matches `hair_color_database`.
const DEFAULT_GRADIENT: [[f32; 3]; 4] = [
    [0.10, 0.07, 0.05],
    [0.14, 0.10, 0.07],
    [0.18, 0.13, 0.09],
    [0.21, 0.15, 0.11],
];

/// Maximum interpolated child strands generated across all hair parts of one ped.
const MAX_CHILD_STRANDS: usize = 36_000;

static ACTIVE: Mutex<Option<Arc<Vec<HairVertex>>>> = Mutex::new(None);

/// Set the active strand hair ribbon vertices for the ped currently being rendered.
pub(crate) fn set_active(vertices: Option<Arc<Vec<HairVertex>>>) {
    *ACTIVE.lock().unwrap_or_else(|p| p.into_inner()) = vertices;
}

/// The active ped's strand hair ribbon vertices, if any.
pub(crate) fn active() -> Option<Arc<Vec<HairVertex>>> {
    ACTIVE.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// Indexed secondary-motion hair asset map, cloth body offsets, and colour database from `packs.rpf`.
pub(crate) struct HairLibrary {
    packs_path: PathBuf,
    /// Worn drawable 64-bit name hash -> list of `characters_secondary_motion` entry `name64` keys.
    asset_map: HashMap<u64, Vec<u64>>,
    /// `characters_secondary_motion` entry `name64` -> absolute body offset in `packs.rpf`.
    cloth_offsets: HashMap<u64, u64>,
    /// Case-insensitive joaat hash of `UniqueName` -> 4-stop sRGB gradient `[Color0..Color3]`.
    colors: HashMap<u32, [[f32; 3]; 4]>,
}

impl HairLibrary {
    /// Load the secondary-motion asset map, cloth entry index, and hair colour database from `root`.
    pub(crate) fn load(root: &Path) -> Option<Self> {
        let Ok(keys) = crate::state::rpf9_scan::rpf9_table::keys() else {
            tracing::warn!("could not load GTA VI keys to build hair library");
            return None;
        };
        let packs_path = root.join("packs.rpf");
        match Self::load_inner(&packs_path, &keys) {
            Ok(lib) => {
                tracing::info!(
                    drawables = lib.asset_map.len(),
                    cloth_entries = lib.cloth_offsets.len(),
                    colors = lib.colors.len(),
                    "loaded GTA VI strand hair library"
                );
                Some(lib)
            }
            Err(why) => {
                tracing::warn!("GTA VI strand hair library unavailable: {why}");
                None
            }
        }
    }

    fn load_inner(packs_path: &Path, keys: &GtaViKeys) -> Result<Self, String> {
        let mut file =
            File::open(packs_path).map_err(|e| format!("open {}: {e}", packs_path.display()))?;
        let mount = Gta6Mount::open_root(&mut file, keys)
            .map_err(|e| format!("mount {}: {e}", packs_path.display()))?;

        let asset_map = load_asset_map(&mut file, &mount, keys)?;
        let cloth_offsets = load_cloth_index(&mut file, &mount, keys)?;
        let colors = load_color_database(&mut file, &mount, keys).unwrap_or_else(|e| {
            tracing::warn!("hair_color_database unavailable, using fallback colour: {e}");
            HashMap::new()
        });

        Ok(Self {
            packs_path: packs_path.to_path_buf(),
            asset_map,
            cloth_offsets,
            colors,
        })
    }

    /// Build skinned, interpolated strand hair ribbons for all hair/beard/brow/lash parts worn by
    /// `character` in `body`.
    pub(crate) fn build_for_kit(
        &self,
        body: &PedCatalogue,
        character: &SetKit,
        pose: Option<&PedPose>,
    ) -> Vec<HairVertex> {
        let worn = body.worn(character);
        let overrides = collect_color_overrides(body, character, &worn);
        let Ok(file) = File::open(&self.packs_path) else {
            return Vec::new();
        };

        let mut parts: Vec<(u32, [[f32; 3]; 4], ClothMesh)> = Vec::new();
        for (kit, state_name) in &worn {
            let state = body.worn_state(kit, *state_name);
            if state.drawable == 0 {
                continue;
            }
            let Some(cloth_keys) = self.asset_map.get(&state.drawable) else {
                continue;
            };
            let color_hash = overrides
                .get(&kit.category)
                .copied()
                .or_else(|| body.worn_tag(kit, TAG_DEFAULT_COLOR).first().copied());
            let gradient = color_hash
                .and_then(|h| self.colors.get(&h).copied())
                .unwrap_or(DEFAULT_GRADIENT);
            for &cloth_key in cloth_keys {
                let Some(&offset) = self.cloth_offsets.get(&cloth_key) else {
                    continue;
                };
                let Ok((find, bytes)) = read_rpf9_body(&file, offset, 32 << 20) else {
                    continue;
                };
                let Some(sections) = Rpf9Sections::of(&find, &bytes) else {
                    continue;
                };
                let Ok(cloth) =
                    headerless::read_cloth(&sections.virtual_section, Some(&sections.physical))
                else {
                    continue;
                };
                if let ClothKind::Mesh(mesh) = cloth.kind {
                    if mesh.points_per_strand >= 2 && mesh.vertex_count > 0 {
                        parts.push((kit.category, gradient, *mesh));
                    }
                }
            }
        }
        if parts.is_empty() {
            return Vec::new();
        }

        // Distribute our child-strand budget across all hair meshes proportionally to root area.
        let total_tris: usize = parts.iter().map(|(_, _, m)| m.triangles.len().max(1)).sum();
        let mut vertices = Vec::new();
        let mut strand_seed = 1u32;
        for (category, gradient, mesh) in &parts {
            let share = ((MAX_CHILD_STRANDS * mesh.triangles.len().max(1)) / total_tris.max(1))
                .max(usize::from(mesh.vertex_count));
            emit_cloth_mesh(
                mesh,
                *category,
                *gradient,
                pose,
                share,
                &mut strand_seed,
                &mut vertices,
            );
        }
        tracing::info!(
            parts = parts.len(),
            vertices = vertices.len(),
            "built GTA VI strand hair ribbons"
        );
        vertices
    }
}

fn open_nested_archive(
    file: &mut File,
    mount: &Gta6Mount,
    keys: &GtaViKeys,
    path: &str,
) -> Result<Gta6Mount, String> {
    let hash = name_hash64(path.as_bytes());
    let entry = mount
        .archive
        .entries
        .iter()
        .find(|e| e.name64 == hash)
        .ok_or_else(|| format!("nested archive {path} not found"))?;
    mount
        .open_nested(file, entry, keys)
        .map_err(|e| format!("open nested {path}: {e}"))
}

fn load_asset_map(
    file: &mut File,
    mount: &Gta6Mount,
    keys: &GtaViKeys,
) -> Result<HashMap<u64, Vec<u64>>, String> {
    let child = open_nested_archive(file, mount, keys, ASSET_MAP_ARCHIVE)?;
    let entry = child
        .archive
        .entries
        .first()
        .ok_or_else(|| "characters_secondary_motion_asset_map is empty".to_string())?;
    let start = child
        .absolute_start(entry)
        .ok_or_else(|| "asset map entry has no absolute offset".to_string())?;
    let (find, bytes) = read_rpf9_body(file, start + RPF9_SLOT, 64 << 20)
        .map_err(|e| format!("read asset map: {e}"))?;
    let sections =
        Rpf9Sections::of(&find, &bytes).ok_or_else(|| "asset map is no resource".to_string())?;
    let index = headerless::read_asset_index(&sections.virtual_section, None)
        .map_err(|e| format!("parse asset map: {e}"))?;
    let v = &sections.virtual_section;
    let mut map = HashMap::with_capacity(index.assets.len());
    for (drawable_word, rec_off) in index.assets {
        let rec = rec_off as usize;
        if rec + 4 > v.len() {
            continue;
        }
        let byte_len = u32::from_le_bytes(v[rec..rec + 4].try_into().unwrap()) as usize;
        let count = byte_len / 8;
        let data_start = rec + 4;
        if data_start + count * 8 > v.len() || count == 0 {
            continue;
        }
        let mut keys_out = Vec::with_capacity(count);
        for i in 0..count {
            let at = data_start + i * 8;
            let k = u64::from_le_bytes(v[at..at + 8].try_into().unwrap());
            if k != 0 {
                keys_out.push(k);
            }
        }
        if !keys_out.is_empty() {
            map.insert(drawable_word, keys_out);
        }
    }
    Ok(map)
}

fn load_cloth_index(
    file: &mut File,
    mount: &Gta6Mount,
    keys: &GtaViKeys,
) -> Result<HashMap<u64, u64>, String> {
    let child = open_nested_archive(file, mount, keys, CLOTH_ARCHIVE)?;
    let mut map = HashMap::with_capacity(child.archive.entries.len());
    for entry in &child.archive.entries {
        if let Some(start) = child.absolute_start(entry) {
            map.insert(entry.name64, start + RPF9_SLOT);
        }
    }
    Ok(map)
}

fn load_color_database(
    file: &mut File,
    mount: &Gta6Mount,
    keys: &GtaViKeys,
) -> Result<HashMap<u32, [[f32; 3]; 4]>, String> {
    let hash = name_hash64(COLOR_DB_ARCHIVE.as_bytes());
    let entry = mount
        .archive
        .entries
        .iter()
        .find(|e| e.name64 == hash)
        .ok_or_else(|| format!("{COLOR_DB_ARCHIVE} not found in packs.rpf"))?;
    let bytes = mount
        .read_entry_decrypted(&mut *file, entry, keys)
        .map_err(|e| format!("decrypt hair_color_database: {e}"))?;
    let root = or_io::meta::binary::parse_meta_binary(&SchemaLibrary::default(), &bytes)
        .map_err(|e| format!("parse hair_color_database RBF0: {e}"))?;
    Ok(extract_hair_colors(&root))
}

fn extract_hair_colors(root: &MetaInstance) -> HashMap<u32, [[f32; 3]; 4]> {
    let mut out = HashMap::new();
    let Some(colors_val) = root.get("Colors") else {
        return out;
    };
    let mut items: Vec<&MetaInstance> = Vec::new();
    match colors_val {
        Value::Array(arr) => {
            for v in arr {
                if let Value::Struct(s) = v {
                    items.push(s);
                }
            }
        }
        Value::Struct(s) => {
            for (_, v) in &s.fields {
                match v {
                    Value::Array(arr) => {
                        for item in arr {
                            if let Value::Struct(inst) = item {
                                items.push(inst);
                            }
                        }
                    }
                    Value::Struct(inst) => items.push(inst),
                    _ => {}
                }
            }
        }
        Value::Map(pairs) => {
            for (_, v) in pairs {
                if let Value::Struct(s) = v {
                    items.push(s);
                }
            }
        }
        _ => {}
    }

    for item in items {
        let name = item_name(item);
        let Some(name) = name else {
            continue;
        };
        let c0 = vec3_field(item, "Color0");
        let c1 = vec3_field(item, "Color1").or(c0);
        let c2 = vec3_field(item, "Color2").or(c1);
        let c3 = vec3_field(item, "Color3").or(c2);
        if let (Some(c0), Some(c1), Some(c2), Some(c3)) = (c0, c1, c2, c3) {
            out.insert(string_hash(name.as_bytes()), [c0, c1, c2, c3]);
        }
    }
    out
}

fn item_name(item: &MetaInstance) -> Option<String> {
    if let Some(Value::String(s)) = item.get("key") {
        let trimmed = s.trim_end_matches('\0');
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    match item.get("UniqueName") {
        Some(Value::String(s)) if !s.is_empty() => Some(s.trim_end_matches('\0').to_string()),
        Some(Value::Struct(s)) => match s.get("Content") {
            Some(Value::String(text)) if !text.is_empty() => {
                Some(text.trim_end_matches('\0').to_string())
            }
            Some(Value::ByteArray(bytes)) => {
                let text = String::from_utf8_lossy(bytes);
                let trimmed = text.trim_end_matches('\0');
                (!trimmed.is_empty()).then(|| trimmed.to_string())
            }
            _ => None,
        },
        _ => None,
    }
}

fn vec3_field(inst: &MetaInstance, name: &str) -> Option<[f32; 3]> {
    match inst.get(name)? {
        Value::Vec3(v) => Some(*v),
        Value::Vec4(v) => Some([v[0], v[1], v[2]]),
        Value::Struct(s) => {
            let x = float_field(s, "x")?;
            let y = float_field(s, "y")?;
            let z = float_field(s, "z")?;
            Some([x, y, z])
        }
        _ => None,
    }
}

fn float_field(inst: &MetaInstance, name: &str) -> Option<f32> {
    match inst.get(name)? {
        Value::Float(f) => Some(*f as f32),
        Value::Int(i) => Some(*i as f32),
        Value::UInt(u) => Some(*u as f32),
        _ => None,
    }
}

fn collect_color_overrides(
    body: &PedCatalogue,
    character: &SetKit,
    worn: &[(&or_io::gta6::ped_catalogue::AssetKit, u32)],
) -> HashMap<u32, u32> {
    let mut map = HashMap::new();
    let mut ingest = |vals: &[u32]| {
        for pair in vals.as_chunks::<2>().0 {
            if pair[0] != 0 && pair[1] != 0 {
                map.insert(pair[0], pair[1]);
            }
        }
    };
    ingest(character.tag(TAG_COLOR_OVERRIDE));
    for (kit, _) in worn {
        ingest(body.worn_tag(kit, TAG_COLOR_OVERRIDE));
    }
    map
}

fn srgb_to_linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn eval_gradient(gradient: &[[f32; 3]; 4], t: f32, shade_mul: f32) -> [f32; 3] {
    let scaled = t.clamp(0.0, 1.0) * 3.0;
    let idx = (scaled.floor() as usize).min(2);
    let frac = scaled - idx as f32;
    let a = gradient[idx];
    let b = gradient[idx + 1];
    [
        srgb_to_linear(a[0] + (b[0] - a[0]) * frac) * shade_mul,
        srgb_to_linear(a[1] + (b[1] - a[1]) * frac) * shade_mul,
        srgb_to_linear(a[2] + (b[2] - a[2]) * frac) * shade_mul,
    ]
}

fn width_for_category(category: u32) -> (f32, f32) {
    match category {
        CAT_LASHES => (0.00045, 0.00012),
        CAT_BROWS => (0.00075, 0.00020),
        CAT_BEARD => (0.00105, 0.00028),
        _ => (0.00155, 0.00042),
    }
}

fn emit_cloth_mesh(
    mesh: &ClothMesh,
    category: u32,
    gradient: [[f32; 3]; 4],
    pose: Option<&PedPose>,
    max_strands: usize,
    seed: &mut u32,
    out: &mut Vec<HairVertex>,
) {
    let n_guides = usize::from(mesh.vertex_count);
    let k = mesh.points_per_strand;
    if n_guides == 0 || k < 2 || mesh.points.len() < n_guides * k {
        return;
    }

    // Skin every guide strand point once.
    let mut guides: Vec<Vec3> = Vec::with_capacity(n_guides * k);
    for s in 0..n_guides {
        let bones = mesh.bones.get(s).copied().unwrap_or([0; 8]);
        let weights = mesh.weights.get(s).copied().unwrap_or([0; 8]);
        for j in 0..k {
            let p = mesh.points[s * k + j];
            let v = Vec3::new(p[0], p[1], p[2]);
            let posed = match pose {
                Some(pose) => pose.skin_point(&mesh.bone_hashes, bones, weights, v),
                None => v,
            };
            guides.push(posed);
        }
    }

    let (root_w, tip_w) = width_for_category(category);
    let mut scratch = vec![Vec3::ZERO; k];

    if mesh.triangles.is_empty() {
        for s in 0..n_guides {
            scratch.copy_from_slice(&guides[s * k..(s + 1) * k]);
            let shade = strand_shade(seed);
            emit_strand_ribbon(&scratch, root_w, tip_w, &gradient, shade, out);
        }
        return;
    }

    // Compute root triangle areas to distribute child strands evenly over the scalp.
    let mut areas = Vec::with_capacity(mesh.triangles.len());
    let mut total_area = 0.0f32;
    for &[i0, i1, i2] in &mesh.triangles {
        let (a, b, c) = (usize::from(i0), usize::from(i1), usize::from(i2));
        if a >= n_guides || b >= n_guides || c >= n_guides {
            areas.push(0.0);
            continue;
        }
        let r0 = guides[a * k];
        let r1 = guides[b * k];
        let r2 = guides[c * k];
        let area = 0.5 * (r1 - r0).cross(r2 - r0).length();
        areas.push(area);
        total_area += area;
    }
    if total_area <= 1e-8 {
        return;
    }

    // Target density scaled by category (denser for scalp hair, lighter for lashes/brows).
    let per_cm2 = match category {
        CAT_LASHES => 45.0,
        CAT_BROWS => 55.0,
        CAT_BEARD => 38.0,
        _ => 42.0,
    };
    let desired = ((total_area * 10_000.0 * per_cm2) as usize)
        .max(mesh.triangles.len() * 2)
        .min(max_strands);

    for (tri_idx, &[i0, i1, i2]) in mesh.triangles.iter().enumerate() {
        let area = areas[tri_idx];
        if area <= 1e-10 {
            continue;
        }
        let (a, b, c) = (usize::from(i0), usize::from(i1), usize::from(i2));
        let count = (((area / total_area) * desired as f32).round() as usize).clamp(1, 24);
        let g0 = &guides[a * k..(a + 1) * k];
        let g1 = &guides[b * k..(b + 1) * k];
        let g2 = &guides[c * k..(c + 1) * k];

        for m in 0..count {
            // Quasi-random uniform barycentric sample inside the root triangle.
            let r1 = hash_f32(seed);
            let r2 = hash_f32(seed);
            let sq = r1.sqrt();
            let w0 = 1.0 - sq;
            let w1 = sq * (1.0 - r2);
            let w2 = sq * r2;

            // Subtle frizz/flyaway jitter toward the tips for organic volume.
            let jx = (hash_f32(seed) - 0.5) * 0.0022;
            let jy = (hash_f32(seed) - 0.5) * 0.0022;
            let jz = (hash_f32(seed) - 0.5) * 0.0014;
            let jitter = Vec3::new(jx, jy, jz);
            let jitter_scale = match category {
                CAT_LASHES => 0.12,
                CAT_BROWS => 0.20,
                CAT_BEARD => 0.45,
                _ => 1.0,
            };

            let inv_km1 = 1.0 / (k - 1) as f32;
            for j in 0..k {
                let t = j as f32 * inv_km1;
                scratch[j] = g0[j] * w0 + g1[j] * w1 + g2[j] * w2 + jitter * (t * jitter_scale);
            }
            let shade = strand_shade(seed);
            let w_var = 0.85 + 0.30 * hash_f32(seed);
            // Slightly boost the first sample of each triangle to ensure solid scalp coverage.
            let root_boost = if m == 0 { 1.15 } else { 1.0 };
            emit_strand_ribbon(
                &scratch,
                root_w * w_var * root_boost,
                tip_w * w_var,
                &gradient,
                shade,
                out,
            );
        }
    }
}

fn emit_strand_ribbon(
    pts: &[Vec3],
    root_w: f32,
    tip_w: f32,
    gradient: &[[f32; 3]; 4],
    shade: f32,
    out: &mut Vec<HairVertex>,
) {
    let k = pts.len();
    if k < 2 {
        return;
    }
    let inv_km1 = 1.0 / (k - 1) as f32;
    let tangent_at = |i: usize| -> Vec3 {
        let d = if i == 0 {
            pts[1] - pts[0]
        } else if i + 1 == k {
            pts[k - 1] - pts[k - 2]
        } else {
            pts[i + 1] - pts[i - 1]
        };
        d.try_normalize().unwrap_or(Vec3::NEG_Z)
    };

    for i in 0..(k - 1) {
        let t0 = i as f32 * inv_km1;
        let t1 = (i + 1) as f32 * inv_km1;
        let p0 = pts[i];
        let p1 = pts[i + 1];
        if p0.distance_squared(p1) <= 1e-10 {
            continue;
        }
        let tan0 = tangent_at(i);
        let tan1 = tangent_at(i + 1);
        let w0 = root_w + (tip_w - root_w) * t0 * t0;
        let w1 = root_w + (tip_w - root_w) * t1 * t1;
        let c0 = eval_gradient(gradient, t0, shade);
        let c1 = eval_gradient(gradient, t1, shade);

        let v0l = HairVertex {
            pos_width: [p0.x, p0.y, p0.z, -w0],
            tangent_along: [tan0.x, tan0.y, tan0.z, t0],
            color_across: [c0[0], c0[1], c0[2], -1.0],
        };
        let v0r = HairVertex {
            pos_width: [p0.x, p0.y, p0.z, w0],
            tangent_along: [tan0.x, tan0.y, tan0.z, t0],
            color_across: [c0[0], c0[1], c0[2], 1.0],
        };
        let v1l = HairVertex {
            pos_width: [p1.x, p1.y, p1.z, -w1],
            tangent_along: [tan1.x, tan1.y, tan1.z, t1],
            color_across: [c1[0], c1[1], c1[2], -1.0],
        };
        let v1r = HairVertex {
            pos_width: [p1.x, p1.y, p1.z, w1],
            tangent_along: [tan1.x, tan1.y, tan1.z, t1],
            color_across: [c1[0], c1[1], c1[2], 1.0],
        };
        out.extend_from_slice(&[v0l, v0r, v1r, v0l, v1r, v1l]);
    }
}

fn next_u32(seed: &mut u32) -> u32 {
    let mut x = *seed;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *seed = x;
    x
}

fn hash_f32(seed: &mut u32) -> f32 {
    (next_u32(seed) >> 8) as f32 / ((1u32 << 24) as f32)
}

fn strand_shade(seed: &mut u32) -> f32 {
    0.86 + 0.28 * hash_f32(seed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strand_ribbon_emits_two_triangles_per_segment_with_tapered_widths() {
        let pts = [
            Vec3::new(0.0, 0.0, 1.70),
            Vec3::new(0.0, 0.02, 1.65),
            Vec3::new(0.0, 0.04, 1.58),
        ];
        let mut out = Vec::new();
        emit_strand_ribbon(&pts, 0.002, 0.0005, &DEFAULT_GRADIENT, 1.0, &mut out);
        assert_eq!(out.len(), 12);
        assert!((out[0].pos_width[3] - (-0.002)).abs() < 1e-6);
        assert!((out[1].pos_width[3] - 0.002).abs() < 1e-6);
        assert!((out[8].pos_width[3] - 0.0005).abs() < 1e-6);
        assert_eq!(out[0].color_across[3], -1.0);
        assert_eq!(out[1].color_across[3], 1.0);
    }
}
