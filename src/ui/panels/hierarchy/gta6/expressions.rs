//! A scanned GTA VI expression set in the outline, a row per group of the tracks it reads or
//! writes and a row per track beneath it, as GTA V's expression dictionary lists its expressions;
//! the status line of the row picked, and the set's facts in the centre.

use or_io::gta6::anim::{offered_facial_outputs, track_label, ExpressionGroup, Expressions};

use super::*;
use crate::state::capabilities::FormatCapabilities;
use crate::state::gta6_face::{facts, group_label, track_detail};

/// The expression set's row of the capability table.
pub(crate) const CAPABILITIES: FormatCapabilities = FormatCapabilities {
    selection_summary: Some(summary),
    outline: Some(draw_rows),
    has_outline_children: Some(has_rows),
    inspector: Some(draw_facts),
    edited_sections: Some(crate::state::gta6_expression_edit::edited_save),
    ..FormatCapabilities::none(DocumentKind::Gta6Expressions)
};

/// The selection of group `group` of [`ExpressionGroup::ALL`], or of its track `track`.
fn row_id(group: usize, track: Option<usize>) -> SelectionKey {
    SelectionKey::ExpressionTrack { group, track }
}

/// The group a selection picks, and the track where it is a track's row.
fn row_of(sel: SelectionKey) -> Option<(ExpressionGroup, Option<usize>)> {
    let SelectionKey::ExpressionTrack { group, track } = sel else {
        return None;
    };
    let group = *ExpressionGroup::ALL.get(group)?;
    Some((group, track))
}

/// What the row `sel` picks states: a group's count of tracks, or a track's id, word and detail.
fn picked(
    install: &crate::state::gta6::install::InstallSession,
    set: &Expressions,
    sel: SelectionKey,
) -> Option<String> {
    let (group, track) = row_of(sel)?;
    let tracks = &group.of(set)?.tracks;
    let label = group_label(group);
    let Some((k, &(id, word))) = track.and_then(|k| tracks.get(k).map(|t| (k, t))) else {
        return Some(tr_n!(
            "{group}: {count} track",
            "{group}: {count} tracks",
            tracks.len(),
            group = label
        ));
    };
    Some(tr!(
        "{group}: {id} {word} ({at} of {total}), {detail}",
        group = label,
        id = crate::state::gta6_names::said32(install, id),
        word = track_label(word),
        at = k + 1,
        total = tracks.len(),
        detail = track_detail(set, group, k)
    ))
}

/// The set's key, and how many tracks it reads and writes.
fn whole(install: &crate::state::gta6::install::InstallSession, set: &Expressions) -> String {
    let count = |reads: bool| -> usize {
        (ExpressionGroup::ALL.iter())
            .filter(|g| g.reads() == reads)
            .filter_map(|g| g.of(set))
            .map(|t| t.tracks.len())
            .sum()
    };
    tr!(
        "Expression set {key}, tracks read: {reads}, tracks written: {writes}",
        key = crate::state::gta6_names::said32(install, set.key),
        reads = count(true),
        writes = count(false)
    )
}

pub(crate) fn summary_with(
    install: &crate::state::gta6::install::InstallSession,
    set: &Expressions,
    sel: SelectionKey,
) -> String {
    picked(install, set, sel).unwrap_or_else(|| whole(install, set))
}

/// The status line of the row picked, else the set's key and counts.
fn summary(payload: &DocPayload, sel: SelectionKey) -> String {
    let DocPayload::Gta6Expressions(set) = payload else {
        return String::new();
    };
    summary_with(&Default::default(), set, sel)
}

/// Whether the set holds a track, which is a row.
fn has_rows(payload: &DocPayload) -> bool {
    let DocPayload::Gta6Expressions(set) = payload else {
        return false;
    };
    (ExpressionGroup::ALL.iter()).any(|g| g.of(set).is_some_and(|t| !t.tracks.is_empty()))
}

/// A collapsing row per group of the set's tracks, a row per track beneath it; a click selects one.
fn draw_rows(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
    let Some(DocPayload::Gta6Expressions(set)) = state.document(doc_id).map(|d| &d.payload) else {
        return;
    };
    let set = std::sync::Arc::clone(set);
    let id_root = ui.make_persistent_id(("hierarchy_gta6_expressions", doc_id));
    let mut clicked = None;
    for (g, group) in ExpressionGroup::ALL.into_iter().enumerate() {
        let Some(tracks) = group.of(&set).filter(|t| !t.tracks.is_empty()) else {
            continue;
        };
        let header = format!("{} ({})", group_label(group), tracks.tracks.len());
        let selected = state.selection.is_selected(doc_id, row_id(g, None));
        let response = collapsing_row(
            ui,
            id_root.with(g),
            true,
            |ui, _| ui.selectable_label(selected, header),
            |ui| {
                for (k, (id, word)) in tracks.tracks.iter().enumerate() {
                    let selected = state.selection.is_selected(doc_id, row_id(g, Some(k)));
                    let response = leaf_row(ui, |ui| {
                        let response = ui.selectable_label(selected, format!("hash_{id:08X}"));
                        ui.add(detail_label(track_label(*word)));
                        response
                    });
                    if response.clicked() {
                        clicked = Some(row_id(g, Some(k)));
                    }
                }
            },
        );
        if response.clicked() {
            clicked = Some(row_id(g, None));
        }
    }
    if let Some(sel) = clicked {
        state.selection.select(doc_id, sel);
    }
}

