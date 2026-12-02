//! The geometry the Outline selects in a scanned GTA VI drawable, replaced from one primitive of a
//! glTF as `model replace --geometry` replaces it.

use or_io::gta6::headerless::GeometryAt;

use super::*;
use crate::state::gta6_selected::part_of;

pub(super) fn draw(
    ui: &mut egui::Ui,
    state: &mut AppState,
    doc_id: DocumentId,
    selection: Option<SelectionKey>,
) {
    let Some((level, model, Some(geometry))) = selection.and_then(part_of) else {
        return;
    };
    let Some(DocPayload::Gta6Drawable(_)) = state.document(doc_id).map(|d| &d.payload) else {
        return;
    };
    let clicked = ui
        .button(tr!("Replace this geometry from glTF…"))
        .on_hover_text(tr!("Read a .glb or .gltf on a worker and replace this geometry from its only primitive, or the one whose mesh names this geometry, as one step to undo or save."))
        .clicked();
    ui.label(
        egui::RichText::new(tr!("The geometry keeps its vertex declaration, shader, palette and level: the mesh's vertices are stored in the channels it declares, and its counts, boxes and texel densities are derived again. A mesh that needs a channel the geometry lacks, a bone its palette lacks, or more than 65,536 vertices is refused. Save into a copy of the archive writes a patched copy where the body still fits its entry's chunks, which a larger geometry rarely does, else a rebuilt archive, which the game refuses."))
            .small()
            .color(theme::TEXT_SECONDARY),
    );
    ui.separator();
    if clicked {
        if let Some(mesh) = crate::platform::file_dialogs::pick_mesh() {
            let at = GeometryAt {
                level,
                model,
                geometry,
            };
            state.replace_gta6_geometry(doc_id, at, mesh);
        }
    }
}
