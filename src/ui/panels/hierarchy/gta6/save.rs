//! A GTA VI save in the outline: a row per block of a story save, or the one payload of a
//! record, each opening into the tree of its JSON. A story save's values are edited in place,
//! each edit a step of undo; a record is read only. The save's facts are in the centre.
//!
//! A console story save's file `0` is deciphered with the executable of the GTA VI install set,
//! opens as the story it holds, and is written back under its own header and tag.

use std::sync::Arc;

use or_io::gta6::names::Vocabulary;
use or_io::gta6::save::Save;
use serde_json::Value;

use super::*;
use crate::state::capabilities::FormatCapabilities;
use crate::state::gta6_save::{has_rows, key_name, member_count, summary, written_key};
pub(crate) use crate::state::gta6_save::{Gta6SaveDocument, SaveEdit};

#[path = "save_players.rs"]
mod players;

/// The members of one object or array the outline draws before it counts the rest.
// ponytail: a cap, not a virtual list; a typed array of thousands shows its first rows only.
const ROWS: usize = 256;

/// The save's row of the capability table.
pub(crate) const CAPABILITIES: FormatCapabilities = FormatCapabilities {
    selection_summary: Some(summary),
    outline: Some(draw_rows),
    has_outline_children: Some(has_rows),
    inspector: Some(draw_facts),
    ..FormatCapabilities::none(DocumentKind::Gta6Save)
};

/// What the outline keeps between frames.
#[derive(Clone, Default)]
struct Held {
    /// The text a key or its known name must hold for its row to be drawn.
    filter: String,
    /// The value being edited: its block, its path and the text typed so far.
    editing: Option<(usize, Vec<String>, String)>,
    /// Whether the field of the value being edited has still to take the keyboard.
    focus: bool,
    /// The key typed for a member to add.
    key: String,
}

/// The outline of one save while it is drawn: what it filters by, and the edits its rows asked for.
struct Tree<'a> {
    doc: &'a Gta6SaveDocument,
    /// The names of every archive harvested, as served when the outline is drawn.
    vocabulary: &'a Vocabulary,
    /// The filter, in lower case.
    filter: String,
    held: &'a mut Held,
    edits: Vec<(usize, Vec<String>, SaveEdit)>,
}

