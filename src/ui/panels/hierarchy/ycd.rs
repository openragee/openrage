use super::*;

pub(super) fn draw_ycd(
    ui: &mut egui::Ui,
    state: &mut AppState,
    doc_id: DocumentId,
    payload: &DocPayload,
) {
    let DocPayload::Resource(or_io::Asset::Clips(dict)) = payload else {
        return;
    };

    if or_anim::clip::clips(dict).next().is_none() {
        empty_centered(ui, "No clips in this dictionary");
        return;
    }

    let id_root = ui.make_persistent_id("hierarchy_ycd");
    let filter_active = !super::ui_state(state).filter.is_empty();
    let filter_lc = super::ui_state(state).filter.to_ascii_lowercase();

    let mut total = 0;
    let rows: Vec<(u32, String, &or_io::gta5::CrClipAny)> = or_anim::clip::clips(dict)
        .filter_map(|(key, clip)| {
            total += 1;
            let name = &or_anim::clip::header(clip).name.data;
            let label = if name.is_empty() {
                format!("#{key:08X}")
            } else {
                name.clone()
            };
            (!filter_active || label.to_ascii_lowercase().contains(&filter_lc))
                .then_some((key, label, clip))
        })
        .collect();

    let count_text = if filter_active {
        format!("{} of {} clips match", rows.len(), total)
    } else {
        format!(
            "{} clips, {} animations",
            total,
            dict.anim_dictionary
                .as_deref()
                .map_or(0, |a| a.animations.entries().count())
        )
    };
    ui.label(egui::RichText::new(count_text).color(theme::TEXT_SECONDARY));
    ui.add_space(crate::ui::theme::SPACING_HAIR);

    let playing = state
        .preview_scene
        .clip
        .filter(|c| c.document == doc_id)
        .map(|c| c.clip_key);
    let reveal = revealing(state, doc_id).and_then(|sel| {
        rows.iter()
            .position(|(key, ..)| SelectionKey::dict_entry(*key) == sel)
    });

    rows_in_view(ui, rows.len(), reveal, |ui, i| {
        let (key, label, clip) = &rows[i];
        let sel = SelectionKey::dict_entry(*key);
        let row_id = id_root.with(("ycd_clip", *key));
        consume_scroll_to(state, doc_id, sel, ui.ctx(), row_id);
        let selected = state.selection.is_selected(doc_id, sel);
        let is_playing = playing == Some(*key);
        let label_color = if selected {
            theme::ACCENT_TEXT
        } else {
            theme::TEXT_PRIMARY
        };
        let animation = or_anim::clip::primary(dict, clip);
        let frames = animation.map_or(0, |a| a.num_frames);
        let bones = animation.map_or(0, |a| or_anim::clip::bone_ids(a).len());
        let duration = or_anim::clip::duration(clip);

        let resp = leaf_row(ui, |ui| {
            let job = icons::icon_label(
                &icons::doc_kind_icon(DocumentKind::Ycd, false),
                label.clone(),
                label_color.into(),
            );
            ui.horizontal(|ui| {
                let r = ui.selectable_label(selected, job);
                if is_playing {
                    ui.label(egui::RichText::new("▶").small().color(theme::SUCCESS));
                }
                ui.add(detail_label(format!("{duration:.2}s {frames}f {bones}b")));
                r
            })
            .inner
        });
        pulse_scroll_into_view(state, doc_id, sel, &resp);
        if resp.clicked() {
            state.selection.select(doc_id, sel);
            state.preview_scene.set_clip(doc_id, *key);
            state.animation.session.invalidate();
        }
    });
}
