//! Getting around the tree: back and forward, breadcrumbs, the sort order and
//! the places a user keeps.

use super::*;

/// Back and forward from the keyboard and the mouse's side buttons, while the
/// pointer is over the panel.
///
/// ⚠ **Scoped to the panel**, because the same buttons mean something else
/// over the timeline and Alt+Left belongs to a text field that has focus.
pub(super) fn history_input(ui: &egui::Ui, state: &mut AppState) {
    if !ui.ui_contains_pointer() {
        return;
    }
    let typing = ui.ctx().egui_wants_keyboard_input();
    let (back, forward) = ui.ctx().input_mut(|i| {
        let back = i.pointer.button_pressed(egui::PointerButton::Extra1)
            || (!typing && i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowLeft));
        let forward = i.pointer.button_pressed(egui::PointerButton::Extra2)
            || (!typing && i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowRight));
        (back, forward)
    });
    if back {
        state.navigate_back();
    } else if forward {
        state.navigate_forward();
    }
}

pub(super) fn history_buttons(ui: &mut egui::Ui, state: &mut AppState) {
    let back = ui.add_enabled(
        state.navigation.can_go_back(),
        egui::Button::new(ph::ARROW_LEFT).small(),
    );
    let back = crate::ui::accessible_name::named(back, tr!("Back"))
        .on_hover_text(tr!("Back (Alt+Left, or the mouse's back button)"));
    if back.clicked() {
        state.navigate_back();
    }
    let forward = ui.add_enabled(
        state.navigation.can_go_forward(),
        egui::Button::new(ph::ARROW_RIGHT).small(),
    );
    let forward = crate::ui::accessible_name::named(forward, tr!("Forward"))
        .on_hover_text(tr!("Forward (Alt+Right)"));
    if forward.clicked() {
        state.navigate_forward();
    }
}

pub(super) fn sort_menu(ui: &mut egui::Ui, state: &mut AppState) {
    let current = state.prefs.explorer.sort;
    let glyph = if current.descending {
        ph::SORT_DESCENDING
    } else {
        ph::SORT_ASCENDING
    };
    ui.menu_button(format!("{glyph} {}", current.key.label()), |ui| {
        for key in SortKey::ALL {
            if ui.radio(current.key == key, key.label()).clicked() {
                state.set_explorer_sort(SortOrder { key, ..current });
                ui.close_kind(egui::UiKind::Menu);
            }
        }
        ui.separator();
        let mut descending = current.descending;
        if ui
            .add_enabled(
                current.key != SortKey::Stored,
                egui::Checkbox::new(&mut descending, tr!("Descending")),
            )
            .changed()
        {
            state.set_explorer_sort(SortOrder {
                descending,
                ..current
            });
        }
        ui.label(
            egui::RichText::new(tr!("Folders stay first in either direction."))
                .small()
                .color(theme::TEXT_SECONDARY),
        );
    })
    .response
    .on_hover_text(tr!("Sort archive contents"));
}

/// Go to File: the focus in the field of Files, with what the words find listed under it.
///
/// ⚠ With nothing open the start page fills the window and no Files panel is drawn, so the box of the palette is the field.
pub(crate) fn go_to_file(state: &mut AppState) {
    if state.documents.is_empty() {
        return crate::ui::panels::command_palette::go_to_file(state);
    }
    let on_screen = state.active_workspace;
    (state.workspace_docks).reveal(on_screen, crate::ui::panels::registry::ids::FILES);
    state.hide_start_page();
    // Each asking looks again for what changed on disk outside the tree.
    state.find.file_index.recheck = true;
    crate::ui::panels::command_palette::begin_finding(state);
    let files = ui_state(state);
    files.filter.clear();
    files.deep = false;
    files.focus_filter_next_frame = true;
    files.open_matches = true;
}

/// Go to file… as a button of the panel: the search of the whole install by name or by hash was on a key and in the palette alone.
pub(super) fn go_to_file_button(ui: &mut egui::Ui, state: &mut AppState) {
    use crate::ui::commands::{self, Action};

    let Some(command) = commands::of(state, Action::GoToFile) else {
        return;
    };
    let text = tr!("{icon} Find", icon = ph::MAGNIFYING_GLASS);
    let button = ui.add_enabled(command.enabled.is_ok(), egui::Button::new(text));
    let button = crate::ui::accessible_name::named(button, &command.label);
    if commands::hints(button, &command).clicked() {
        commands::run(state, ui.ctx(), &command);
    }
}

/// Dock the preview pane in the workspace on screen.
pub(super) fn preview_pane_button(ui: &mut egui::Ui, state: &mut AppState) {
    let eye = crate::ui::accessible_name::named(ui.button(ph::EYE), tr!("Show the preview pane"));
    if eye
        .on_hover_text(tr!("Show the preview pane for the selected entry"))
        .clicked()
    {
        let ws = state.active_workspace;
        state
            .workspace_docks
            .reveal(ws, crate::ui::panels::registry::ids::FILE_PREVIEW);
    }
}

