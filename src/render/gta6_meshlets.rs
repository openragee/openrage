//! The active GTA VI drawable for its own mesh and pixel programs: what the document shows, found
//! in the app's state and handed to `or_renderer::gta6::meshlets`, which makes its surfaces.

use or_io::gta6::headerless::{Drawable, Model};
use or_renderer::game_shaders::mesh::Image;
use or_renderer::gta6::instances::IN_PLACE;
use or_renderer::gta6::meshlets::{
    drawn, level_of, meshlets_of, worn_by, MeshletSession, Meshlets, Sources, Unmade,
};
use or_renderer::gta6::overrides::{Gta6DrawOverrides, Part};
use or_renderer::gta6::terrain::TerrainCache;

use crate::state::gta6_resource::{drawable_of, effect_name};
use crate::state::gta6_shaders::layer_index as gta6_layer_index;
use crate::state::{gta6_shaders, AppState, DocPayload};

/// What decodes the first level of the texture of `key`, found as [`super::gta6_maps::stored`]
/// finds it.
pub(super) fn decoder(
    state: &AppState,
    selection: Option<crate::state::SelectionKey>,
    key: u64,
) -> Option<impl FnOnce() -> Option<Image> + Send + 'static> {
    super::gta6_maps::stored(state, selection, key).map(|stored| move || stored.decode())
}

/// What a person reads of a geometry of `effect` that is handed no pass of its own.
fn unmade(why: Unmade, effect: &str) -> String {
    match why {
        Unmade::Lost => tr!(
            "{effect}: the graphics device was lost while its own passes drew, so it draws as Material until OpenRage is started again",
            effect = effect,
        ),
        Unmade::Untranslated => tr!(
            "{effect}: its programs are not translated yet",
            effect = effect,
        ),
    }
}

/// Have workers start on every map the active GTA VI drawable's shaders name, before its
/// programs are translated: the two take about as long, and neither waits for the other.
pub(crate) fn start_decoding(state: &AppState, session: &MeshletSession, beside: Option<&[Part]>) {
    let Some(doc) = state.active_document() else {
        return;
    };
    let DocPayload::Gta6Drawable(resource) = &doc.payload else {
        return;
    };
    let selection = state.selection.selected(doc.id);
    if drawable_of(resource, selection).is_none() {
        return;
    }
    each_shown(state, beside, &mut |drawable, _, _| {
        let shaders = drawable.shaders.iter();
        for key in shaders.flat_map(|shader| shader.texture_keys.iter().flatten()) {
            let _ = session.decoded(*key, || decoder(state, selection, *key));
        }
    });
}

/// The active GTA VI drawable, and the models of its level the view draws.
pub(crate) fn drawn_level(state: &AppState) -> Option<(&Drawable, &[Model])> {
    let doc = state.active_document()?;
    let DocPayload::Gta6Drawable(resource) = &doc.payload else {
        return None;
    };
    let drawable = drawable_of(resource, state.selection.selected(doc.id))?;
    let held = |level: usize| {
        (drawable.levels.get(level))
            .and_then(Option::as_ref)
            .filter(|models| !models.is_empty())
    };
    let models = held(state.preview_scene.lod).or_else(|| held(0))?;
    Some((drawable, models.as_slice()))
}

/// What the active GTA VI drawable's geometries wear: each one's effect with the streams it
/// holds, which its shading pass is picked by. Empty where the document shows no such drawable.
pub(crate) fn worn(state: &AppState, beside: Option<&[Part]>) -> Vec<gta6_shaders::Worn> {
    let mut worn = Vec::new();
    each_shown(state, beside, &mut |drawable, models, _| {
        worn.extend(worn_by(drawable, models))
    });
    worn
}

/// What [`each_shown`] hands each drawable to: the drawable, the models of its level, its place.
pub(crate) type Shown<'a> = dyn FnMut(&Drawable, &[Model], [f32; 12]) + 'a;

