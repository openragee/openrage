//! A GTA VI archive's rows exported as files people open, offered among Extract's other forms.

use crate::platform::file_dialogs;
use crate::state::gta6_modding::batch_export::Gta6ExportChoice;
use crate::state::{AppState, DocumentId, RpfNodeId};

/// "As files people open…" and its DDS form where `nodes` of `doc` are of a GTA VI archive: whether
/// the one clicked writes textures as DDS, or `None` where none was.
pub(super) fn items(
    ui: &mut egui::Ui,
    state: &mut AppState,
    doc: DocumentId,
    nodes: &[RpfNodeId],
) -> Option<bool> {
    if !state.offers_gta6_export(doc, nodes) {
        return None;
    }
    ui.separator();
    let hover = tr!(
        "Writes every file of the rows into a folder you pick as people open it: textures as \
         pictures, models as glTF with the textures they embed beside them, audio as WAV, text \
         tables as JSON and metadata as XML; any other file as the archive stores it. A file \
         already in the folder is kept. Nothing is written into the archive."
    );
    let mut chosen = None;
    for (dds, label) in [
        (false, tr!("As files people open…")),
        (true, tr!("As files people open, textures as DDS…")),
    ] {
        if ui.button(label).on_hover_text(hover).clicked() {
            chosen = Some(dds);
            ui.close_kind(egui::UiKind::Menu);
        }
    }
    chosen
}

/// The export `dds` asks for, once a folder is picked; nothing where no item was clicked.
pub(super) fn run(state: &mut AppState, doc: DocumentId, nodes: &[RpfNodeId], dds: Option<bool>) {
    let Some(dds) = dds else {
        return;
    };
    let Some(folder) = file_dialogs::pick_extract_destination() else {
        return;
    };
    let choice = Gta6ExportChoice {
        kinds: Vec::new(),
        dds,
    };
    state.gta6_batch_export(doc, nodes, folder, choice);
}
