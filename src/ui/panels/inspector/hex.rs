use super::*;

pub(super) fn draw_hex(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
    let Some(DocPayload::Hex(hex)) = state.document(doc_id).map(|d| &d.payload) else {
        return;
    };
    ui.heading("Bytes");
    ui.separator();
    ui.colored_label(theme::WARNING, &hex.banner);
    let size = or_job::human_bytes(hex.bytes.len() as u64);
    match hex.magic() {
        Some(magic) => ui.label(format!("{size}, starting with the {magic} magic")),
        None => ui.label(format!("{size}, with no leading magic OpenRage knows")),
    };
    ui.separator();

    // ⚠ Its own scroll area: `show_rows` lays out only the rows in view, where
    // the inspector's scroll would lay out every row of a large file.
    let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
    egui::ScrollArea::vertical()
        .id_salt(("hex_rows", doc_id))
        .auto_shrink([false, true])
        .show_rows(ui, row_height, hex.rows(), |ui, rows| {
            for i in rows {
                ui.monospace(hex.row(i));
            }
        });
}
