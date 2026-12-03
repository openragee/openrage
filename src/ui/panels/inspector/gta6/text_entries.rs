//! A GTA VI text table's keys added and removed, and every text table of its install searched in
//! every language: the keys found, a line per language, a line's text edited and the edits saved,
//! each language into its own row, and a double-click opening that table at that key.

use crate::state::gta6_modding::text_search::{self, Line};
use crate::state::gta6_text::Gta6TextDocument;
use crate::state::{AppState, DocPayload, DocumentId};
use crate::ui::theme;

/// The most keys found the view draws.
const SHOWN: usize = 200;
/// Rows the list of keys found shows before it scrolls.
const ROWS_IN_VIEW: f32 = 16.0;

/// What a click in the view asks for once the list is let go.
enum Asked {
    Open(Box<Line>, u32),
    Save,
}

pub(super) fn draw(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
    show_focused_key(ui, state, doc_id);
    ui.separator();
    add_or_remove(ui, state, doc_id);
    ui.separator();
    search(ui, state, doc_id);
}

/// The key the line that opened this table holds, put in the table's filter once.
fn show_focused_key(ui: &egui::Ui, state: &AppState, doc_id: DocumentId) {
    let Some(path) = state.document(doc_id).and_then(|d| d.path.as_deref()) else {
        return;
    };
    if let Some(key) = text_search::take_focus(&state.gta6.modding, path) {
        let filter = egui::Id::new(("gxt2_search", doc_id));
        ui.ctx()
            .data_mut(|d| d.insert_temp(filter, format!("{key:08x}")));
    }
}

/// The document's text table, as an edit's step finds it again.
fn table_of(payload: &mut DocPayload) -> Option<&mut Gta6TextDocument> {
    match payload {
        DocPayload::Gta6Text(doc) => Some(&mut **doc),
        _ => None,
    }
}

fn add_or_remove(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
    ui.strong(tr!("Add or remove a key"));
    let (key_id, text_id) = (
        egui::Id::new(("gta6_text_new_key", doc_id)),
        egui::Id::new(("gta6_text_new_text", doc_id)),
    );
    let mut label: String = ui.data_mut(|d| d.get_temp(key_id)).unwrap_or_default();
    let mut text: String = ui.data_mut(|d| d.get_temp(text_id)).unwrap_or_default();
    let (mut add, mut remove) = (false, false);
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut label)
                .hint_text(tr!("Label, or 0x and its hash"))
                .desired_width(180.0),
        );
        ui.add(
            egui::TextEdit::singleline(&mut text)
                .hint_text(tr!("Text"))
                .desired_width(240.0),
        );
        let named = !label.trim().is_empty();
        add = ui
            .add_enabled(named, egui::Button::new(tr!("Add")))
            .clicked();
        remove = ui
            .add_enabled(named, egui::Button::new(tr!("Remove")))
            .clicked();
    });
    ui.data_mut(|d| {
        d.insert_temp(key_id, label.clone());
        d.insert_temp(text_id, text.clone());
    });
    ui.label(
        egui::RichText::new(tr!("A key added or removed changes the table's blocks, so the table is laid out again: a save into a copy of its archive is a patched copy only while the table still fits its row, else a rebuilt archive, which the game refuses because only its maker can sign the table."))
            .small()
            .color(theme::TEXT_SECONDARY),
    );
    if !(add || remove) {
        return;
    }
    let key = or_io::gta6::text::key_of(&label);
    let before = (state.document_mut(doc_id)).and_then(|d| table_of(&mut d.payload).cloned());
    let Some(before) = before else {
        return;
    };
    let shown = format!("{key:#010X}");
    let done = (state.document_mut(doc_id))
        .and_then(|d| table_of(&mut d.payload))
        .map(|doc| match add {
            true => doc.add_entry(key, text.clone()),
            false => doc.remove_entry(key),
        });
    match done {
        Some(Ok(())) => {
            let change = crate::state::Change::part("text table keys", before, table_of);
            let (step, said) = match add {
                true => (
                    tr!("Add key {key}", key = shown),
                    tr!("Key {key} is added, so the table's row grows: a save into a copy of its archive is a patched copy only while the table still fits its row, else a rebuilt archive, which the game refuses because only its maker can sign the table.", key = shown),
                ),
                false => (
                    tr!("Remove key {key}", key = shown),
                    tr!("Key {key} is removed, so the table is laid out again: a save into a copy of its archive is a patched copy only while the table still fits its row, else a rebuilt archive, which the game refuses because only its maker can sign the table.", key = shown),
                ),
            };
            state.record(doc_id, step, change);
            state.show_info_toast(said);
        }
        Some(Err(why)) => state.show_error_toast(why),
        None => {}
    }
}

