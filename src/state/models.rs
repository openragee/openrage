use super::capabilities;
use super::document::DocPayload;
use super::selection::SelectionKey;

#[derive(Debug, Clone)]
pub struct DocumentModel {
    pub name: String,

    pub selection_id: SelectionKey,
}

pub enum ModelListing {
    Models(Vec<DocumentModel>),

    Nothing(&'static str),
}

const NO_MODELS: &str = "This file has no models";

pub fn models_in(payload: &DocPayload) -> ModelListing {
    match capabilities::for_payload(payload).and_then(|row| row.models) {
        Some(list) => list(payload),
        None => ModelListing::Nothing(NO_MODELS),
    }
}

fn entry_label(name: &str, hash: u32) -> String {
    if name.is_empty() {
        format!("#{hash:08X}")
    } else {
        name.to_string()
    }
}

pub(crate) mod rows {
    use super::*;

    pub(crate) fn ydd(payload: &DocPayload) -> ModelListing {
        fn entries<T: or_io::gta5::DrawableTarget>(
            dict: &or_io::gta5::PgDictionary<or_io::gta5::GtaDrawable<T>>,
        ) -> Vec<DocumentModel> {
            (dict.codes.iter().zip(dict.entries.iter()))
                .map(|(&hash, entry)| DocumentModel {
                    name: entry_label(entry.as_deref().map_or("", |d| d.name.as_str()), hash),
                    selection_id: SelectionKey::dict_entry(hash),
                })
                .collect()
        }
        let models: Vec<DocumentModel> = match payload {
            DocPayload::Resource(or_io::Asset::DrawableDict(dict)) => entries(dict),
            DocPayload::Resource(or_io::Asset::DrawableDictGen9(dict)) => entries(dict),
            _ => return ModelListing::Nothing(NO_MODELS),
        };
        if models.is_empty() {
            return ModelListing::Nothing("This dictionary is empty");
        }
        ModelListing::Models(models)
    }

    pub(crate) fn ypt(payload: &DocPayload) -> ModelListing {
        fn models<T: or_io::gta5::DrawableTarget>(
            list: &or_io::gta5::PtxFxList<T>,
        ) -> Vec<DocumentModel> {
            or_particle_model::list::models(list)
                .map(|(hash, _)| {
                    let name = or_particle_model::list::model_info(list, hash)
                        .map(|d| d.name.clone())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| format!("#{hash:08X}"));
                    DocumentModel {
                        name,
                        selection_id: SelectionKey::dict_entry(hash),
                    }
                })
                .collect()
        }
        let models = match payload {
            DocPayload::Resource(or_io::Asset::Particles(list)) => models(list),
            DocPayload::Resource(or_io::Asset::ParticlesGen9(list)) => models(list),
            _ => return ModelListing::Nothing(NO_MODELS),
        };
        if models.is_empty() {
            return ModelListing::Nothing("This particle file has no embedded models");
        }
        ModelListing::Models(models)
    }

    pub(crate) fn ydr(payload: &DocPayload) -> ModelListing {
        let name = match payload {
            DocPayload::Resource(or_io::Asset::Drawable(d)) => d.name.clone(),
            DocPayload::Resource(or_io::Asset::DrawableGen9(d)) => d.name.clone(),
            _ => return ModelListing::Nothing(NO_MODELS),
        };
        ModelListing::Models(vec![DocumentModel {
            name: if name.is_empty() {
                "(unnamed drawable)".to_string()
            } else {
                name
            },
            selection_id: SelectionKey::DocRoot,
        }])
    }

    pub(crate) fn yft(payload: &DocPayload) -> ModelListing {
        let (name, common) = match payload {
            DocPayload::Resource(or_io::Asset::Fragment(frag)) => {
                (&frag.tune_name, frag.common_drawable.is_some())
            }
            DocPayload::Resource(or_io::Asset::FragmentGen9(frag)) => {
                (&frag.tune_name, frag.common_drawable.is_some())
            }
            _ => return ModelListing::Nothing(NO_MODELS),
        };
        if !common {
            return ModelListing::Nothing("This fragment has no common drawable");
        }
        ModelListing::Models(vec![DocumentModel {
            name: if name.is_empty() {
                "(unnamed fragment)".to_string()
            } else {
                name.clone()
            },
            selection_id: SelectionKey::DocRoot,
        }])
    }

    /// A scanned GTA VI body's drawable, its own or its fragment's, else each of its dictionary's.
    pub(crate) fn gta6(payload: &DocPayload) -> ModelListing {
        use or_io::gta6::headerless::Resource;
        let DocPayload::Gta6Drawable(resource) = payload else {
            return ModelListing::Nothing(NO_MODELS);
        };
        let own = match &**resource {
            Resource::Drawable(d) => Some(&d.name),
            Resource::DrawableWithBound(r) => Some(&r.name),
            _ => None,
        };
        if let Some(name) = own {
            return ModelListing::Models(vec![DocumentModel {
                name: match name.is_empty() {
                    true => "(unnamed drawable)".to_string(),
                    false => name.clone(),
                },
                selection_id: SelectionKey::DocRoot,
            }]);
        }
        // No field of a cloth names it, and the archive's names are encrypted.
        if let Resource::Cloth(_) = &**resource {
            return ModelListing::Models(vec![DocumentModel {
                name: tr!("GTA VI Cloth").to_string(),
                selection_id: SelectionKey::DocRoot,
            }]);
        }
        let models: Vec<DocumentModel> =
            crate::state::gta6_resource::dictionary_drawables(resource)
                .map(|(code, d)| DocumentModel {
                    name: entry_label(&d.name, code),
                    selection_id: SelectionKey::dict_entry(code),
                })
                .collect();
        if models.is_empty() {
            return ModelListing::Nothing(NO_MODELS);
        }
        ModelListing::Models(models)
    }

    pub(crate) fn yld(payload: &DocPayload) -> ModelListing {
        let DocPayload::Resource(or_io::Asset::ClothDict(dict)) = payload else {
            return ModelListing::Nothing(NO_MODELS);
        };
        let models: Vec<DocumentModel> = dict
            .codes
            .iter()
            .zip(dict.entries.iter())
            .map(|(&hash, entry)| DocumentModel {
                name: entry_label(
                    entry
                        .as_deref()
                        .map_or("", crate::state::cloth_helpers::cloth_name),
                    hash,
                ),
                selection_id: SelectionKey::dict_entry(hash),
            })
            .collect();
        if models.is_empty() {
            return ModelListing::Nothing("This dictionary is empty");
        }
        ModelListing::Models(models)
    }
}
