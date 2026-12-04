//! GTA VI's ped catalogues: a headerless RBM body whose root (`hash_8DCB4CF5`) holds two lists of
//! kits, typed from the value tree the table-form reader decodes.
//!
//! A kit of the first list states the assets of a part of a ped, a state at a time: a drawable,
//! its albedo, normal and material maps, each a 64-bit name word. A kit of the second list names
//! kits and a state of each. ⚠ A member is found by its name hash in the body's own table, never
//! by an offset, and the members this reader does not follow stay in the generic tree.

use crate::hash::literal_string_hash as lit;
use crate::meta::binary::hash_index::default_hash_index;
use crate::meta::binary::pso::table_form;
use crate::meta::{MetaInstance, Value};

/// The root class of a ped catalogue.
pub const CATALOGUE: u32 = 0x8DCB_4CF5;
/// The root's list of asset kit lists.
const ASSET_LISTS: u32 = 0x0526_9A03;
/// The root's list of set kit lists.
const SET_LISTS: u32 = 0x9BCF_5F90;
/// A kit's own name hash, in both kinds of kit and in a set kit's member.
const KIT_ID: u32 = 0x6512_1749;
/// A state's name hash, in an asset kit's state and in a set kit's member.
const STATE_NAME: u32 = 0x3EAD_DCD7;
/// The structure of a state that holds its four assets.
const STATE_ASSETS: u32 = 0xE7CB_9E1B;
/// The map of a state's assets beyond the four.
const MORE_ASSETS: u32 = 0xB70A_22C1;
/// The cull group hash a state belongs to.
const CULL_GROUP: u32 = 0x1D52_BC91;
/// The map of 256-bit cull masks a state applies to other cull groups.
const CULL_MASKS: u32 = 0x35FF_19D7;
/// The map of tiered 256-bit cull masks (`target_group -> { tier -> [u8; 32] }`) a state applies
/// to other cull groups; tiers 1 and 2 hold border bits for posed/overlapping garments.
const CULL_MASKS_TIERED: u32 = 0x3B76_01DE;
/// The name hash of the layered material an asset kit's part is drawn in.
const LAYERED: u32 = 0xE13E_BAF8;
/// A set kit's members.
const SET_MEMBERS: u32 = 0xFB5B_B20D;

/// Why a ped catalogue is not read.
#[derive(Debug, thiserror::Error)]
pub enum PedCatalogueError {
    #[error(transparent)]
    Meta(#[from] crate::meta::MetaError),
    #[error("the root structure {0:#010X} is no ped catalogue (hash_8DCB4CF5)")]
    NotACatalogue(u32),
    #[error("{what}: {why}")]
    Broken { what: String, why: &'static str },
}

type Result<T> = std::result::Result<T, PedCatalogueError>;

fn broken<T>(what: impl Into<String>, why: &'static str) -> Result<T> {
    Err(PedCatalogueError::Broken {
        what: what.into(),
        why,
    })
}

/// A ped catalogue: its lists of asset kits and of set kits, as the body orders them.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct PedCatalogue {
    pub asset_lists: Vec<Vec<AssetKit>>,
    pub set_lists: Vec<Vec<SetKit>>,
}

/// A kit that states the assets of one part, a state at a time.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AssetKit {
    /// The kit's own name hash (`hash_65121749`).
    pub id: u32,
    pub template_name: u32,
    pub category: u32,
    pub states: Vec<AssetState>,
    /// The name hash of the palette its maps are tinted by, 0 for none, and the row of it each
    /// of its three tints picks; a tint of 255 picks none.
    pub palette: u32,
    pub tints: [u8; 3],
    /// The name hash of the layered material its part is drawn in, 0 for none: a key of the
    /// materials a build's materials files state.
    pub layered: u32,
    /// Its `PropertyTags`, each key with its values, in the body's order.
    #[serde(default)]
    pub tags: Vec<(u32, Vec<u32>)>,
}

impl AssetKit {
    /// The values of its tag `key`; empty where it states none.
    pub fn tag(&self, key: u32) -> &[u32] {
        (self.tags.iter())
            .find_map(|(k, values)| (*k == key).then_some(&values[..]))
            .unwrap_or(&[])
    }
}

