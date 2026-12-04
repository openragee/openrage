//! The search panel: a content search over the active install that runs on a
//! worker and can be stopped, and the install's kept index, built once and asked at once.

use or_title::install::search_index::Kind;

use crate::state::navigation::Arrival;
use crate::state::search_session::{split_extensions, SearchMode, SearchRequest};
use crate::state::{AppState, DocumentId, Selection};
use crate::ui::commands::{self, Action, Command, Hits, Target};
use crate::ui::theme;

/// The document a result list's [`Selection`] files its rows under; the list holds nothing else.
pub(crate) const RESULTS: DocumentId = DocumentId(0);

pub fn draw(ui: &mut egui::Ui, state: &mut AppState) {
    if state.find.session.is_running() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }

    let install = state
        .prefs
        .active_game
        .and_then(|game| state.prefs.game_paths.get(game).cloned());
    if install.is_none() {
        ui.add_space(theme::SPACING_RELAXED);
        ui.vertical_centered(|ui| {
            ui.colored_label(
                theme::TEXT_DIM,
                tr!("Choose a game install before searching it (Settings ▸ Games)."),
            );
        });
        return;
    }

    let install = install.unwrap();
    ui.horizontal(|ui| {
        let index = &mut state.find.session.index;
        if ui.selectable_label(!index.shown, tr!("Scan")).clicked() {
            index.shown = false;
        }
        if ui.selectable_label(index.shown, tr!("Index")).clicked() {
            index.shown = true;
        }
    });
    if state.find.session.index.shown {
        draw_index(ui, state, &install);
        return;
    }
    draw_query(ui, state, install);
    ui.add_space(theme::SPACING_SNUG);
    draw_status(ui, state);
    ui.separator();
    draw_results(ui, state);
}

fn draw_query(ui: &mut egui::Ui, state: &mut AppState, install: std::path::PathBuf) {
    let mut submit = false;
    ui.horizontal(|ui| {
        let resp = ui.add(
            egui::TextEdit::singleline(&mut state.find.query.pattern)
                .desired_width(280.0)
                .hint_text(match state.find.query.mode {
                    SearchMode::Hex => "52 50 46 37",
                    _ => "WEAPON_RAILGUN",
                }),
        );
        submit |= resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

        for mode in SearchMode::ALL {
            let selected = state.find.query.mode == mode;
            if ui.selectable_label(selected, mode.label()).clicked() {
                state.find.query.mode = mode;
            }
        }
        ui.add_enabled(
            state.find.query.mode != SearchMode::Hex,
            egui::Checkbox::new(&mut state.find.query.case_sensitive, "Aa"),
        )
        .on_hover_text(tr!("Case sensitive. Hex is always exact."));
    });

    ui.horizontal(|ui| {
        ui.label(tr!("Only"));
        ui.add(
            egui::TextEdit::singleline(&mut state.find.query.extensions)
                .desired_width(120.0)
                .hint_text("meta,ytd"),
        )
        .on_hover_text(tr!(
            "Extensions to open. Everything else is skipped without being read, which is \
             most of the cost."
        ));
        ui.label(tr!("under"));
        ui.add(
            egui::TextEdit::singleline(&mut state.find.query.under)
                .desired_width(200.0)
                .hint_text(tr!("whole install")),
        )
        .on_hover_text(tr!(
            "A container or path prefix, e.g. `x64a.rpf` or `common/data`."
        ));

        ui.separator();
        if state.find.session.is_running() {
            if ui.button(tr!("Stop")).clicked() {
                state.cancel_job(crate::state::jobs::JobKind::Search);
            }
        } else if ui.button(tr!("Search")).clicked() {
            submit = true;
        }
        if !state.find.session.hits.is_empty() {
            if ui.button(tr!("Copy results")).clicked() {
                ui.ctx().copy_text(state.find.session.export());
            }
            if ui.button(tr!("Export…")).clicked() {
                export_to_file(state);
            }
        }
    });

    if submit && !state.find.session.is_running() {
        let request = SearchRequest {
            pattern: state.find.query.pattern.clone(),
            mode: state.find.query.mode,
            case_sensitive: state.find.query.case_sensitive,
            extensions: split_extensions(&state.find.query.extensions),
            under: state.find.query.under.clone(),
            max_hits: 0,
        };
        let provider = state.keys.provider();
        state.find.session.start(request, install, provider);
    }
}