/// Hand the filter on to the search that reaches archives nobody has opened.
pub(super) fn escalate_button(ui: &mut egui::Ui, state: &mut AppState, filter: &str) {
    if ui
        .small_button(tr!(
            "{icon} Search every archive",
            icon = ph::MAGNIFYING_GLASS
        ))
        .on_hover_text(tr!(
            "Look for {explorer} through the whole mount, nested archives included",
            explorer = explorer::escalated_glob(filter)
        ))
        .clicked()
    {
        let hierarchy = ui_state(state);
        hierarchy.filter = explorer::escalated_glob(filter);
        hierarchy.deep = true;
        state.find.deep.clear();
    }
}

/// Favourites to open, recent projects to open, and recent files to open or pin.
pub(super) fn places_menu(ui: &mut egui::Ui, state: &mut AppState) {
    ui.menu_button(tr!("{icon} Places", icon = ph::STAR), |ui| {
        let favourites = state.prefs.explorer.favourites.clone();
        ui.label(
            egui::RichText::new(tr!("Favourites"))
                .small()
                .color(theme::TEXT_SECONDARY),
        );
        if favourites.is_empty() {
            ui.label(
                egui::RichText::new(tr!("Right-click a row ▸ Add to favourites"))
                    .small()
                    .color(theme::TEXT_DISABLED),
            );
        }
        let last = favourites.len().saturating_sub(1);
        for (index, place) in favourites.into_iter().enumerate() {
            ui.horizontal(|ui| {
                if ui
                    .button(place.label())
                    .on_hover_text(format!("{}\n{}", place.source, place.inner))
                    .clicked()
                {
                    state.open_place(place.clone());
                    ui.close_kind(egui::UiKind::Menu);
                }
                if ui
                    .add_enabled(index > 0, egui::Button::new(ph::ARROW_UP).small())
                    .clicked()
                {
                    state.move_favourite(index, index - 1);
                }
                if ui
                    .add_enabled(index < last, egui::Button::new(ph::ARROW_DOWN).small())
                    .clicked()
                {
                    state.move_favourite(index, index + 1);
                }
                if ui
                    .small_button(ph::X)
                    .on_hover_text(tr!("Remove from favourites"))
                    .clicked()
                {
                    state.toggle_favourite(place.clone());
                }
            });
        }

        let projects = state.prefs.recent_projects.clone();
        if !projects.is_empty() {
            ui.separator();
            ui.label(
                egui::RichText::new(tr!("Recent projects"))
                    .small()
                    .color(theme::TEXT_SECONDARY),
            );
        }
        for path in projects {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            if ui
                .button(name)
                .on_hover_text(path.display().to_string())
                .clicked()
            {
                // ⚠ As every other door: it asks where when a project is open, and a project that is gone shows the start page.
                state.open_project_asking(path);
                ui.close_kind(egui::UiKind::Menu);
            }
        }

        let recent: Vec<_> = (state.prefs.recent_files.iter())
            .filter(|r| r.exists())
            .cloned()
            .collect();
        if !recent.is_empty() {
            ui.separator();
            ui.label(
                egui::RichText::new(tr!("Recent files"))
                    .small()
                    .color(theme::TEXT_SECONDARY),
            );
        }
        for file in recent {
            let place = explorer::Place {
                source: file.source.clone(),
                inner: file.inner.clone(),
            };
            ui.horizontal(|ui| {
                if ui
                    .button(place.label())
                    .on_hover_text(file.location())
                    .clicked()
                {
                    state.open_place(place.clone());
                    ui.close_kind(egui::UiKind::Menu);
                }
                let pinned = state.prefs.explorer.is_favourite(&place);
                if ui
                    .add_enabled(!pinned, egui::Button::new(ph::PUSH_PIN).small())
                    .on_hover_text(tr!("Pin to favourites"))
                    .on_disabled_hover_text(tr!("Already a favourite"))
                    .clicked()
                {
                    state.toggle_favourite(place);
                }
            });
        }
    })
    .response
    .on_hover_text(tr!("Favourites, recent projects and recent files"));
}

pub(super) fn breadcrumbs(ui: &mut egui::Ui, state: &mut AppState) {
    let trail = state.breadcrumb_trail();
    let mut go: Option<Location> = None;
    ui.horizontal_wrapped(|ui| {
        history_buttons(ui, state);
        ui.spacing_mut().item_spacing.x = 3.0;
        let last = trail.len().saturating_sub(1);
        for (index, crumb) in trail.iter().enumerate() {
            if index > 0 {
                ui.label(egui::RichText::new("›").small().color(theme::TEXT_DISABLED));
            }
            let color = if index == last {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_SECONDARY
            };
            let text = egui::RichText::new(&crumb.label).small().color(color);
            if ui
                .add(egui::Label::new(text).sense(egui::Sense::click()))
                .on_hover_text(tr!("Go here"))
                .clicked()
            {
                go = Some(crumb.to);
            }
        }
    });
    if let Some(to) = go {
        state.navigate_to(to);
    }
}
