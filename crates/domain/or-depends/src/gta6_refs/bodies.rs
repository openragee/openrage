//! What the bodies of the kinds round 41 left out state and hold, each through the reader its kind
//! has: animation resources, expression sets and frame filters, the skeletons of models, a
//! fragment's children, particle effects, ped catalogues and asset lists, audio game data, and the
//! metadata trees of ped and vehicle definitions and handling entries.
//!
//! ⚠ Widths: an animation set, a bone, an expression set, a sound and a handling entry are named by
//! a 32-bit hash, a ped asset and a texture by a 64-bit key; a model and a particle asset by the
//! 64-bit hash of a stem where the text is stated, else by the 32-bit hash a tree states.

use or_io::gta6::anim::{AnimResource, Expressions, RootKind};
use or_io::gta6::audio_data::AudioData;
use or_io::gta6::hash::{name_hash32, name_hash64};
use or_io::gta6::headerless::{Bone, Dictionary, Entry, Fragment, ParticleEffects};
use or_io::gta6::ped_assets::PedAssetList;
use or_io::gta6::ped_catalogue::PedCatalogue;
use or_io::meta::{MetaInstance, Value};

use super::read::add_states;
use super::{Expect, Facts, Key, Place};

/// The kind of a frame filter, listed as an entry under its dictionary's place.
pub const FRAME_FILTER: &str = "frame filter";
/// The kind of an animation record, listed as an entry under its dictionary's place.
pub const ANIMATION_RECORD: &str = "animation record";

/// An animation resource holds its key where it is a clip dictionary, its sets and their
/// animations, and states the sets other bodies store and the clip dictionaries its motions draw on.
pub(super) fn animations(resource: &AnimResource, facts: &mut Facts) {
    if resource.root == RootKind::ClipDictionary {
        let key = Key::H32(resource.key);
        facts.provides.push((Expect::ClipDictionary, key));
    }
    let mut states = Vec::new();
    for set in &resource.sets {
        facts
            .provides
            .push((Expect::AnimationSet, Key::H32(set.key)));
        for animation in &set.animations {
            let member = (Expect::Member, Key::H32(animation.key));
            facts.provides.push(member);
            states.push(member);
        }
    }
    let sets = (resource.external_sets.iter()).map(|&key| (Expect::AnimationSet, Key::H32(key)));
    let dictionaries =
        (resource.dictionaries.iter()).map(|&key| (Expect::ClipDictionary, Key::H32(key)));
    states.extend(sets.chain(dictionaries));
    add_states(states, facts);
}

/// An expression set holds its key and names the bones it reads and those it drives.
pub(super) fn expressions(set: &Expressions, facts: &mut Facts) {
    facts
        .provides
        .push((Expect::ExpressionSet, Key::H32(set.key)));
    let tracks = (set.bones.tracks.iter()).chain(set.outputs.iter().flat_map(|o| &o.tracks));
    let bones = tracks.map(|&(id, _)| (Expect::Bone, Key::H32(id)));
    add_states(bones.collect(), facts);
}

/// A dictionary's frame filters and animation records, each an entry of its own under the
/// dictionary's place that names the bones it weights or sets, and held by the dictionary by its
/// code; `false` where the dictionary holds neither.
pub(super) fn filters(
    dictionary: &Dictionary,
    facts: &mut Facts,
    entries: &mut Vec<Facts>,
) -> bool {
    let mut members = Vec::new();
    for (code, entry) in &dictionary.entries {
        let (kind, name, bones): (&str, &str, Vec<u32>) = match entry {
            Ok(Entry::FrameFilter { name, tracks }) => (
                FRAME_FILTER,
                name.as_str(),
                tracks.iter().map(|t| t.track).collect(),
            ),
            Ok(Entry::AnimationRecord { name, bones }) => (
                ANIMATION_RECORD,
                name.as_str(),
                bones.iter().map(|b| b.bone).collect(),
            ),
            _ => continue,
        };
        let member = (Expect::Member, Key::H32(*code));
        facts.provides.push(member);
        members.push(member);
        let leaf = name.rsplit('/').next().unwrap_or(name);
        let mut own = Facts {
            place: Place {
                file: facts.place.file.clone(),
                inner: (facts.place.inner.iter().cloned())
                    .chain([leaf.to_string()])
                    .collect(),
            },
            kind: kind.to_string(),
            provides: vec![member],
            states: Vec::new(),
        };
        // 0 and 0xFFFFFFFF name no track.
        let named = bones.into_iter().filter(|b| *b != 0 && *b != u32::MAX);
        add_states(
            named.map(|b| (Expect::Bone, Key::H32(b))).collect(),
            &mut own,
        );
        entries.push(own);
    }
    let any = !members.is_empty();
    add_states(members, facts);
    any
}

