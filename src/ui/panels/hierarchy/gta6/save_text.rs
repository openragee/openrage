//! A GTA VI save record's payload as the JSON text it holds, read only, under the save's facts.

use or_io::gta6::save::Save;

/// The text a save record's payload holds; `None` for a story save or a payload that is no text.
pub(super) fn record_json(save: &Save) -> Option<&str> {
    match save {
        Save::Record(record) => record.text().filter(|text| !text.is_empty()),
        Save::Story(_) => None,
    }
}

/// The record's payload as text that can be selected and copied but not edited.
pub(super) fn draw(ui: &mut egui::Ui, save: &Save) {
    let Some(mut text) = record_json(save) else {
        return;
    };
    ui.separator();
    egui::ScrollArea::vertical()
        .id_salt("gta6_save_record_json")
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut text)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(f32::INFINITY),
            );
        });
}
