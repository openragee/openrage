//! A file of a GTA VI tree selected in Files gains Uses, each name it states with the file that
//! holds it, and Used by, each file that states a name it holds: a double-click opens the file,
//! and a name the install holds nowhere is marked and opens nothing.

use super::*;
use crate::state::dependencies::{Answer, Listed};
use crate::state::navigation::Arrival;
use crate::state::RpfNodeId;

/// Uses and Used by under the row of the file `selection` names, where it is a file of a GTA VI archive.
pub(super) fn draw(
    ui: &mut egui::Ui,
    state: &mut AppState,
    doc_id: DocumentId,
    selection: Option<u64>,
) {
    let Some(row) = selection
        .filter(|&s| s != DOC_ROOT_SEL && s != u64::MAX)
        .map(RpfNodeId)
    else {
        return;
    };
    if !state.is_gta6_file(doc_id, row) {
        return;
    }
    ui.add_space(theme::SPACING_DEFAULT);
    egui::CollapsingHeader::new(tr!("Uses"))
        .id_salt("gta6_refs_uses")
        .show(ui, |ui| {
            let answer = state.gta6_uses(doc_id, row);
            list(ui, state, answer, tr!("It states no name of another file"));
        });
    egui::CollapsingHeader::new(tr!("Used by"))
        .id_salt("gta6_refs_used_by")
        .show(ui, |ui| {
            let answer = state.gta6_used_by(doc_id, row);
            let none = tr!("No file the index read states a name it holds");
            list(ui, state, answer, none);
        });
}

fn list(ui: &mut egui::Ui, state: &mut AppState, answer: Answer, none: &str) {
    let quiet = |text: &str| egui::RichText::new(text).color(theme::TEXT_SECONDARY);
    match answer {
        Answer::Cannot(why) => {
            ui.add(egui::Label::new(quiet(&why)).wrap());
            if ui.small_button(tr!("Read again")).clicked() {
                state.gta6_refs_read_again();
            }
        }
        Answer::Looking => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr!("Reading what the install's files state of each other…"));
            });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        }
        Answer::Listed { files, .. } if files.is_empty() => {
            ui.label(quiet(none));
        }
        Answer::Listed { install, files } => {
            for file in files.iter() {
                item(ui, state, &install, file);
            }
        }
    }
}

/// One file: its name and what it is; a double-click opens it, and one held nowhere is marked.
fn item(ui: &mut egui::Ui, state: &mut AppState, install: &std::path::Path, file: &Listed) {
    let Some(at) = &file.at else {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(file.name.as_str()).color(theme::WARNING));
            ui.label(egui::RichText::new(file.note.as_str()).weak());
        });
        return;
    };
    let opened = ui
        .horizontal(|ui| {
            let name = ui
                .selectable_label(false, file.name.as_str())
                .on_hover_text(tr!("Double-click to open {at}", at = at));
            ui.label(egui::RichText::new(file.note.as_str()).weak());
            name.double_clicked()
        })
        .inner;
    if opened {
        state.walk_to(install, vec![at.clone()], Arrival::Open);
    }
}
