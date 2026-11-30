//! A scanned GTA VI dictionary's frame filters and animation records in the outline, a row each
//! under its name as GTA V's frame filter dictionary lists its filters, and the status line of the
//! one picked.

use or_io::gta6::headerless::{Entry, Resource};

use super::*;
use crate::ui::panels::selection_ids::dict_entry_unpack_part;

/// Each frame filter and animation record of `resource`, by code, in the dictionary's order.
fn listed(resource: &Resource) -> Vec<(u32, &Entry)> {
    let Resource::Dictionary(dict) = resource else {
        return Vec::new();
    };
    (dict.entries.iter())
        .filter_map(|(code, e)| match e {
            Ok(entry @ (Entry::FrameFilter { .. } | Entry::AnimationRecord { .. })) => {
                Some((*code, entry))
            }
            _ => None,
        })
        .collect()
}

/// Whether `resource` is a dictionary holding a frame filter or an animation record.
pub(crate) fn holds_filters(resource: &Resource) -> bool {
    !listed(resource).is_empty()
}

/// An entry's name, and how many tracks or bones it weights or sets.
fn named(entry: &Entry) -> (&str, String) {
    match entry {
        Entry::FrameFilter { name, tracks } => (
            name.as_str(),
            tr_n!("{count} track", "{count} tracks", tracks.len()),
        ),
        Entry::AnimationRecord { name, bones } => (
            name.as_str(),
            tr_n!("{count} bone", "{count} bones", bones.len()),
        ),
        _ => ("", String::new()),
    }
}

/// A row for each frame filter and animation record of `resource`; a click selects it.
pub(super) fn draw_gta6_filters(
    ui: &mut egui::Ui,
    state: &mut AppState,
    doc_id: DocumentId,
    resource: &Resource,
) {
    let mut clicked = None;
    for (code, entry) in listed(resource) {
        let (name, detail) = named(entry);
        let sel = dict_entry_id(code);
        let selected = state.selection.is_selected(doc_id, sel);
        let response = leaf_row(ui, |ui| {
            ui.horizontal(|ui| {
                let response = ui.selectable_label(selected, name);
                ui.add(detail_label(detail));
                response
            })
            .inner
        });
        if response.clicked() {
            clicked = Some(sel);
        }
    }
    if let Some(sel) = clicked {
        state.selection.select(doc_id, sel);
    }
}

/// The status line of the frame filter or animation record `selection` picks, else what the
/// dictionary holds of them; `None` for a dictionary of neither, or of drawables with none picked.
pub(crate) fn summary(resource: &Resource, selection: u64) -> Option<String> {
    let listed = listed(resource);
    if listed.is_empty() {
        return None;
    }
    let picked = (is_dict_entry_selection(selection))
        .then(|| dict_entry_unpack_part(selection).0)
        .and_then(|code| listed.iter().position(|(c, _)| *c == code));
    let Some(at) = picked else {
        if crate::state::gta6_resource::dictionary_drawables(resource)
            .next()
            .is_some()
        {
            return None;
        }
        let filters = (listed.iter())
            .filter(|(_, e)| matches!(e, Entry::FrameFilter { .. }))
            .count();
        return Some(tr!(
            "{filters} frame filters, {records} animation records",
            filters = filters,
            records = listed.len() - filters
        ));
    };
    let (name, detail) = named(listed[at].1);
    let said = match listed[at].1 {
        Entry::FrameFilter { .. } => tr!(
            "Frame filter: {name} ({at} of {total}), {detail}",
            name = name,
            at = at + 1,
            total = listed.len(),
            detail = detail
        ),
        _ => tr!(
            "Animation record: {name} ({at} of {total}), {detail}",
            name = name,
            at = at + 1,
            total = listed.len(),
            detail = detail
        ),
    };
    Some(said)
}
