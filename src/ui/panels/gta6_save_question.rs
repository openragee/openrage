//! The questions a GTA VI tree's save asks: before a save in place of an archive of the install,
//! and before the file dialog of a copy, which copy it writes and why.

use crate::state::rpf_archive_open::tree_verbs::in_place::InPlaceAnswer;
use crate::state::{AppState, DocumentId};

const KEY: &str = "gta6_planned_save";
const IN_PLACE_KEY: &str = "gta6_in_place_save";

/// Ask the save's question, if one waits.
pub fn draw(ctx: &egui::Context, state: &mut AppState) {
    draw_in_place(ctx, state);
    let Some((title, said)) = state.planned_save_question() else {
        return;
    };
    let mut answer = None;
    super::question_titled(ctx, KEY, title, 520.0, |ui| {
        ui.label(said);
        ui.add_space(crate::ui::theme::SPACING_SNUG);
        ui.horizontal(|ui| {
            if ui.button(tr!("Save as…")).clicked() {
                answer = Some(true);
            }
            if ui.button(tr!("Cancel")).clicked() {
                answer = Some(false);
            }
        });
    });
    if super::question_escaped(ctx, KEY) {
        answer = Some(false);
    }
    if let Some(go) = answer {
        state.answer_planned_save(go);
    }
}

/// The warning before the first save in place of an archive of the GTA VI install.
fn draw_in_place(ctx: &egui::Context, state: &mut AppState) {
    let Some(file) = state.gta6_in_place_question() else {
        return;
    };
    let ticked_id = egui::Id::new((IN_PLACE_KEY, "dont_show"));
    let mut ticked = ctx.data(|d| d.get_temp::<bool>(ticked_id)).unwrap_or(false);
    let mut answer = None;
    super::question_titled(ctx, IN_PLACE_KEY, tr!("Save in place"), 560.0, |ui| {
        ui.label(tr!(
            "Warning: editing base game RPF files in place will not work on installs without OpenRage's mod loader."
        ));
        ui.label(tr!(
            "{file} is rebuilt with a new table, whose signature the game checks unless the mod loader turns that check off. The original is kept in the install's journal, and History puts it back.",
            file = file
        ));
        ui.add_space(crate::ui::theme::SPACING_SNUG);
        ui.checkbox(&mut ticked, tr!("Don't show this again"));
        ui.add_space(crate::ui::theme::SPACING_SNUG);
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr!("Save in place")).clicked() {
                answer = Some(InPlaceAnswer::Proceed {
                    dont_ask_again: ticked,
                });
            }
            if ui
                .button(tr!(
                    "Keep the signature instead (patched copy, where the edit fits)…"
                ))
                .clicked()
            {
                answer = Some(InPlaceAnswer::KeepSignature);
            }
            if ui.button(tr!("Cancel")).clicked() {
                answer = Some(InPlaceAnswer::Cancel);
            }
        });
    });
    if super::question_escaped(ctx, IN_PLACE_KEY) {
        answer = Some(InPlaceAnswer::Cancel);
    }
    match answer {
        Some(answer) => {
            ctx.data_mut(|d| d.remove::<bool>(ticked_id));
            state.answer_gta6_in_place(answer);
        }
        None => {
            ctx.data_mut(|d| {
                d.insert_temp(ticked_id, ticked);
            });
        }
    }
}

/// The save rows of a GTA VI tree's menu in Files: in place where its archive is of the install,
/// and a patched copy, which keeps the table's signature where every edit fits.
pub fn save_items(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
    let dirty = state.document(doc_id).is_some_and(|d| d.dirty);
    let in_place = egui::Button::new(tr!("Save in place (needs OpenRage's mod loader)"));
    if state.gta6_in_place_target(doc_id).is_some()
        && ui
            .add_enabled(dirty, in_place)
            .on_hover_text(tr!(
                "Rebuilds the archive in place with the edits. The game loads it only through OpenRage's mod loader; the original is kept in the install's journal, and History puts it back."
            ))
            .on_disabled_hover_text(tr!("The document has no unsaved changes"))
            .clicked()
    {
        state.save_gta6_tree_in_place(doc_id);
        ui.close_kind(egui::UiKind::Menu);
    }
    if ui
        .button(tr!("Save keeping the signature (patched copy)…"))
        .on_hover_text(tr!(
            "Writes the edits to a new file, a patched copy whose table is byte-identical where every edit fits its entry's chunks, so its signature still matches; else a rebuilt archive, which the question says before the file dialog."
        ))
        .clicked()
    {
        state.plan_gta6_tree_save(doc_id);
        ui.close_kind(egui::UiKind::Menu);
    }
}