/// A model holds the bones of its skeleton.
pub(super) fn bones<'a>(bones: impl IntoIterator<Item = &'a Bone>, facts: &mut Facts) {
    let held = bones.into_iter().map(|b| (Expect::Bone, Key::H32(b.hash)));
    facts.provides.extend(held);
}

/// A fragment holds each group that holds a child, by the hash of the group's bone.
pub(super) fn children(fragment: &Fragment, facts: &mut Facts) {
    let mut members = Vec::new();
    for group in &fragment.groups {
        if group.children.is_empty() && group.second_set.is_empty() {
            continue;
        }
        let member = (Expect::Member, Key::H32(group.bone_hash));
        facts.provides.push(member);
        members.push(member);
    }
    add_states(members, facts);
}

/// A particle effects body states the textures its particle rules bind and the models they and
/// its mesh domains draw.
pub(super) fn particles(effects: &ParticleEffects, facts: &mut Facts) {
    let rules = &effects.particles;
    let textures = rules.iter().flat_map(|p| p.texture_keys);
    let drawables = (rules.iter().flat_map(|p| &p.drawables)).map(|d| d.name.as_str());
    let meshes = (effects.emitters.iter())
        .flat_map(|e| e.domains.iter().flatten())
        .filter_map(|d| d.model.as_ref())
        .map(|(name, _)| name.as_str());
    add_states(particle_states(textures, drawables.chain(meshes)), facts);
}

/// Each texture by its 64-bit key, 0 naming none, and each model by the 64-bit hash of its stem:
/// the part after a dictionary's `/`, less every ending.
pub(super) fn particle_states<'a>(
    textures: impl IntoIterator<Item = u64>,
    models: impl IntoIterator<Item = &'a str>,
) -> Vec<(Expect, Key)> {
    let textures = (textures.into_iter())
        .filter(|key| *key != 0)
        .map(|key| (Expect::Texture, Key::H64(key)));
    let models = models.into_iter().filter_map(|name| {
        let leaf = name.rsplit('/').next().unwrap_or(name);
        let stem = leaf.split('.').next().unwrap_or(leaf);
        (!stem.is_empty()).then(|| (Expect::Model, Key::H64(name_hash64(stem.as_bytes()))))
    });
    textures.chain(models).collect()
}

/// A ped catalogue states each state's drawable as a model and its albedo, normal and material as
/// entries of an asset list, all by 64-bit words.
pub(super) fn catalogue(catalogue: &PedCatalogue, facts: &mut Facts) {
    let mut states = Vec::new();
    for state in catalogue.asset_kits().flat_map(|kit| &kit.states) {
        if state.drawable != 0 {
            states.push((Expect::Model, Key::H64(state.drawable)));
        }
        for word in [state.albedo, state.normal, state.material] {
            if word != 0 {
                states.push((Expect::PedAsset, Key::H64(word)));
            }
        }
    }
    add_states(states, facts);
}

/// A ped asset list holds its entries by their keys and states the key of each texture they name.
pub(super) fn asset_list(list: &PedAssetList, facts: &mut Facts) {
    let mut states = Vec::new();
    let maps = [
        &list.albedos,
        &list.normals,
        &list.materials,
        &list.wrinkles,
    ];
    for (key, entry) in maps.into_iter().flatten() {
        facts.provides.push((Expect::PedAsset, Key::H64(*key)));
        let textures = (entry.names.iter()).filter(|(_, texture)| *texture != 0);
        states.extend(textures.map(|&(_, texture)| (Expect::Texture, Key::H64(texture))));
    }
    add_states(states, facts);
}

/// Audio game data holds each item by its index key, the hash of its name.
pub(super) fn sounds(data: &AudioData, facts: &mut Facts) {
    let items = data
        .index
        .iter()
        .map(|&(key, _)| (Expect::Sound, Key::H32(key)));
    facts.provides.extend(items);
}