/// One state of an asset kit: the 64-bit name words of its drawable and its three maps.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AssetState {
    /// The state's name hash (`hash_3EADDCD7`).
    pub name: u32,
    pub drawable: u64,
    pub albedo: u64,
    pub normal: u64,
    pub material: u64,
    /// The map of further assets (`hash_B70A22C1`), in the body's order: each key with its
    /// `AssetName` word, 0 for an asset that states none (one of four words).
    pub more: Vec<(u32, u64)>,
    /// The cull group hash this state belongs to (`hash_1D52BC91`), 0 for none.
    #[serde(default)]
    pub cull_group: u32,
    /// The 256-bit cull masks this state applies to other parts' cull groups (`hash_35FF19D7`).
    #[serde(default)]
    pub cull_masks: Vec<(u32, [u8; 32])>,
}

impl AssetState {
    /// The `AssetName` word of the further asset of key `key`, where the state has one.
    pub fn more_asset(&self, key: u32) -> Option<u64> {
        (self.more.iter()).find_map(|(k, word)| (*k == key && *word != 0).then_some(*word))
    }
}

/// A kit that names asset kits and a state of each.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SetKit {
    pub id: u32,
    pub template_name: u32,
    pub scale: f32,
    pub members: Vec<SetMember>,
    /// Its `PropertyTags`, each key with its values, in the body's order.
    pub tags: Vec<(u32, Vec<u32>)>,
}

impl SetKit {
    /// The values of its tag `key`; empty where it states none.
    pub fn tag(&self, key: u32) -> &[u32] {
        (self.tags.iter())
            .find_map(|(k, values)| (*k == key).then_some(&values[..]))
            .unwrap_or(&[])
    }
}

/// A member of a set kit: a kit's name hash and a state's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SetMember {
    pub kit: u32,
    pub state: u32,
}

impl PedCatalogue {
    pub fn asset_kits(&self) -> impl Iterator<Item = &AssetKit> {
        self.asset_lists.iter().flatten()
    }

    pub fn set_kits(&self) -> impl Iterator<Item = &SetKit> {
        self.set_lists.iter().flatten()
    }

    /// How many members of its set kits name an asset kit of this catalogue and a state of it.
    pub fn members_resolved(&self) -> usize {
        let states: std::collections::HashSet<(u32, u32)> = (self.asset_kits())
            .flat_map(|kit| kit.states.iter().map(|s| (kit.id, s.name)))
            .collect();
        (self.set_kits().flat_map(|kit| &kit.members))
            .filter(|m| states.contains(&(m.kit, m.state)))
            .count()
    }

    /// The set kits whose `kitType` tag is `Character`, or `AnimalCharacter` in a creature's
    /// catalogue: each a whole look the ped can take.
    // A tag's key and values are data hashes, which fold case; a member's name does not.
    pub fn characters(&self) -> impl Iterator<Item = &SetKit> {
        let looks = [b"Character".as_slice(), b"AnimalCharacter"].map(crate::string_hash);
        (self.set_kits()).filter(move |kit| {
            (kit.tag(crate::string_hash(b"kitType")).iter()).any(|t| looks.contains(t))
        })
    }

