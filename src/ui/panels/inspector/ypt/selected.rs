//! The Inspector's body for a particle file: what the selection names, at either target.

use super::*;
use or_particle_model::list;

pub(crate) fn draw_ypt(
    ui: &mut egui::Ui,
    state: &mut AppState,
    doc_id: crate::state::DocumentId,
    selection: Option<SelectionKey>,
) {
    let Some(doc) = state.document(doc_id) else {
        return;
    };
    on_particle_target!(&doc.payload, T => draw_selected::<T>(ui, state, doc_id, selection),
        else ())
}

fn draw_selected<T: ShaderRows>(
    ui: &mut egui::Ui,
    state: &mut AppState,
    doc_id: crate::state::DocumentId,
    selection: Option<SelectionKey>,
) {
    let sel = match selection {
        None | Some(SelectionKey::DocRoot) => {
            let facts: Facts = {
                let Some(asset) = state.document(doc_id).and_then(|d| T::list(&d.payload)) else {
                    return;
                };
                vec![
                    (
                        tr!("Effects").into(),
                        list::effect_rules(asset).count().to_string(),
                    ),
                    (
                        tr!("Emitter rules").into(),
                        list::emitter_rules(asset).count().to_string(),
                    ),
                    (
                        tr!("Particle rules").into(),
                        list::particle_rules(asset).count().to_string(),
                    ),
                    (
                        tr!("Embedded textures").into(),
                        asset
                            .texture_dict
                            .as_ref()
                            .map_or(0, |d| d.entries.len())
                            .to_string(),
                    ),
                    (
                        tr!("Embedded models").into(),
                        list::models(asset).count().to_string(),
                    ),
                ]
            };
            draw_root_summary(ui, state, doc_id, "ypt_root", facts);
            ui.add_space(crate::ui::theme::SPACING_DEFAULT);
            select_in(ui, state, doc_id, tr_key!("an element"));
            return;
        }
        Some(s) => {
            ui.heading(tr!("Particle Effect Bundle"));
            ui.separator();
            s
        }
    };

    let internals = shows_internals(state);
    match sel {
        SelectionKey::YptEffect(idx) => draw_ypt_effect_mut::<T>(ui, state, doc_id, idx),
        SelectionKey::YptEmitter { effect, emitter } => {
            draw_ypt_event_slot_mut::<T>(ui, state, doc_id, effect, emitter, false);
        }
        SelectionKey::YptEmitterLib(idx) => {
            draw_ypt_emitter_lib_mut::<T>(ui, state, doc_id, idx);
        }
        SelectionKey::YptParticleLib(idx) => {
            draw_ypt_particle_lib_mut::<T>(ui, state, doc_id, idx);
        }
        SelectionKey::YptTexture(_) => {
            let Some(doc) = state.document(doc_id) else {
                return;
            };
            draw_ypt_texture::<T>(ui, &doc.payload, sel, internals);
        }
        SelectionKey::DictEntry {
            hash: model_hash,
            part,
        } => {
            // A bone of a model is edited as a drawable's is
            if draw_selected_bone(ui, state, doc_id, Some(sel)) {
                return;
            }
            let Some(doc) = state.document(doc_id) else {
                return;
            };
            let Some(asset) = T::list(&doc.payload) else {
                return;
            };
            match part {
                DictPart::Whole => draw_ypt_model(ui, asset, model_hash),
                DictPart::Lod { lod, model, geom } => {
                    draw_ypt_model_lod(ui, asset, model_hash, lod, model, geom, internals)
                }
                DictPart::Shader(sub) => draw_ypt_model_shader(ui, asset, model_hash, sub),
                DictPart::Bone(sub) => draw_ypt_model_bone(ui, asset, model_hash, sub),
                DictPart::Texture(_) => {
                    draw_ypt_model_texture::<T>(ui, &doc.payload, model_hash, sel, internals)
                }
                _ => empty(ui, tr!("Selection is no longer valid")),
            }
        }
        SelectionKey::YptModelDict => {
            let Some(asset) = state.document(doc_id).and_then(|d| T::list(&d.payload)) else {
                return;
            };
            draw_ypt_models_overview(ui, asset);
        }
        SelectionKey::YptDomain {
            effect,
            emitter,
            kind,
        } => {
            draw_ypt_domain_mut::<T>(ui, state, doc_id, effect, emitter, kind);
        }
        SelectionKey::YptBehaviour {
            particle,
            behaviour,
        } => {
            draw_ypt_behaviour_mut::<T>(ui, state, doc_id, particle, behaviour);
        }
        _ => empty(ui, tr!("Selection is no longer valid")),
    }
}