fn draw_status(ui: &mut egui::Ui, state: &AppState) {
    if let Some(error) = &state.find.session.error {
        ui.colored_label(theme::ERROR, error);
        return;
    }
    let progress = &state.find.session.progress;
    let line = format!(
        "{} match(es) · {} file(s) read of {} seen · {}",
        progress.hits,
        progress.files_read,
        progress.files_seen,
        if state.find.session.is_running() {
            "searching…"
        } else if progress.stopped {
            "stopped"
        } else if progress.files_seen == 0 {
            "idle"
        } else {
            "done"
        }
    );
    ui.colored_label(theme::TEXT_SECONDARY, egui::RichText::new(line).small());
    if state.find.session.truncated() {
        ui.colored_label(
            theme::WARNING,
            egui::RichText::new(tr!(
                "Result list is full; narrow the search to see the rest."
            ))
            .small(),
        );
    }
}

fn draw_results(ui: &mut egui::Ui, state: &mut AppState) {
    if state.find.session.hits.is_empty() {
        ui.add_space(theme::SPACING_RELAXED);
        ui.vertical_centered(|ui| {
            ui.colored_label(
                theme::TEXT_DIM,
                if state.find.session.is_running() {
                    tr!("No matches yet.")
                } else {
                    tr!("No results.")
                },
            );
        });
        return;
    }

    let row_height = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
    let count = state.find.session.hits.len();
    let mut asked: Option<Command> = None;
    // ⚠ The selected hit's lines below keep their room whether or not one is
    // selected: the list fills the height it is given, and a layout that
    // changed on a click would move the rows under the next one.
    let small = ui.text_style_height(&egui::TextStyle::Small);
    let foot = 2.0 * small + 3.0 * ui.spacing().item_spacing.y + 6.0;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .max_height((ui.available_height() - foot).max(row_height))
        .show_rows(ui, row_height, count, |ui, range| {
            for i in range {
                let hit = &state.find.session.hits[i];
                let label = format!(
                    "{}  ({} hit{})",
                    hit.path,
                    hit.offsets.len(),
                    if hit.offsets.len() == 1 { "" } else { "s" }
                );
                let text = egui::RichText::new(label).monospace();
                let container = hit.container.clone();
                let resp = result_row(ui, &mut state.find.session.selection, i, count, text);
                hits_menu(&resp, state, Hits::Search, i, &mut asked);
                if resp.on_hover_text(container).double_clicked() {
                    asked = open_hit(state, Hits::Search, i);
                }
            }
        });
    if let Some(command) = asked {
        commands::run(state, ui.ctx(), &command);
    }

    let Some(hit) = state
        .find
        .session
        .selection
        .selected(RESULTS)
        .and_then(crate::state::SelectionKey::row)
        .and_then(|i| state.find.session.hits.get(i as usize))
    else {
        return;
    };
    ui.separator();
    ui.label(
        egui::RichText::new(format!("{}  <=  {}", hit.path, hit.container))
            .small()
            .color(theme::TEXT_SECONDARY),
    );
    if let Some(preview) = &hit.preview {
        ui.add(
            egui::Label::new(egui::RichText::new(preview).monospace().small())
                .wrap_mode(egui::TextWrapMode::Extend),
        );
    }
}

/// A result row, clicked as the tree's rows are.
pub(crate) fn result_row(
    ui: &mut egui::Ui,
    selection: &mut Selection,
    row: usize,
    rows: usize,
    text: egui::RichText,
) -> egui::Response {
    let id = crate::state::SelectionKey::Row(row as u64);
    let resp = ui.selectable_label(selection.is_selected(RESULTS, id), text);
    if resp.clicked() {
        let modifiers = ui.input(|i| i.modifiers);
        if modifiers.shift {
            let order: Vec<crate::state::SelectionKey> = (0..rows as u64)
                .map(crate::state::SelectionKey::Row)
                .collect();
            selection.select_range(RESULTS, id, &order);
        } else if modifiers.command || modifiers.ctrl {
            selection.toggle(RESULTS, id);
        } else {
            selection.select(RESULTS, id);
        }
    }
    resp
}

/// What a double click on `row` runs: Open.
pub(crate) fn open_hit(state: &AppState, list: Hits, row: usize) -> Option<Command> {
    let target = Target::Hits {
        list,
        rows: vec![row],
    };
    commands::on(state, Action::OpenSelection, target)
}