    /// The asset kits `set` wears and the state of each, its member sets expanded in place; a
    /// member that names no kit of this catalogue is left out.
    pub fn worn<'a>(&'a self, set: &SetKit) -> Vec<(&'a AssetKit, u32)> {
        let mut out = Vec::new();
        self.expand(set, &mut vec![set.id], &mut out);
        out
    }

    fn expand<'a>(&'a self, set: &SetKit, open: &mut Vec<u32>, out: &mut Vec<(&'a AssetKit, u32)>) {
        for member in &set.members {
            if let Some(kit) = self.asset_kits().find(|k| k.id == member.kit) {
                out.push((kit, member.state));
            } else if let Some(inner) = self.set_kits().find(|k| k.id == member.kit) {
                // A set that names a set being expanded would loop.
                if !open.contains(&inner.id) {
                    open.push(inner.id);
                    self.expand(inner, open, out);
                    open.pop();
                }
            }
        }
    }

    /// State `state` of `kit` as a ped wears it: each of its four words and each further asset
    /// from the nearest of the kit, the kit it takes its template from, and so on up, whose
    /// state of that name states it; 0 and none where none does.
    pub fn worn_state(&self, kit: &AssetKit, state: u32) -> AssetState {
        let mut worn = AssetState {
            name: state,
            drawable: 0,
            albedo: 0,
            normal: 0,
            material: 0,
            more: Vec::new(),
            cull_group: 0,
            cull_masks: Vec::new(),
        };
        let mut at = kit;
        // A chain of templates no longer than the kits there are: one that loops ends.
        for _ in 0..=self.asset_kits().count() {
            if let Some(own) = at.states.iter().find(|s| s.name == state) {
                let words = [
                    (&mut worn.drawable, own.drawable),
                    (&mut worn.albedo, own.albedo),
                    (&mut worn.normal, own.normal),
                    (&mut worn.material, own.material),
                ];
                for (word, stated) in words {
                    if *word == 0 {
                        *word = stated;
                    }
                }
                for (key, word) in &own.more {
                    if *word != 0 && worn.more_asset(*key).is_none() {
                        worn.more.push((*key, *word));
                    }
                }
                if worn.cull_group == 0 {
                    worn.cull_group = own.cull_group;
                }
                for (target, mask) in &own.cull_masks {
                    if *target != 0 && worn.cull_masks.iter().all(|(t, _)| t != target) {
                        worn.cull_masks.push((*target, *mask));
                    }
                }
            }
            match self
                .asset_kits()
                .find(|k| k.id == at.template_name && k.id != 0)
            {
                Some(template) => at = template,
                None => break,
            }
        }
        worn
    }

    /// The combined 256-bit cull mask applied to `target_group` by every worn state in `states`
    /// other than kit `skip_kit`.
    pub fn cull_mask_for(
        states: &[(u32, &AssetState)],
        target_group: u32,
        skip_kit: u32,
    ) -> [u8; 32] {
        let mut out = [0u8; 32];
        if target_group == 0 {
            return out;
        }
        for &(kit_id, state) in states {
            if kit_id == skip_kit {
                continue;
            }
            for &(target, mask) in &state.cull_masks {
                if target == target_group {
                    for (dst, src) in out.iter_mut().zip(mask) {
                        *dst |= src;
                    }
                }
            }
        }
        out
    }

    /// The palette and tints `kit` is worn in: its own where it names a palette, else those of
    /// the nearest kit it takes its template from that names one.
    pub fn worn_palette(&self, kit: &AssetKit) -> Option<(u32, [u8; 3])> {
        let mut at = kit;
        for _ in 0..=self.asset_kits().count() {
            if at.palette != 0 {
                return Some((at.palette, at.tints));
            }
            at = (self.asset_kits()).find(|k| k.id == at.template_name && k.id != 0)?;
        }
        None
    }

    /// The layered material `kit` is worn in: its own where it names one, else that of the
    /// nearest kit it takes its template from that names one; 0 where none does.
    pub fn worn_layered(&self, kit: &AssetKit) -> u32 {
        let mut at = kit;
        for _ in 0..=self.asset_kits().count() {
            if at.layered != 0 {
                return at.layered;
            }
            match (self.asset_kits()).find(|k| k.id == at.template_name && k.id != 0) {
                Some(template) => at = template,
                None => break,
            }
        }
        0
    }

    /// The values of tag `key` on `kit`, or on the nearest kit it takes its template from that
    /// states it; empty where none does.
    pub fn worn_tag<'a>(&'a self, kit: &'a AssetKit, key: u32) -> &'a [u32] {
        let mut at = kit;
        for _ in 0..=self.asset_kits().count() {
            let values = at.tag(key);
            if !values.is_empty() {
                return values;
            }
            match (self.asset_kits()).find(|k| k.id == at.template_name && k.id != 0) {
                Some(template) => at = template,
                None => break,
            }
        }
        &[]
    }

    /// The drawable word of state `state` of `kit`, its own or a template's; 0 where none
    /// states one.
    pub fn drawable(&self, kit: &AssetKit, state: u32) -> u64 {
        self.worn_state(kit, state).drawable
    }
}

/// Whether a headerless RBM virtual section's root block is a ped catalogue's.
pub fn is_ped_catalogue(virtual_section: &[u8]) -> bool {
    super::map::root_type(virtual_section) == Some(CATALOGUE)
}

