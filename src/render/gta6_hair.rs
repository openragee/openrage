//! GTA VI strand hair (scalp hair, beards, eyebrows, eyelashes) loaded from
//! `packs/base/secondary_motion/characters_secondary_motion_asset_map`,
//! `packs/base/secondary_motion/characters_secondary_motion`, and
//! `packs/base/secondary_motion/material_databases/hair_color_database`.
//!
//! `or_renderer::gta6::hair` makes the guide strands read here into the ribbons `MeshletScene`
//! is handed.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use or_io::container::rpf::{read_rpf9_body, Gta6Mount, GtaViKeys, Rpf9Sections, RPF9_SLOT};
use or_io::gta6::hash::name_hash64;
use or_io::gta6::headerless::{self, ClothKind, ClothMesh};
use or_io::gta6::ped_catalogue::{PedCatalogue, SetKit};
use or_io::meta::{MetaInstance, SchemaLibrary, Value};
use or_io::string_hash;
use or_renderer::game_shaders::meshlets::HairVertex;
use or_renderer::gta6::hair::{ribbons, DEFAULT_GRADIENT};
use or_renderer::gta6::ped_pose::PedPose;

const ASSET_MAP_ARCHIVE: &str = "packs/base/secondary_motion/characters_secondary_motion_asset_map";
const CLOTH_ARCHIVE: &str = "packs/base/secondary_motion/characters_secondary_motion";
const COLOR_DB_ARCHIVE: &str = "packs/base/secondary_motion/material_databases/hair_color_database";

/// PropertyTag key on a hair/beard/brow/lash AssetKit naming its default hair colour.
const TAG_DEFAULT_COLOR: u32 = 0xF7B1_4EB8;
/// PropertyTag key on a character's colour-override AssetKit: `[category_hash, color_hash]`.
const TAG_COLOR_OVERRIDE: u32 = 0xB28C_2B3F;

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
    pub(crate) fn load(rpf9: &crate::state::rpf::Rpf9Session, root: &Path) -> Option<Self> {
        let Ok(keys) = crate::state::rpf9_scan::rpf9_table::keys(rpf9) else {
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

        let vertices = ribbons(&parts, pose);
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
