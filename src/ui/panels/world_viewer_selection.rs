//! The Selection section of the World screen for a panel with sections of its own: the one
//! section `world_viewer_plain` draws, and what it asked for done once that panel holds nothing
//! of the session.

use or_world::gizmo::Mode;

use super::world_viewer_change::Typed;
use super::world_viewer_plain::{looking_at, selection, selection_alone, Asked, ViewKeys};
use crate::state::workbench::NoWorldEdit;
use crate::state::world_session::Picking;
use crate::state::AppState;
use crate::ui::theme;

/// The pose being typed for what is selected, kept between frames by a panel with sections of its own.
#[derive(Default)]
pub struct SelectionTyped {
    pub(super) typed: Option<Typed>,
}

impl crate::ui::panel_state::PanelState for SelectionTyped {
    const KEY: &'static str = "world-selection-held";
}

/// What changes what is picked in a world whose edits the documents of its maps hold.
pub(super) struct Edits<'a> {
    /// Why nothing can be changed, where nothing can.
    pub refused: Option<&'a NoWorldEdit>,
    pub typed: &'a mut Option<Typed>,
    pub tool: Mode,
    /// The keys the panel's hints say the view's commands are on.
    pub keys: &'a ViewKeys,
}

/// What the Selection section asked for in a panel with sections of its own, which [`selection_done`] does once that panel holds nothing of the session.
pub(super) struct SelectionAsked {
    asked: Option<Asked>,
    /// The button that opens what is picked in the Map screen was pressed.
    open: bool,
}

/// The Selection section for a panel with sections of its own: what `picking` holds with its buttons, and where `opens`, the button that opens it in the Map screen.
pub(super) fn selection_drawn(
    ui: &mut egui::Ui,
    picking: &Picking,
    opens: bool,
    edits: Option<Edits<'_>>,
) -> SelectionAsked {
    let asked = match edits {
        Some(edits) => {
            let no_delete = crate::i18n::tr(crate::state::GTA6_WORLD_NO_DELETE);
            let (refused, tool) = (Some(edits.refused), edits.tool);
            let (typed, keys) = (edits.typed, edits.keys);
            let asked = selection(ui, picking, refused, typed, tool, keys, Some(no_delete));
            if picking.picked().is_some() {
                // What saving means, said where the change is made.
                ui.label(
                    egui::RichText::new(tr!("A change made here is a step of its map's document, opened behind this screen, which Undo takes back. Saving that document into a copy of its archive writes a patched copy where the changed body fits its place, else a rebuilt archive, which the game refuses because only its maker can sign the table; Save As writes the body as a file of its own. The build's own files are never written"))
                        .color(theme::TEXT_SECONDARY),
                );
            }
            asked
        }
        None => selection_alone(ui, picking),
    };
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
    if asked
        .asked
        .as_ref()
        .is_some_and(|asked| super::world_viewer_change::done(state, asked))
    {
        ctx.request_repaint();
        return false;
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
        _ => false,
    }
}