/// Whether a PSO body's bytes name the catalogue's class and both its lists, as the always-loaded
/// catalogue of a build is stored; its value tree reads with [`read_tree`].
pub fn is_pso_catalogue(body: &[u8]) -> bool {
    let holds =
        |hash: u32| (body.windows(4)).any(|w| w == hash.to_le_bytes() || w == hash.to_be_bytes());
    body.starts_with(b"PSIN") && holds(CATALOGUE) && holds(ASSET_LISTS) && holds(SET_LISTS)
}

/// The ped catalogue a headerless RBM resource holds, from its two inflated sections.
pub fn open(virtual_section: &[u8], physical: &[u8]) -> Result<PedCatalogue> {
    let root = super::map::root_type(virtual_section).unwrap_or(0);
    if root != CATALOGUE {
        return Err(PedCatalogueError::NotACatalogue(root));
    }
    let model = crate::meta::binary::rbm::gta6::read_model(virtual_section, physical)?;
    read_tree(&table_form::decode(&model)?)
}

/// The members of `instance` this reader follows, by the name the value tree gives each hash.
struct Members<'a>(&'a MetaInstance);

impl<'a> Members<'a> {
    fn get(&self, hash: u32) -> Option<&'a Value> {
        self.0.get(&default_hash_index().name_or_literal(hash))
    }

    /// A hash string member's hash; 0 where the body leaves it empty.
    fn hash(&self, hash: u32) -> u32 {
        match self.get(hash) {
            Some(Value::Hash(h)) => h.hash,
            _ => 0,
        }
    }

    /// A 64-bit name word; 0 where the body leaves it empty.
    fn word(&self, hash: u32) -> u64 {
        match self.get(hash) {
            Some(Value::UInt(word)) => *word,
            Some(Value::Int(word)) => *word as u64,
            _ => 0,
        }
    }

    /// The structures of an array member, which a body must state.
    fn structures(&self, hash: u32, what: &str) -> Result<Vec<Members<'a>>> {
        let Some(Value::Array(items)) = self.get(hash) else {
            return broken(what, "is not an array the body states");
        };
        (items.iter())
            .map(|item| match item {
                Value::Struct(s) => Ok(Members(s)),
                _ => broken(what, "holds an item that is no structure in place"),
            })
            .collect()
    }
}

/// The ped catalogue `tree` states, the value tree the table-form reader decodes of its body.
pub fn read_tree(tree: &MetaInstance) -> Result<PedCatalogue> {
    let _names = crate::meta::binary::hash_index::title_names();
    if tree.type_name != default_hash_index().name_or_literal(CATALOGUE) {
        return broken("the root", "the value tree is not of the catalogue's class");
    }
    let root = Members(tree);
    let kits = |lists: u32, what: &str| -> Result<Vec<Vec<Members>>> {
        (root.structures(lists, what)?.iter())
            .map(|list| list.structures(lit(b"Kits"), what))
            .collect()
    };
    let asset_lists = (kits(ASSET_LISTS, "the asset kit lists")?.iter())
        .map(|list| list.iter().map(asset_kit).collect())
        .collect::<Result<_>>()?;
    let set_lists = (kits(SET_LISTS, "the set kit lists")?.iter())
        .map(|list| list.iter().map(set_kit).collect())
        .collect::<Result<_>>()?;
    Ok(PedCatalogue {
        asset_lists,
        set_lists,
    })
}

fn asset_kit(kit: &Members) -> Result<AssetKit> {
    let states = (kit
        .structures(lit(b"States"), "an asset kit's states")?
        .iter())
    .map(|state| {
        let Some(Value::Struct(assets)) = state.get(STATE_ASSETS) else {
            return broken("an asset kit's state", "has no structure of assets");
        };
        let assets = Members(assets);
        Ok(AssetState {
            name: state.hash(STATE_NAME),
            drawable: assets.word(lit(b"Drawable")),
            albedo: assets.word(lit(b"Albedo")),
            normal: assets.word(lit(b"Normal")),
            material: assets.word(lit(b"Material")),
            more: match assets.get(MORE_ASSETS) {
                Some(Value::Map(pairs)) => pairs.iter().map(further_asset).collect(),
                _ => Vec::new(),
            },
            cull_group: state.hash(CULL_GROUP),
            cull_masks: cull_masks_of(state),
        })
    })
    .collect::<Result<_>>()?;
    Ok(AssetKit {
        id: kit.hash(KIT_ID),
        template_name: kit.hash(lit(b"TemplateName")),
        category: kit.hash(lit(b"Category")),
        states,
        palette: kit.hash(lit(b"Palette")),
        tints: [b"Tint0", b"Tint1", b"Tint2"].map(|tint| kit.word(lit(tint)) as u8),
        layered: kit.hash(LAYERED),
        tags: property_tags(kit),
    })
}