/// `row`'s menu: Open, Reveal in tree, Extract… and Copy path, on every result selected when `row` is one of them.
pub(crate) fn hits_menu(
    resp: &egui::Response,
    state: &AppState,
    list: Hits,
    row: usize,
    asked: &mut Option<Command>,
) {
    resp.context_menu(|ui| {
        let selection = match list {
            Hits::Search => &state.find.session.selection,
            Hits::Inside(_) => &state.find.deep.selection,
        };
        let picked = selection.selected_ids(RESULTS);
        let mut rows = vec![row];
        if picked.len() > 1 && picked.contains(&crate::state::SelectionKey::Row(row as u64)) {
            ui.label(
                egui::RichText::new(format!("{} selected", picked.len()))
                    .small()
                    .color(theme::TEXT_SECONDARY),
            );
            ui.separator();
            rows.extend(
                (picked.iter().filter_map(|&r| r.row()).map(|r| r as usize)).filter(|&r| r != row),
            );
        }
        let target = Target::Hits { list, rows };
        for action in [Action::OpenSelection, Action::RevealInTree, Action::Extract] {
            commands::offer(ui, state, action, &target, asked);
        }
        ui.separator();
        commands::offer(ui, state, Action::CopyPath, &target, asked);
    });
}

/// The tree on screen with nothing filtered out of it, so a revealed row is drawn.
pub(crate) fn show_tree(state: &mut AppState) {
    super::hierarchy::ui_state(state).filter.clear();
    state.find.deep.clear();
    let ws = state.active_workspace;
    state
        .workspace_docks
        .reveal(ws, super::registry::ids::FILES);
}

fn export_to_file(state: &mut AppState) {
    let Some(path) = crate::platform::file_dialogs::ask(tr!("Export Search Results"), |dialog| {
        dialog
            .set_file_name("search-results.tsv")
            .add_filter(tr!("Tab-separated"), &["tsv", "txt"])
            .save_file()
    }) else {
        return;
    };
    state.export_search_results(&path);
}

/// The Index mode: the install's kept index, its build, and a query of it.
fn draw_index(ui: &mut egui::Ui, state: &mut AppState, install: &std::path::Path) {
    state.find.session.index.follow(Some(install));
    let index = &state.find.session.index;
    if index.is_building() || index.is_loading() || index.is_asking() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
    draw_index_status(ui, state);
    ui.add_space(theme::SPACING_SNUG);
    draw_index_query(ui, state);
    ui.separator();
    draw_index_results(ui, state);
}

fn draw_index_status(ui: &mut egui::Ui, state: &mut AppState) {
    let mut build = None;
    let session = &mut state.find.session.index;
    let line = if session.is_loading() {
        tr!("Loading the index…").to_string()
    } else if let Some(index) = &session.index {
        tr!(
            "Indexed {when}: {records} record(s), {size}",
            when = utc(index.info.built),
            records = index.records(),
            size = mib(index.info.bytes)
        )
    } else {
        tr!("This install has no index yet. Build one to search it without reading it again.")
            .to_string()
    };
    ui.colored_label(theme::TEXT_SECONDARY, egui::RichText::new(line).small());
    if let Some(built) = &session.built {
        ui.colored_label(theme::TEXT_DIM, egui::RichText::new(built).small());
    }
    ui.horizontal(|ui| {
        if let Some((done, total, records)) = session.progress() {
            let fraction = if total > 0 {
                (done as f32 / total as f32).min(1.0)
            } else {
                0.0
            };
            let text = tr!(
                "{done} of {total} file(s), {records} record(s)",
                done = done,
                total = total,
                records = records
            );
            ui.add(
                egui::ProgressBar::new(fraction)
                    .desired_width(240.0)
                    .text(text),
            );
            if ui.button(tr!("Stop")).clicked() {
                session.stop_build();
            }
            return;
        }
        if ui
            .button(tr!("Build"))
            .on_hover_text(tr!("Read the whole install and write a new index."))
            .clicked()
        {
            build = Some(false);
        }
        if ui
            .add_enabled(session.index.is_some(), egui::Button::new(tr!("Update")))
            .on_hover_text(tr!(
                "Read only the files on disk whose size or time changed since the index was built."
            ))
            .clicked()
        {
            build = Some(true);
        }
        ui.checkbox(&mut session.metadata, tr!("Metadata as XML"))
            .on_hover_text(tr!(
            "Also write each binary metadata file as XML and index it. Slow, and the index grows."
        ));
    });
    if let Some(error) = &session.error {
        ui.colored_label(theme::ERROR, error);
    }
    if let Some(update) = build {
        state.build_search_index(update);
    }
}