/// Each drawable the view draws of the active GTA VI document, with the models of its level and
/// where it is placed, a row-major 3x4 matrix: the parts drawn in place of a weapon's own mesh,
/// each on its point, else the document's own drawable where it stands followed by any `beside`
/// parts.
pub(crate) fn each_shown(state: &AppState, beside: Option<&[Part]>, each: &mut Shown<'_>) {
    let parts =
        (state.active_document()).and_then(|doc| super::gta6_drawable::parts_drawn(state, doc));
    let emit = |parts: &[Part], each: &mut Shown<'_>| {
        for part in parts {
            let shown = drawable_of(&part.resource, None).and_then(|drawable| {
                Some((drawable, level_of(drawable, state.preview_scene.lod)?))
            });
            if let Some((drawable, models)) = shown {
                let rows = part.place.transpose().to_cols_array();
                let mut placement = [0.0; 12];
                placement.copy_from_slice(&rows[..12]);
                each(drawable, models, placement);
            }
        }
    };
    match parts {
        Some(parts) => emit(&parts, each),
        None => {
            let Some((drawable, models)) = drawn_level(state) else {
                return;
            };
            each(drawable, models, IN_PLACE[0]);
            if let Some(parts) = beside {
                emit(parts, each);
            }
        }
    }
}

/// The active GTA VI drawable for its own mesh and pixel programs. `None` where the document
/// shows none; `Err` says why all of it draws as Material: the first geometry whose effect has
/// no pass the renderer can be handed, with the effect's name.
pub(crate) fn meshlets(
    state: &AppState,
    session: &mut MeshletSession,
    overrides: &Gta6DrawOverrides,
    terrain: &mut TerrainCache,
) -> Option<Result<Meshlets, String>> {
    drawn_level(state)?;
    let selection = state.selection.selected(state.active_document()?.id);
    let stored = |key: u64| decoder(state, selection, key);
    session.set_awaited(false);
    let mut awaited = false;
    // Every drawable shown, its meshes numbered after those of the ones before it.
    let mut merged: Option<Option<(Meshlets, Vec<u32>)>> = None;
    let mut before = 0;
    each_shown(
        state,
        overrides.beside(),
        &mut |drawable, models, placement| {
            let name = drawable.name.as_str();
            let sources = Sources {
                shading: &|hash, data| gta6_shaders::shading(&state.gta6.drawable, hash, data),
                effect_name: &|hash| effect_name(&state.gta6.bodies, hash),
                map: &|key| session.decoded(key, || stored(key)),
                layered: &|| gta6_layer_index::worn_as(state, name, true),
                lost: session.lost(),
                unmade: &unmade,
                ped: &|| crate::state::gta6_shaders::ped_assets::worn(state, name),
                tile: &|| crate::state::gta6_shaders::terrain_tile::worn(state),
                game_texture: &|name| {
                    crate::state::gta6_shaders::global_textures::worn(state, name)
                },
                skin_tones: &|| crate::state::gta6_shaders::ped_assets::skin_tones::worn(state),
            };
            let made = meshlets_of(
                drawable,
                models,
                &sources,
                placement,
                overrides,
                terrain,
                &mut awaited,
            )
            .map(|(mut made, effects)| {
                made.of.iter_mut().for_each(|(mesh, _)| *mesh += before);
                made.rest.iter_mut().for_each(|mesh| *mesh += before);
                (made, effects)
            });
            before += drawn(models).count();
            merged = Some(match (merged.take(), made) {
                (None, made) => made,
                (Some(Some((mut all, mut effects))), Some((made, more))) => {
                    all.surfaces.extend(made.surfaces);
                    all.of.extend(made.of);
                    all.rest.extend(made.rest);
                    all.zeroed += made.zeroed;
                    all.why = all.why.or(made.why);
                    all.decoding |= made.decoding;
                    effects.extend(more);
                    Some((all, effects))
                }
                _ => None,
            });
        },
    );
    session.set_awaited(awaited);
    let (mut out, effects) = merged??;
    session.set_drawing(effects);
    match (out.surfaces.is_empty(), out.why.take()) {
        (true, Some(why)) => Some(Err(why)),
        (true, None) => None,
        (false, why) => {
            out.why = why;
            Some(Ok(out))
        }
    }
}