fn property_tags(kit: &Members) -> Vec<(u32, Vec<u32>)> {
    match kit.get(lit(b"PropertyTags")) {
        Some(Value::Map(pairs)) => (pairs.iter())
            .map(|(key, values)| match values {
                Value::Array(items) => (hash_of(key), items.iter().map(hash_of).collect()),
                _ => (hash_of(key), Vec::new()),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// A pair of a state's map of further assets: its key, and the `AssetName` word its structure
/// states (0 where it states none).
fn further_asset((key, value): &(Value, Value)) -> (u32, u64) {
    let key = hash_of(key);
    let word = match value {
        Value::Struct(asset) | Value::Pointer(Some(asset)) => {
            Members(asset).word(lit(b"AssetName"))
        }
        _ => 0,
    };
    (key, word)
}

/// Decode a 32-byte cull mask value (`ByteArray` or 32-element integer `Array`).
fn decode_cull_mask(value: &Value) -> Option<[u8; 32]> {
    match value {
        Value::ByteArray(bytes) => bytes.as_slice().try_into().ok(),
        Value::Array(items) if items.len() == 32 => {
            let mut out = [0u8; 32];
            for (dst, item) in out.iter_mut().zip(items) {
                *dst = match item {
                    Value::UInt(v) => *v as u8,
                    Value::Int(v) => *v as u8,
                    _ => return None,
                };
            }
            Some(out)
        }
        _ => None,
    }
}

/// A state's combined map of 256-bit cull masks (`hash_35FF19D7` plus tier-1 masks from
/// `hash_3B7601DE`): each target cull group hash with its 32-byte bitmask.
fn cull_masks_of(state: &Members) -> Vec<(u32, [u8; 32])> {
    let mut out: Vec<(u32, [u8; 32])> = Vec::new();
    let mut merge = |target: u32, mask: [u8; 32]| {
        if target == 0 {
            return;
        }
        if let Some((_, existing)) = out.iter_mut().find(|(t, _)| *t == target) {
            for (dst, src) in existing.iter_mut().zip(mask) {
                *dst |= src;
            }
        } else {
            out.push((target, mask));
        }
    };
    if let Some(Value::Map(pairs)) = state.get(CULL_MASKS) {
        for (key, value) in pairs {
            if let Some(mask) = decode_cull_mask(value) {
                merge(hash_of(key), mask);
            }
        }
    }
    if let Some(Value::Map(pairs)) = state.get(CULL_MASKS_TIERED) {
        for (key, value) in pairs {
            let target = hash_of(key);
            if let Value::Map(tiers) = value {
                for (tier_key, tier_val) in tiers {
                    let is_base_tier = matches!(tier_key, Value::Int(1 | 2) | Value::UInt(1 | 2));
                    if is_base_tier {
                        if let Some(mask) = decode_cull_mask(tier_val) {
                            merge(target, mask);
                        }
                    }
                }
            }
        }
    }
    out
}

/// A map key's or a tag value's hash; 0 for a value that is no hash.
fn hash_of(value: &Value) -> u32 {
    match value {
        Value::Hash(h) => h.hash,
        Value::UInt(word) => *word as u32,
        _ => 0,
    }
}

fn set_kit(kit: &Members) -> Result<SetKit> {
    let members = (kit.structures(SET_MEMBERS, "a set kit's members")?.iter())
        .map(|member| SetMember {
            kit: member.hash(KIT_ID),
            state: member.hash(STATE_NAME),
        })
        .collect();
    Ok(SetKit {
        id: kit.hash(KIT_ID),
        template_name: kit.hash(lit(b"TemplateName")),
        scale: match kit.get(lit(b"Scale")) {
            Some(Value::Float(scale)) => *scale as f32,
            _ => 0.0,
        },
        members,
        tags: property_tags(kit),
    })
}

#[cfg(test)]
mod tests;