/// The set's facts in the centre, under the status line of the row picked.
fn draw_facts(
    ui: &mut egui::Ui,
    state: &mut AppState,
    doc_id: DocumentId,
    selection: Option<SelectionKey>,
) {
    let Some(DocPayload::Gta6Expressions(set)) = state.document(doc_id).map(|d| &d.payload) else {
        return;
    };
    let set = std::sync::Arc::clone(set);
    if let Some((sel, said)) =
        selection.and_then(|sel| Some((sel, picked(&state.gta6.install, &set, sel)?)))
    {
        ui.strong(said);
        if let Some((group, Some(track))) = row_of(sel) {
            draw_id(ui, state, (doc_id, sel), &set, group, track);
            draw_add_remove(ui, state, (doc_id, sel), group, track);
            if group == ExpressionGroup::Inputs {
                draw_write_as_output(ui, state, doc_id, &set, track);
            }
        }
        ui.separator();
    }
    for line in facts(&state.gta6.install, &set).lines() {
        ui.label(line);
    }
}

/// The picked track's id, `hash_` and eight hex digits or a name to hash, written once the field
/// lets go.
fn draw_id(
    ui: &mut egui::Ui,
    state: &mut AppState,
    (doc_id, sel): (DocumentId, SelectionKey),
    set: &Expressions,
    group: ExpressionGroup,
    track: usize,
) {
    let Some(&(id, _)) = group.of(set).and_then(|t| t.tracks.get(track)) else {
        return;
    };
    let key = egui::Id::new(("gta6_expression_id", doc_id, sel));
    let held = format!("hash_{id:08X}");
    let mut text = (ui.data(|d| d.get_temp::<String>(key))).unwrap_or_else(|| held.clone());
    let mut typed = None;
    ui.horizontal(|ui| {
        ui.label(tr!("Id"));
        let response = ui.add(egui::TextEdit::singleline(&mut text).desired_width(160.0));
        if response.changed() {
            ui.data_mut(|d| d.insert_temp(key, text.clone()));
        }
        if response.lost_focus() {
            ui.data_mut(|d| d.remove::<String>(key));
            typed = (text != held).then(|| text.clone());
        }
    });
    let typed = typed
        .as_deref()
        .and_then(crate::state::gta6_expression_edit::typed_id);
    if let Some(id) = typed {
        state.edit_gta6_expression_id(doc_id, group, track, id);
    }
}

/// Add, a copy of the picked track under the id typed after its group's last, and Remove; only
/// for a group whose tracks the set's rules let change.
fn draw_add_remove(
    ui: &mut egui::Ui,
    state: &mut AppState,
    (doc_id, sel): (DocumentId, SelectionKey),
    group: ExpressionGroup,
    track: usize,
) {
    if !group.takes_tracks() {
        return;
    }
    let key = egui::Id::new(("gta6_expression_new_id", doc_id, sel));
    let mut text = (ui.data(|d| d.get_temp::<String>(key))).unwrap_or_default();
    let id = crate::state::gta6_expression_edit::typed_id(&text);
    let (mut add, mut remove) = (false, false);
    ui.horizontal(|ui| {
        ui.label(tr!("New track's id"));
        let response = ui.add(egui::TextEdit::singleline(&mut text).desired_width(160.0));
        if response.changed() {
            ui.data_mut(|d| d.insert_temp(key, text.clone()));
        }
        add = ui
            .add_enabled(id.is_some(), egui::Button::new(tr!("Add")))
            .clicked();
        remove = ui.button(tr!("Remove")).clicked();
    });
    if let Some(id) = id.filter(|_| add) {
        if state.add_gta6_expression_track(doc_id, group, track, id) {
            ui.data_mut(|d| d.remove::<String>(key));
        }
    }
    if remove {
        state.remove_gta6_expression_track(doc_id, group, track);
    }
}

/// Beside a facial control the set reads and group D is known to take, a button that writes it
/// too, the first of group D included.
fn draw_write_as_output(
    ui: &mut egui::Ui,
    state: &mut AppState,
    doc_id: DocumentId,
    set: &Expressions,
    track: usize,
) {
    let Some(&(id, _)) = set.inputs.tracks.get(track) else {
        return;
    };
    if !offered_facial_outputs(set).contains(&id) {
        return;
    }
    if ui
        .button(tr!("Add to the facial controls it writes"))
        .clicked()
    {
        // Group D's track 0 gives the word; an empty group D takes the one word it is known to.
        state.add_gta6_expression_track(doc_id, ExpressionGroup::FacialOutputs, 0, id);
    }
}
