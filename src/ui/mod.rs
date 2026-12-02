pub mod accessible_name;
pub mod branding;
pub mod commands;
pub mod dock;
pub mod dock_commands;
pub mod dock_layout;
pub mod focus_ring;
pub mod guide_links;
pub mod icons;
pub mod os_drop;
pub mod panel_registry;
pub mod panel_state;
pub mod panels;
pub mod root;
pub mod shortcuts;
pub mod task_screens;
#[cfg(test)]
pub(crate) mod tests;
pub mod theme;
pub mod timeline;
pub mod virtual_rows;

use crate::render::RenderBridge;
use crate::state::AppState;

pub use dock::Workspace;

/// Whom the popup open now belongs to, as its contents say while they draw.
#[derive(Clone, Copy)]
enum Owner {
    /// A bar's menu, which no document owns.
    Shell,
    Document(crate::state::DocumentId),
}

const OWNER: &str = "the_owner_of_the_open_popup";

fn note_owner(ctx: &egui::Context, owner: Owner) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(OWNER), owner));
}

/// Called from the contents of a menu of the shell's own bars: a change of document leaves it open.
pub fn popup_of_the_shell(ctx: &egui::Context) {
    note_owner(ctx, Owner::Shell);
}

/// How wide a menu may be in English: egui's own.
const ENGLISH_MENU_WIDTH: f32 = 150.0;

/// A menu is as wide as its widest row, up to a limit: the rows of any other language than English are longer than the English ones.
fn room_for_the_words_of_the_language(ctx: &egui::Context) {
    let wanted = if crate::i18n::active().is_english() {
        ENGLISH_MENU_WIDTH
    } else {
        ENGLISH_MENU_WIDTH * 1.5
    };
    if ctx.global_style().spacing.menu_width != wanted {
        ctx.global_style_mut(|style| style.spacing.menu_width = wanted);
    }
}

/// Called from the contents of a menu acting on `doc`: a change of document closes it only when `doc` is the one left.
pub fn popup_of_a_document(ctx: &egui::Context, doc: crate::state::DocumentId) {
    note_owner(ctx, Owner::Document(doc));
}

/// Closes a list or a menu open over a document that is no longer the active one: it was opened for that document's controls.
///
/// ⚠ A popup whose contents named their owner stays open unless the owner is the document left; every
/// other one is a list in a document's panel, which acts on the active document it was drawn for.
fn close_lists_over_another_document(ctx: &egui::Context, state: &AppState) {
    let seen = egui::Id::new("the_document_under_the_open_lists");
    let before = ctx.data(|d| d.get_temp::<Option<crate::state::DocumentId>>(seen));
    // Noted again by the contents of the popup, if it is still open, as the frame draws.
    let owner = ctx.data_mut(|d| {
        let owner = d.get_temp::<Owner>(egui::Id::new(OWNER));
        d.remove::<Owner>(egui::Id::new(OWNER));
        owner
    });
    if let Some(left) = before.filter(|before| *before != state.active_document) {
        let kept = match owner {
            Some(Owner::Shell) => true,
            Some(Owner::Document(doc)) => Some(doc) != left,
            None => false,
        };
        if !kept {
            egui::Popup::close_all(ctx);
        }
    }
    ctx.data_mut(|d| d.insert_temp(seen, state.active_document));
}

pub fn draw(ctx: &egui::Context, state: &mut AppState, bridge: Option<&mut RenderBridge>) {
    room_for_the_words_of_the_language(ctx);
    close_lists_over_another_document(ctx, state);
    panels::text_editor::new_frame(state);
    // Order is layout: each panel takes its edge from what the ones above it
    // left, and the dock fills the rest.
    root::with_root_ui(ctx, |ui| {
        panels::menu::draw(ui, state);
        panels::status_bar::draw(ui, state);
        // ⚠ After the bars so the rail stands between them, and before the tabs so they start at its right.
        panels::rail::draw(ui, state);
        panels::document_tabs::draw(ui, state);
        dock::draw(ui, state, bridge);
    });
    os_drop::draw(ctx, state);
    if ctx.input(|i| !i.pointer.any_down()) && ctx.memory(|m| m.focused().is_none()) {
        state.seal_edits();
    }
    dock_layout::tick(state);
    panels::about::draw_about_modal(ctx, state);
    panels::command_palette::draw(ctx, state);
    panels::text_editor::find_panel::draw(ctx, state);
    panels::overlay_copy::draw(ctx, state);
    panels::edit_mode::draw_refused_write(ctx, state);
    panels::save_destination::draw(ctx, state);
    panels::file_prompts::draw(ctx, state);
    panels::gta6_save_question::draw(ctx, state);
    panels::project::draw_questions(ctx, state);
    panels::new_project::draw(ctx, state);
    panels::guide::draw(ctx, state);
    panels::tour::draw(ctx, state);
}
