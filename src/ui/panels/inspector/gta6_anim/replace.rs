//! An animation of the open resource replaced from a file: a glTF animation or an animation of
//! another clip dictionary, made on a worker and put in the document as one step of its history.

use std::sync::Arc;

use or_io::gta6::anim::{AnimAt, AnimResource};

use crate::state::gta6_modding::anim_replace::AnimReplacing;

use super::*;

/// What the section has picked: an animation, a frame count other than its own, and whether
/// tracks it lacks are added.
#[derive(Clone, Copy, Default)]
struct Pick {
    animation: AnimAt,
    frames: Option<u16>,
    add_tracks: bool,
}

pub(super) fn draw_replace(
    ui: &mut egui::Ui,
    state: &mut AppState,
    doc_id: DocumentId,
    resource: &Arc<AnimResource>,
) {
    if resource.sections.is_none() || resource.sets.iter().all(|s| s.animations.is_empty()) {
        return;
    }
    let running_id = egui::Id::new(("gta6_anim_replacing", doc_id));
    if let Some(running) = ui.data(|d| d.get_temp::<AnimReplacing>(running_id)) {
        match running.take() {
            Some(made) => {
                ui.data_mut(|d| d.remove::<AnimReplacing>(running_id));
                state.apply_gta6_anim_replace(doc_id, made);
            }
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr!("Replacing the animation…"));
                });
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
        }
    }
    egui::CollapsingHeader::new(tr!("Replace an animation"))
        .id_salt(("gta6_anim_replace", doc_id))
        .show(ui, |ui| {
            let id = egui::Id::new(("gta6_anim_replace_pick", doc_id));
            let mut pick: Pick = ui.data(|d| d.get_temp(id)).unwrap_or_default();
            ui.label(
                egui::RichText::new(tr!("A glTF animation or an animation of another clip dictionary replaces the one picked: each curve's node is a bone, matched by the hash of its name, each track is sampled at the animation's frames and written in the cheapest channel that holds it within 0.0001, and a track no curve gives is kept as read."))
                    .small()
                    .color(theme::TEXT_SECONDARY),
            );
            let animation = |at: AnimAt| {
                (resource.sets.get(at.set)).and_then(|s| s.animations.get(at.animation))
            };
            let shown = animation(pick.animation).map(|a| a.name.clone());
            egui::ComboBox::new(("gta6_anim_replace_animation", doc_id), tr!("Animation"))
                .selected_text(shown.unwrap_or_default())
                .show_ui(ui, |ui| {
                    for (s, set) in resource.sets.iter().enumerate() {
                        for (a, held) in set.animations.iter().enumerate() {
                            let at = AnimAt {
                                set: s,
                                animation: a,
                            };
                            let chosen = pick.animation == at;
                            if ui.selectable_label(chosen, held.name.as_str()).clicked() {
                                pick = Pick {
                                    animation: at,
                                    ..Pick::default()
                                };
                            }
                        }
                    }
                });
            let Some(own) = animation(pick.animation) else {
                ui.data_mut(|d| d.insert_temp(id, Pick::default()));
                return;
            };
            let mut frames = pick.frames.unwrap_or(own.frames);
            ui.horizontal(|ui| {
                ui.label(tr!("Frames"));
                ui.add(egui::DragValue::new(&mut frames).range(1..=u16::MAX));
            });
            pick.frames = (frames != own.frames).then_some(frames);
            ui.checkbox(
                &mut pick.add_tracks,
                tr!("Add the tracks the animation lacks"),
            );
            if ui.button(tr!("Replace from a file…")).clicked() {
                let picked = crate::platform::file_dialogs::ask(
                    "Replace Animation from File",
                    rfd::FileDialog::pick_file,
                );
                if let Some(from) = picked {
                    let how = or_cli::Gta6AnimReplace {
                        frames: pick.frames,
                        add_tracks: pick.add_tracks,
                        ..or_cli::Gta6AnimReplace::default()
                    };
                    let running =
                        AnimReplacing::start(Arc::clone(resource), pick.animation, from, how);
                    ui.data_mut(|d| d.insert_temp(running_id, running));
                }
            }
            ui.data_mut(|d| d.insert_temp(id, pick));
        });
}
