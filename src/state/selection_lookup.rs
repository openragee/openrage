//! Format-specific lookup helpers that resolve a [`SelectionKey`] against a document payload.

use or_io::gta5::drawable::DrawableTarget;
use or_io::gta5::PtxFxList;

use super::particle_target::{on_particle_target, ParticleTarget};
use super::selection::{DictPart, SelectionKey};
use super::textures::Lookup;
use super::DocPayload;

/// The hash a fragment's physics level `level`, 0 the highest, holds its bound's Outline row under.
pub fn physics_bound_hash(level: usize) -> u32 {
    (level as u32).wrapping_add(1)
}

/// A drawable dictionary's entry hashes, at either target.
fn ydd_codes(payload: &DocPayload) -> Option<&[u32]> {
    match payload {
        DocPayload::Resource(or_io::Asset::DrawableDict(dict)) => Some(&dict.codes),
        DocPayload::Resource(or_io::Asset::DrawableDictGen9(dict)) => Some(&dict.codes),
        _ => None,
    }
}

pub fn ydd_selected_entry_hash(payload: &DocPayload, selection: SelectionKey) -> Option<u32> {
    let codes = ydd_codes(payload)?;
    let hash = selection.dict_hash()?;
    codes.contains(&hash).then_some(hash)
}

/// The hash of a drawable dictionary's first entry, at either target, or the code of a GTA VI dictionary's one drawable.
pub fn ydd_first_entry_hash(payload: &DocPayload) -> Option<u32> {
    let held: Vec<bool> = match payload {
        DocPayload::Resource(or_io::Asset::DrawableDict(dict)) => {
            dict.entries.iter().map(Option::is_some).collect()
        }
        DocPayload::Resource(or_io::Asset::DrawableDictGen9(dict)) => {
            dict.entries.iter().map(Option::is_some).collect()
        }
        // A GTA VI dictionary of several drawables waits for one to be chosen from its list.
        DocPayload::Gta6Drawable(resource) => {
            let mut drawables = crate::state::gta6_resource::dictionary_drawables(resource);
            let (code, _) = drawables.next()?;
            return drawables.next().is_none().then_some(code);
        }
        _ => return None,
    };
    (ydd_codes(payload)?.iter().zip(held)).find_map(|(code, held)| held.then_some(*code))
}

pub fn ydd_selected_entry_index(payload: &DocPayload, selection: SelectionKey) -> Option<usize> {
    let hash = ydd_selected_entry_hash(payload, selection)?;
    ydd_codes(payload)?.iter().position(|h| *h == hash)
}

pub fn ycd_selected_clip_key(payload: &DocPayload, selection: SelectionKey) -> Option<u32> {
    let DocPayload::Resource(or_io::Asset::Clips(dict)) = payload else {
        return None;
    };
    let key = selection.dict_hash()?;
    or_anim::clip::clip(dict, key).map(|_| key)
}

pub fn yld_selected_entry_hash(payload: &DocPayload, selection: SelectionKey) -> Option<u32> {
    let DocPayload::Resource(or_io::Asset::ClothDict(dict)) = payload else {
        return None;
    };
    let hash = selection.dict_hash()?;
    dict.codes.contains(&hash).then_some(hash)
}

pub fn yld_selected_entry_index(payload: &DocPayload, selection: SelectionKey) -> Option<usize> {
    let hash = yld_selected_entry_hash(payload, selection)?;
    let DocPayload::Resource(or_io::Asset::ClothDict(dict)) = payload else {
        return None;
    };
    dict.codes.iter().position(|h| *h == hash)
}

/// The cloth a selection names; `None` for an empty slot.
pub fn yld_selected_cloth(
    payload: &DocPayload,
    selection: SelectionKey,
) -> Option<&or_io::gta5::CharacterCloth> {
    let index = yld_selected_entry_index(payload, selection)?;
    let DocPayload::Resource(or_io::Asset::ClothDict(dict)) = payload else {
        return None;
    };
    dict.entries.get(index)?.as_deref()
}

pub fn name_hash(name: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut h);
    h.finish()
}

pub fn texture_name_for_selection(payload: &DocPayload, selection: SelectionKey) -> Option<String> {
    let SelectionKey::YtdTexture(target) = selection else {
        return None;
    };
    crate::state::textures::legacy_dictionary(payload)?
        .entries
        .iter()
        .flatten()
        .find(|t| name_hash(&t.name) == target)
        .map(|t| t.name.clone())
}

pub fn ypt_texture_name_for_selection(
    payload: &DocPayload,
    selection: SelectionKey,
) -> Option<String> {
    let SelectionKey::YptTexture(target) = selection else {
        return None;
    };
    on_particle_target!(payload, T => {
        let dict = T::list(payload)?.texture_dict.as_deref()?;
        dict.entries
            .iter()
            .flatten()
            .find(|t| name_hash(T::texture_name(t)) == target)
            .map(|t| T::texture_name(t).to_string())
    }, else None)
}

/// The model a particle list of either target keys by the selection's hash.
pub fn ypt_drawable_for_selection<T: DrawableTarget>(
    list: &PtxFxList<T>,
    selection: SelectionKey,
) -> Option<&or_io::gta5::drawable::RmcDrawable<T>> {
    or_particle_model::list::model(list, selection.dict_hash()?)
}

