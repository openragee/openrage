//! The Outline panel: the active document's own tree, which follows its tab.

use super::*;

pub fn draw(ui: &mut egui::Ui, state: &mut AppState) {
    if let Some(pending) = state.navigation.pending_outline_reveal.take() {
        ui_state(state).scroll_to = Some(pending);
    }
    let Some(doc_id) = state.active_document.filter(|&id| has_outline(state, id)) else {
        empty_centered(ui, &nothing_to_outline(state));
        return;
    };
    let scroll_to_at_start = ui_state(state).scroll_to;
    if scroll_to_at_start.is_some() {
        ui.ctx().request_repaint();
    }

    let mut outcome = RowOutcome::default();
    // ⚠ One scroll offset per document: a shared one carries over to the next document's tree.
    egui::ScrollArea::both()
        .id_salt(("outline", doc_id))
        .auto_shrink([false, false])
        .show(ui, |ui| document_row(ui, state, doc_id, &mut outcome));
    outcome.apply(state, ui.ctx());

    // ⚠ Kept until its row scrolls into view: a header forced open animates, so the row under
    // it draws a frame or two later.
    let reached = (ui.ctx())
        .data_mut(|d| d.remove_temp::<bool>(egui::Id::new(REVEALED_KEY)))
        .unwrap_or(false);
    let ui_state = ui_state(state);
    let target = ui_state.scroll_to;
    let waited = match ui_state.outline_reveal {
        Some((row, frames)) if Some(row) == target => frames + 1,
        _ => 0,
    };
    if target == scroll_to_at_start && (reached || waited > REVEAL_PATIENCE) {
        ui_state.scroll_to = None;
    }
    ui_state.outline_reveal = ui_state.scroll_to.map(|row| (row, waited));
    if ui_state.scroll_to.is_some() {
        ui.ctx().request_repaint();
    }
}

/// Whether the Outline lists `doc_id`'s parts: an install, a folder or an archive is Files'.
fn has_outline(state: &AppState, doc_id: DocumentId) -> bool {
    state.document(doc_id).is_some_and(|doc| {
        !matches!(doc.payload, DocPayload::Rpf(_))
            && (capabilities::for_payload(&doc.payload).is_some_and(|row| row.outline.is_some())
                || described_outline(doc).is_some()
                || crate::ui::panels::gta6_anim_scene::holds_one(doc)
                || gta6::mission::has_tables(&doc.payload))
    })
}

/// What the Outline says while the active document has no parts to list.
fn nothing_to_outline(state: &AppState) -> String {
    const OPEN: &str = tr_key!(
        "Open a model, a texture dictionary, a clip dictionary or particle \
                        effects to see its parts here"
    );
    // ⚠ In the Project workspace the install tab is not what this is about: an asset opened from the table is.
    if state.project_path.is_some() && state.active_workspace == crate::ui::dock::Workspace::Project
    {
        return tr!("Nothing to outline here\n\nDouble-click an asset to open it; its parts are listed here")
            .to_string();
    }
    match state.active_document() {
        None => tr!("Nothing open\n\n{open}", open = crate::i18n::tr(OPEN)),
        // ⚠ Files is not a panel of the Project workspace: the install tab behind it is not what the person is looking at.
        Some(doc)
            if matches!(doc.payload, DocPayload::Rpf(_))
                && state.project_path.is_some()
                && state.active_workspace == crate::ui::dock::Workspace::Project =>
        {
            tr!("Nothing selected\n\nSelect an asset in Assets and press Enter to see its parts here")
                .to_string()
        }
        Some(doc) if matches!(doc.payload, DocPayload::Rpf(_)) => tr!("{file_name} is in Files\n\nOpen a file from it to see that file's parts here", file_name = doc.file_name()),
        Some(doc) if matches!(doc.payload, DocPayload::Compare(_)) => tr!("{file_name} compares two files\n\nIts differences are in its tab: Previous and Next step between them", file_name = doc.file_name()),
        Some(doc) => tr!("{file_name} has nothing to outline\n\n{open}", open = crate::i18n::tr(OPEN), file_name = doc.file_name()),
    }
}