impl Tree<'_> {
    fn editable(&self) -> bool {
        match &self.doc.save {
            Save::Story(_) => true,
            // A record is editable where its payload is JSON, which is the one case it has a row.
            Save::Record(_) => !self.doc.rows.is_empty(),
        }
    }

    /// Whether `key` as it is written, or the known name it hashes, holds the filter.
    fn names(&self, key: &str) -> bool {
        let holds = |text: &str| text.to_lowercase().contains(&self.filter);
        holds(key) || key_name(self.vocabulary, key).is_some_and(holds)
    }

    /// Whether a key under `value` holds the filter.
    // ponytail: walks the tree each frame while a filter is typed; index the keys if a save is slow.
    fn holds(&self, value: &Value) -> bool {
        match value {
            Value::Object(map) => map.iter().any(|(key, v)| self.names(key) || self.holds(v)),
            Value::Array(items) => items.iter().any(|v| self.holds(v)),
            _ => false,
        }
    }

    /// A row per member of the object or array `value` whose key, or a key under it, holds the
    /// filter, each opening into its own, up to [`ROWS`]; `all` draws every member.
    fn members(
        &mut self,
        ui: &mut egui::Ui,
        id: egui::Id,
        row: usize,
        path: &mut Vec<String>,
        value: &Value,
        all: bool,
    ) {
        let is_object = value.is_object();
        let members: Vec<(String, &Value)> = match value {
            Value::Object(map) => map.iter().map(|(key, v)| (key.clone(), v)).collect(),
            Value::Array(items) => (items.iter().enumerate())
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
            _ => return,
        };
        let (mut drawn, mut more) = (0usize, 0usize);
        for (key, child) in members {
            let hit = all || (is_object && self.names(&key));
            if !hit && !self.holds(child) {
                continue;
            }
            if drawn == ROWS {
                more += 1;
                continue;
            }
            drawn += 1;
            let shown = match key_name(self.vocabulary, &key).filter(|_| is_object) {
                Some(name) => format!("{key}  {name}"),
                None => key.clone(),
            };
            let label = |ui: &mut egui::Ui| {
                ui.add(egui::Label::new(shown.as_str()).sense(egui::Sense::click()))
            };
            let id = id.with(&key);
            path.push(key);
            let response = match member_count(child) {
                Some(count) => collapsing_row(
                    ui,
                    id,
                    false,
                    |ui, _| {
                        let response = label(ui);
                        ui.add(detail_label(count.to_string()));
                        response
                    },
                    |ui| self.members(ui, id, row, path, child, hit),
                ),
                None => leaf_row(ui, |ui| {
                    let response = label(ui);
                    self.value(ui, row, path, child);
                    response
                }),
            };
            self.menu(&response, row, path, child, true);
            path.pop();
        }
        if more > 0 {
            ui.add(detail_label(tr_n!(
                "{count} more row not shown",
                "{count} more rows not shown",
                more
            )));
        }
    }

    /// A leaf's value: its text, which a click starts editing, or the field it is edited in,
    /// which Enter keeps and Escape leaves.
    fn value(&mut self, ui: &mut egui::Ui, row: usize, path: &[String], value: &Value) {
        let edited = |held: &Held| {
            (held.editing.as_ref()).is_some_and(|(at, of, _)| *at == row && of.as_slice() == path)
        };
        if !edited(self.held) {
            let shown = ui.add(detail_label(value.to_string()).sense(egui::Sense::click()));
            if !self.editable() {
                return;
            }
            let shown = shown.on_hover_text(tr!(
                "Click to edit the value as JSON: Enter keeps it, Escape leaves it"
            ));
            if shown.clicked() {
                // The file's own text, so a number keeps the digits it is written with.
                let text =
                    (self.doc.text_at(row, path)).map_or_else(|| value.to_string(), str::to_owned);
                self.held.editing = Some((row, path.to_vec(), text));
                self.held.focus = true;
            }
            return;
        }
        let Some((_, _, text)) = self.held.editing.as_mut() else {
            return;
        };
        let field = ui.text_edit_singleline(text);
        if std::mem::take(&mut self.held.focus) {
            field.request_focus();
        }
        let (enter, escape) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::Enter),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if field.lost_focus() && enter {
            let json = std::mem::take(text);
            self.edits.push((row, path.to_vec(), SaveEdit::Set(json)));
            self.held.editing = None;
        } else if escape || field.lost_focus() {
            self.held.editing = None;
        }
    }

    /// The menu of a row of a story save: add to the object or array it is, or take it out.
    fn menu(
        &mut self,
        response: &egui::Response,
        row: usize,
        path: &[String],
        value: &Value,
        removable: bool,
    ) {
        if !self.editable() {
            return;
        }
        response.context_menu(|ui| {
            let mut edit = None;
            match value {
                Value::Array(_) => {
                    if ui.button(tr!("Add an element")).clicked() {
                        edit = Some(SaveEdit::Add(None, "null".to_owned()));
                    }
                }
                Value::Object(_) => {
                    ui.horizontal(|ui| {
                        ui.label(tr!("Key"));
                        ui.text_edit_singleline(&mut self.held.key)
                            .on_hover_text(tr!(
                            "A name is written as its hash, and a key that starts with $ as it is"
                        ));
                    });
                    let key = self.held.key.trim();
                    let add = egui::Button::new(tr!("Add a member"));
                    if ui.add_enabled(!key.is_empty(), add).clicked() {
                        edit = Some(SaveEdit::Add(Some(written_key(key)), "null".to_owned()));
                    }
                }
                _ => {}
            }
            if removable && ui.button(tr!("Remove")).clicked() {
                edit = Some(SaveEdit::Remove);
            }
            if let Some(edit) = edit {
                self.edits.push((row, path.to_vec(), edit));
                ui.close_kind(egui::UiKind::Menu);
            }
        });
    }
}