fn search(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
    ui.strong(tr!("Search every language of the install"));
    let query_id = egui::Id::new("gta6_text_search_every_language");
    let mut query: String = ui.data_mut(|d| d.get_temp(query_id)).unwrap_or_default();
    let running = text_search::running(&state.gta6.modding);
    let mut start = false;
    ui.horizontal_wrapped(|ui| {
        let typed = ui.add(
            egui::TextEdit::singleline(&mut query)
                .hint_text(tr!("Label, hash or words"))
                .desired_width(240.0),
        );
        let entered = typed.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if running {
            ui.spinner();
            if ui.button(tr!("Stop")).clicked() {
                state.cancel_job(crate::state::jobs::JobKind::TextSearch);
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        } else {
            start = ui.button(tr!("Search")).clicked() || entered;
        }
    });
    ui.data_mut(|d| d.insert_temp(query_id, query.clone()));
    ui.label(
        egui::RichText::new(tr!("Reads every text table of every archive of the install, nested archives included, as a job: a key is found by its label, its hash or words of one of its texts, case and accents ignored, and shown with its text in every language. A double-click on a language opens that table at the key."))
            .small()
            .color(theme::TEXT_SECONDARY),
    );
    if start {
        if let Err(why) = state.search_gta6_texts(doc_id, &query) {
            state.show_error_toast(why);
        }
    }
    let asked = results(ui, state, running);
    match asked {
        Some(Asked::Open(line, key)) => state.open_gta6_text_line(&line, key),
        Some(Asked::Save) => {
            let picked = crate::platform::file_dialogs::pick_folder(tr!(
                "Folder for the new copies of the archives"
            ));
            if let Some(folder) = picked {
                if let Err(why) = state.save_gta6_text_edits(folder) {
                    state.show_error_toast(why);
                }
            }
        }
        None => {}
    }
}

/// The keys the last search found, a line per language, each line's text edited in place.
fn results(ui: &mut egui::Ui, state: &AppState, running: bool) -> Option<Asked> {
    let mut found = text_search::found(&state.gta6.modding);
    let searched = found.as_mut()?;
    match &searched.ended {
        None => {
            ui.label(tr!("Searching; the job list shows how far."));
            return None;
        }
        Some(Err(why)) => {
            ui.colored_label(theme::WARNING, why.clone());
            return None;
        }
        Some(Ok(())) => {}
    }
    ui.label(tr!(
        "{keys} keys found for {query} in {tables} text tables under {folder}; {refused} tables or archives were not read.",
        keys = searched.groups.len(),
        query = searched.query,
        tables = searched.tables,
        folder = searched.root.display(),
        refused = searched.refused
    ));
    if searched.cut {
        ui.colored_label(
            theme::WARNING,
            tr!(
                "More keys were found than the {most} kept: add words to find fewer.",
                most = text_search::MOST_KEYS
            ),
        );
    }
    let mut asked = None;
    let edited = (searched.groups.iter())
        .flat_map(|g| &g.lines)
        .any(|l| l.edit.as_ref().is_some_and(|e| *e != l.text));
    let row = ui.spacing().interact_size.y;
    egui::ScrollArea::vertical()
        .id_salt("gta6_text_search_results")
        .max_height(row * ROWS_IN_VIEW)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for group in searched.groups.iter_mut().take(SHOWN) {
                let key = group.key;
                let name = state.install.name_index.name_of(key);
                ui.strong(match name {
                    Some(name) => format!("{name}  {key:#010X}"),
                    None => format!("{key:#010X}"),
                });
                for line in &mut group.lines {
                    ui.horizontal(|ui| {
                        let place = format!("{}  {}", line.archive.display(), line.table.path);
                        let language = egui::RichText::new(&line.language).monospace();
                        let cell = ui.selectable_label(false, language).on_hover_text(place);
                        if cell.double_clicked() {
                            asked = Some(Asked::Open(Box::new(line.clone()), key));
                        }
                        if line.variants {
                            ui.label(line.text.as_str()).on_hover_text(tr!(
                                "This key holds grammatical variants: open its table to edit each form."
                            ));
                            return;
                        }
                        let mut value = line.edit.clone().unwrap_or_else(|| line.text.clone());
                        let field = egui::TextEdit::singleline(&mut value)
                            .desired_width(f32::INFINITY);
                        if ui.add(field).changed() {
                            line.edit = Some(value);
                        }
                    });
                }
            }
        });
    if searched.groups.len() > SHOWN {
        ui.label(tr!(
            "The first {shown} keys are shown: add words to find fewer.",
            shown = SHOWN
        ));
    }
    let save = egui::Button::new(tr!("Save the edits into new copies of their archives"));
    let clicked = ui
        .add_enabled(edited && !running, save)
        .on_hover_text(tr!("Writes each archive holding an edited line once, as a new file in a folder you pick: each language's table goes into its own row. The copy is patched, its table byte-identical, where every table still fits its row; no check read in the game's code rejects that, though the game has not been run with it. Else the copy is rebuilt, which the game refuses because only its maker can sign the table."))
        .clicked();
    if clicked {
        asked = Some(Asked::Save);
    }
    asked
}
