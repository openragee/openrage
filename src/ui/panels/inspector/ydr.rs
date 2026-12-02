use super::*;

pub(super) fn draw_ydr(
    ui: &mut egui::Ui,
    state: &mut AppState,
    doc_id: crate::state::DocumentId,
    selection: Option<SelectionKey>,
) {
    if !matches!(
        state.document(doc_id).map(|d| &d.payload),
        Some(DocPayload::Resource(or_io::Asset::Drawable(_)))
    ) {
        return;
    }
    let Some(sel) = selection.filter(|&s| s != SelectionKey::DocRoot) else {
        draw_root_summary(ui, state, doc_id, "ydr_root", Vec::new());
        ui.add_space(crate::ui::theme::SPACING_DEFAULT);
        select_in(ui, state, doc_id, tr_key!("an item"));
        return;
    };

    // ⚠ The material and bone editors need the payload mutably, so they are
    // dispatched before the shared immutable borrow below rather than inside it.
    if let SelectionKey::Shader(idx) = sel {
        super::material::draw_material(ui, state, doc_id, 0, idx as usize);
        return;
    }
    if draw_selected_bone(ui, state, doc_id, Some(sel)) {
        return;
    }

    let internals = shows_internals(state);
    let Some(doc) = state.document(doc_id) else {
        return;
    };
    let DocPayload::Resource(or_io::Asset::Drawable(drawable)) = &doc.payload else {
        return;
    };

    match sel {
        SelectionKey::Shader(idx) => draw_ydr_shader(ui, drawable, idx as usize),
        SelectionKey::Light(idx) => draw_ydr_light(ui, &drawable.lights, idx as usize),
        SelectionKey::Bound(idx) => draw_ydr_bound(ui, drawable.bound.as_deref(), idx),
        SelectionKey::Lod { lod, model, geom } => {
            draw_ydr_lod_geom(ui, drawable, lod, model, geom, internals)
        }
        SelectionKey::DrawableTexture(hash) => {
            draw_ydr_drawable_texture(ui, drawable, hash, internals)
        }
        _ => {}
    }
}
