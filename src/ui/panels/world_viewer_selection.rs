//! The Selection section of the World screen for a panel with sections of its own: the one
//! section `world_viewer_plain` draws, and what it asked for done once that panel holds nothing
//! of the session.

use super::world_viewer_plain::{looking_at, selection_alone, Asked};
use crate::state::world_session::Picking;
use crate::state::AppState;

/// What the Selection section asked for in a panel with sections of its own, which [`selection_done`] does once that panel holds nothing of the session.
pub(super) struct SelectionAsked {
    asked: Option<Asked>,
    /// The button that opens what is picked in the Map screen was pressed.
    open: bool,
}

/// The Selection section for a panel with sections of its own: what `picking` holds with its buttons, and where `opens`, the button that opens it in the Map screen.
pub(super) fn selection_drawn(ui: &mut egui::Ui, picking: &Picking, opens: bool) -> SelectionAsked {
    let asked = selection_alone(ui, picking);
    let open = opens
        && picking.picked().is_some()
        && ui
            .button(tr!("Open in the Map screen"))
            .on_hover_text(tr!(
                "Opens its map in the Map screen, with it selected there"
            ))
            .clicked();
    SelectionAsked { asked, open }
}

/// Do what [`selection_drawn`] was asked of what `picking` holds: a copy, its map opened in the Map screen, or the camera moved to look at it; whether the camera was moved.
pub(super) fn selection_done(
    ctx: &egui::Context,
    state: &mut AppState,
    picking: &Picking,
    asked: SelectionAsked,
) -> bool {
    if asked.open {
        state.open_world_selection_on_the_map();
    }
    match asked.asked {
        Some(Asked::Copy(text, told)) => {
            ctx.copy_text(text);
            state.show_toast(told);
            false
        }
        Some(Asked::Look) => {
            let (Some(session), Some(picked)) = (state.world_session(), picking.picked()) else {
                return false;
            };
            session.set_camera(looking_at(&session.camera(), picked));
            true
        }
        // ⚠ The section was drawn with no edit store: it asks for no change of what is picked.
        _ => false,
    }
}