fn draw_index_query(ui: &mut egui::Ui, state: &mut AppState) {
    let session = &mut state.find.session.index;
    let ready = session.index.is_some();
    let languages = (session.index.as_ref()).map_or_else(String::new, |i| i.languages().join(", "));
    let mut submit = false;
    ui.horizontal(|ui| {
        let resp = ui.add_enabled(
            ready,
            egui::TextEdit::singleline(&mut session.text)
                .desired_width(280.0)
                .hint_text(tr!("a name, words, or a hash (0x…, decimal)")),
        );
        submit |= resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let enabled = ready && !session.is_asking();
        if ui
            .add_enabled(enabled, egui::Button::new(tr!("Search")))
            .clicked()
        {
            submit = true;
        }
    });
    ui.horizontal_wrapped(|ui| {
        for (at, kind) in Kind::ALL.into_iter().enumerate() {
            ui.checkbox(&mut session.kinds[at], kind_label(kind));
        }
        ui.separator();
        ui.label(tr!("Language"));
        let lang = ui.add(
            egui::TextEdit::singleline(&mut session.lang)
                .desired_width(90.0)
                .hint_text(tr!("any")),
        );
        if !languages.is_empty() {
            lang.on_hover_text(languages);
        }
    });
    if submit && ready {
        session.ask();
    }
}

fn draw_index_results(ui: &mut egui::Ui, state: &mut AppState) {
    let count = state.find.session.index.hits.len();
    if count == 0 {
        ui.add_space(theme::SPACING_RELAXED);
        ui.vertical_centered(|ui| {
            let empty = if state.find.session.index.is_asking() {
                tr!("Searching…")
            } else {
                tr!("No results.")
            };
            ui.colored_label(theme::TEXT_DIM, empty);
        });
        return;
    }
    let row_height = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
    let mut asked: Option<(usize, Arrival)> = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show_rows(ui, row_height, count, |ui, range| {
            for i in range {
                let index = &mut state.find.session.index;
                let hit = &index.hits[i];
                let path = hit.tree_path();
                let label = format!("[{}]  {}  {}", kind_label(hit.kind), path, hit.snippet);
                let mut hover = hit.archive.clone();
                if let Some(hash) = &hit.hash {
                    hover.push_str(&format!("\n{hash}"));
                }
                if let Some(lang) = &hit.lang {
                    hover.push_str(&format!("\n{lang}"));
                }
                let text = egui::RichText::new(label).monospace();
                let resp = result_row(ui, &mut index.selection, i, count, text);
                resp.context_menu(|ui| {
                    if ui.button(tr!("Open")).clicked() {
                        asked = Some((i, Arrival::Open));
                        ui.close_kind(egui::UiKind::Menu);
                    }
                    if ui.button(tr!("Reveal in tree")).clicked() {
                        asked = Some((i, Arrival::Reveal));
                        ui.close_kind(egui::UiKind::Menu);
                    }
                    if ui.button(tr!("Copy path")).clicked() {
                        ui.ctx().copy_text(path.clone());
                        ui.close_kind(egui::UiKind::Menu);
                    }
                });
                if resp.on_hover_text(hover).double_clicked() {
                    asked = Some((i, Arrival::Open));
                }
            }
        });
    if let Some((row, then)) = asked {
        if matches!(then, Arrival::Reveal) {
            show_tree(state);
        }
        state.go_to_index_hit(row, then);
    }
}

fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Name => tr!("Names"),
        Kind::Hash => tr!("Hashes"),
        Kind::Text => tr!("Text"),
        Kind::GameText => tr!("Game text"),
        Kind::Metadata => tr!("Metadata"),
    }
}

/// A Unix time as a UTC date and time, `2026-12-04 09:30 UTC`.
fn utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    // A day count to a civil date through 400-year eras of 146,097 days, years starting in March.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let (hour, minute) = (rest / 3_600, rest % 3_600 / 60);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

fn mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / (1u64 << 20) as f64)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_unix_time_reads_as_its_utc_date() {
        assert_eq!(super::utc(0), "1970-01-01 00:00 UTC");
        assert_eq!(super::utc(951_782_400 + 3_660), "2000-02-29 01:01 UTC");
    }
}