/// A filter over keys, then a collapsing row per block or payload with its JSON beneath it; a
/// click selects the row, and the edits the rows asked for are made once they are drawn.
fn draw_rows(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
    let Some(DocPayload::Gta6Save(doc)) = state.document(doc_id).map(|d| &d.payload) else {
        return;
    };
    let doc = Arc::clone(doc);
    let id_root = ui.make_persistent_id(("hierarchy_gta6_save", doc_id));
    let mut held: Held = ui.data(|d| d.get_temp(id_root)).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(tr!("Filter keys"));
        ui.text_edit_singleline(&mut held.filter).on_hover_text(tr!(
            "Keeps the rows whose key, or the known name it hashes, holds this text"
        ));
    });
    let vocabulary = crate::state::gta6_names::vocabulary(&state.gta6.install);
    let mut tree = Tree {
        doc: &doc,
        vocabulary: &vocabulary,
        filter: held.filter.trim().to_lowercase(),
        held: &mut held,
        edits: Vec::new(),
    };
    let all = tree.filter.is_empty();
    let mut clicked = None;
    for (k, row) in doc.rows.iter().enumerate() {
        let Some((label, _)) = doc.row(k) else {
            continue;
        };
        if !all && !tree.holds(&row.value) {
            continue;
        }
        let selected = state
            .selection
            .is_selected(doc_id, SelectionKey::Row(k as u64));
        let id = id_root.with(k);
        let response = collapsing_row(
            ui,
            id,
            false,
            |ui, _| ui.selectable_label(selected, label),
            |ui| tree.members(ui, id, k, &mut Vec::new(), &row.value, all),
        );
        if response.clicked() {
            clicked = Some(SelectionKey::Row(k as u64));
        }
        tree.menu(&response, k, &[], &row.value, false);
    }
    let edits = std::mem::take(&mut tree.edits);
    // The outline's own hold on the save is let go first, so an edit changes it in place.
    drop(doc);
    ui.data_mut(|d| d.insert_temp(id_root, held));
    if let Some(sel) = clicked {
        state.selection.select(doc_id, sel);
    }
    for (row, path, edit) in edits {
        if let Err(why) = state.edit_gta6_save(doc_id, row, &path, &edit) {
            state.show_error_toast(why);
        }
    }
}

/// The save's facts in the centre, under the status line of the row picked.
fn draw_facts(
    ui: &mut egui::Ui,
    state: &mut AppState,
    doc_id: DocumentId,
    selection: Option<SelectionKey>,
) {
    let Some(DocPayload::Gta6Save(doc)) = state.document(doc_id).map(|d| &d.payload) else {
        return;
    };
    if let Some(said) = selection.and_then(|sel| doc.picked(sel)) {
        ui.strong(said);
        ui.separator();
    }
    for line in doc.facts() {
        ui.label(line);
    }
    let scrolled = egui::ScrollArea::vertical()
        .id_salt("gta6_save_players")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let action = players::draw(ui, &doc.players);
            let adopt = doc.is_sealed() && {
                ui.separator();
                ui.button(tr!("Write as the slot of another save…"))
                    .clicked()
            };
            (action, adopt)
        });
    let (action, adopt) = scrolled.inner;
    super::save_text::draw(ui, &doc.save);
    if let Some(action) = action {
        if let Err(why) = state.act_on_gta6_save(doc_id, action) {
            state.show_error_toast(why);
        }
    }
    if let Some(path) = adopt.then(file_dialogs::open_any_file).flatten() {
        match state.adopt_gta6_save_slot(doc_id, &path) {
            Ok(slot) => state.show_toast(tr!(
                "The save now writes as slot {slot}: save it as file 0 of a version folder of that slot",
                slot = slot
            )),
            Err(why) => state.show_error_toast(why),
        }
    }
}