pub fn ydr_drawable_texture_name_for_selection(
    payload: &DocPayload,
    selection: SelectionKey,
) -> Option<String> {
    let SelectionKey::DrawableTexture(target) = selection else {
        return None;
    };
    fn named<T: Lookup>(drawable: &or_io::gta5::RmcDrawable<T>, target: u64) -> Option<String> {
        let dict = crate::state::textures::drawable_textures(drawable)?;
        (dict.entries.iter().flatten())
            .find(|t| name_hash(T::texture_name(t)) == target)
            .map(|t| T::texture_name(t).to_string())
    }
    match payload {
        DocPayload::Resource(or_io::Asset::Drawable(drawable)) => named(drawable, target),
        DocPayload::Resource(or_io::Asset::DrawableGen9(drawable)) => named(drawable, target),
        _ => None,
    }
}

pub fn ypt_model_texture_name_for_selection(
    payload: &DocPayload,
    selection: SelectionKey,
) -> Option<String> {
    let SelectionKey::DictEntry {
        hash: model_hash,
        part: DictPart::Texture(idx),
    } = selection
    else {
        return None;
    };
    on_particle_target!(payload, T => {
        let names = ypt_model_texture_names(T::list(payload)?, model_hash);
        names.into_iter().nth(idx as usize)
    }, else None)
}

/// The names a model's textures go by, its own dictionary's first and then each its shaders bind, once each.
pub fn ypt_model_texture_names<T: ParticleTarget>(
    asset: &PtxFxList<T>,
    model_hash: u32,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let Some(mesh) = or_particle_model::list::model(asset, model_hash) else {
        return out;
    };
    let Some(group) = mesh.shader_group.as_deref() else {
        return out;
    };
    let dictionary = (group.texture_dictionary.iter())
        .flat_map(|td| td.entries.iter().flatten())
        .map(|tex| T::texture_name(tex));
    let bound = (group.shaders.iter()).flat_map(|shader| T::bound_names(shader, group));
    for name in dictionary.chain(bound) {
        if !name.is_empty() && seen.insert(name.to_ascii_lowercase()) {
            out.push(name.to_string());
        }
    }
    out
}

pub fn ypt_active_model_for_textures(
    payload: &DocPayload,
    selection: Option<SelectionKey>,
) -> Option<u32> {
    if !matches!(
        payload,
        DocPayload::Resource(or_io::Asset::Particles(_) | or_io::Asset::ParticlesGen9(_))
    ) {
        return None;
    }
    match selection? {
        SelectionKey::DictEntry {
            hash,
            part: DictPart::Texture(_) | DictPart::TexturesSection,
        } => Some(hash),
        _ => None,
    }
}

/// The texture `name` names for a model: its own dictionary's, else the list's, else another model's.
pub fn ypt_model_texture_lookup<'a, T: Lookup>(
    asset: &'a PtxFxList<T>,
    model_hash: u32,
    name: &str,
) -> Option<&'a T::Texture> {
    let lookup = |td: Option<&'a or_io::gta5::PgDictionary<T::Texture>>| {
        td?.entries
            .iter()
            .flatten()
            .find(|t| T::texture_name(t).eq_ignore_ascii_case(name))
            .map(|t| &**t)
    };

    let of_model = |model: &'a or_io::gta5::drawable::RmcDrawable<T>| {
        lookup(
            model
                .shader_group
                .as_deref()
                .and_then(|sg| sg.texture_dictionary.as_deref()),
        )
    };
    if let Some(tex) = or_particle_model::list::model(asset, model_hash).and_then(of_model) {
        return Some(tex);
    }
    if let Some(tex) = lookup(asset.texture_dict.as_deref()) {
        return Some(tex);
    }
    or_particle_model::list::models(asset)
        .filter(|(h, _)| *h != model_hash)
        .find_map(|(_, model)| of_model(model))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_selected_in_a_dictionary_of_either_target_resolves() {
        let codes = vec![0x1111_1111, 0x2222_2222];
        let legacy = or_io::gta5::PgDictionary {
            codes: codes.clone(),
            entries: vec![Some(Box::default()), Some(Box::default())],
            ..Default::default()
        };
        let enhanced = or_io::gta5::PgDictionary {
            codes,
            entries: vec![Some(Box::default()), Some(Box::default())],
            ..Default::default()
        };
        for (target, payload) in [
            ("Legacy", or_io::Asset::DrawableDict(legacy)),
            ("Enhanced", or_io::Asset::DrawableDictGen9(enhanced)),
        ] {
            let payload = DocPayload::Resource(payload);
            let part = SelectionKey::dict_part(
                0x2222_2222,
                DictPart::Lod {
                    lod: 0,
                    model: 0,
                    geom: None,
                },
            );
            assert_eq!(
                ydd_selected_entry_index(&payload, part),
                Some(1),
                "{target}"
            );
            assert_eq!(ydd_selected_entry_hash(&payload, part), Some(0x2222_2222));
            assert_eq!(
                ydd_selected_entry_index(&payload, SelectionKey::dict_entry(0x3333_3333)),
                None,
                "{target}: a hash the dictionary does not hold"
            );
        }
    }
}