/// The members of a ped definition that name another file, and what each names.
const PED: &[(&str, &[Expect])] = &[
    ("Name", &[Expect::Model, Expect::TextureDictionary]),
    ("PropsName", &[Expect::Model]),
    ("ClipDictionaryName", &[Expect::ClipDictionary]),
    ("ExpressionSetName", &[Expect::ExpressionSet]),
    ("PedVoiceGroup", &[Expect::Sound]),
    ("AnimalAudioObject", &[Expect::Sound]),
];
/// The members of a vehicle definition that name another file, and what each names.
const VEHICLE: &[(&str, &[Expect])] = &[
    ("modelName", &[Expect::Model]),
    ("txdName", &[Expect::TextureDictionary]),
    ("handlingId", &[Expect::Handling]),
    ("audioNameHash", &[Expect::Sound]),
    ("ptfxAssetName", &[Expect::ParticleAsset]),
    ("animConvRoofDictName", &[Expect::ClipDictionary]),
];
/// A member of a definition and the kinds of file its value may name.
type MemberKinds = (&'static str, &'static [Expect]);
const DEFINITIONS: [(&str, &[MemberKinds]); 2] = [
    ("CPedModelInfo__InitData", PED),
    ("CVehicleModelInfo__InitData", VEHICLE),
];
/// A handling entry, held by the name its member states.
const HANDLING: (&str, &str) = ("CHandlingData", "handlingName");

/// What the ped definitions, vehicle definitions and handling entries anywhere in `root` name and
/// hold; a member a tree leaves out or leaves empty names nothing.
pub(super) fn tree(root: &MetaInstance, facts: &mut Facts) {
    let mut states = Vec::new();
    visit(root, facts, &mut states);
    add_states(states, facts);
}

fn visit(inst: &MetaInstance, facts: &mut Facts, states: &mut Vec<(Expect, Key)>) {
    for (structure, members) in DEFINITIONS {
        if !is_named(&inst.type_name, structure) {
            continue;
        }
        for (member, expects) in members {
            let Some(name) = member_of(inst, member).and_then(named) else {
                continue;
            };
            states.extend((expects.iter()).filter_map(|e| Some((*e, name.key(*e)?))));
        }
    }
    if is_named(&inst.type_name, HANDLING.0) {
        if let Some(name) = member_of(inst, HANDLING.1).and_then(named) {
            facts.provides.push((Expect::Handling, Key::H32(name.hash)));
        }
    }
    for (_, value) in &inst.fields {
        visit_value(value, facts, states);
    }
}

fn visit_value(value: &Value, facts: &mut Facts, states: &mut Vec<(Expect, Key)>) {
    match value {
        Value::Struct(inner) | Value::Pointer(Some(inner)) => visit(inner, facts, states),
        Value::Array(items) => {
            for item in items {
                visit_value(item, facts, states);
            }
        }
        Value::Map(pairs) => {
            for (_, item) in pairs {
                visit_value(item, facts, states);
            }
        }
        _ => {}
    }
}

/// Whether `name`, as a value tree spells a structure or a member, is `literal`: spelt, with `::`
/// for `__`, or as `hash_` and the literal hash it goes by in a body's own table.
pub(super) fn is_named(name: &str, literal: &str) -> bool {
    if name == literal || name.replace("::", "__") == literal {
        return true;
    }
    let hash = or_io::literal_string_hash(literal.as_bytes());
    name.eq_ignore_ascii_case(&format!("hash_{hash:08X}"))
}

fn member_of<'a>(inst: &'a MetaInstance, literal: &str) -> Option<&'a Value> {
    (inst.fields.iter()).find_map(|(name, value)| is_named(name, literal).then_some(value))
}

/// A name a member states: its text where the tree has it, and its 32-bit hash.
struct Named {
    text: Option<String>,
    hash: u32,
}

impl Named {
    /// The key it names a file of kind `expect` by: 64 bits from the text, or the 32-bit hash
    /// where that kind is named by one; `None` for a 64-bit kind whose text the tree lacks.
    fn key(&self, expect: Expect) -> Option<Key> {
        let wide = self
            .text
            .as_deref()
            .map(|t| Key::H64(name_hash64(t.as_bytes())));
        match expect {
            Expect::Model | Expect::ParticleAsset => Some(wide.unwrap_or(Key::H32(self.hash))),
            Expect::TextureDictionary | Expect::Drawable | Expect::Fragment => wide,
            _ => Some(Key::H32(self.hash)),
        }
    }
}

fn named(value: &Value) -> Option<Named> {
    match value {
        Value::String(text) if !text.is_empty() => Some(Named {
            hash: name_hash32(text.as_bytes()),
            text: Some(text.clone()),
        }),
        Value::Hash(h) if h.hash != 0 => Some(Named {
            text: (!h.raw.is_empty() && !h.raw.starts_with("hash_")).then(|| h.raw.clone()),
            hash: h.hash,
        }),
        _ => None,
    }
}
