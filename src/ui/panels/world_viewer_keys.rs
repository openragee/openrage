//! The keys of a World view, whichever world it draws: when the view reads them, the keys that fly, and the commands run from it.
//!
//! ⚠ A field that holds the keyboard takes its keys: the view reads one only while it holds the keyboard itself, or the pointer is
//! over it and nothing else does. The tools, the copy and letting go are the commands of the World place, on the keys a person
//! bound them to; Undo, Redo and Delete are the app's, run here because the window leaves them to whatever holds the keyboard.

use or_renderer::FlyCamera;

use crate::state::AppState;
use crate::ui::commands::{self, Action};

/// Whether the view `response` is of reads the keys this frame.
pub(super) fn holds_keys(ui: &egui::Ui, response: &egui::Response) -> bool {
    response.has_focus() || (response.hovered() && !ui.ctx().egui_wants_keyboard_input())
}

/// The Undo, the Redo or the Delete pressed this frame, by the keys a person bound to them.
pub(super) fn edit_key(ui: &egui::Ui, prefs: &crate::state::Prefs) -> Option<Action> {
    ui.input(|i| {
        i.events.iter().find_map(|event| {
            let press = crate::ui::shortcuts::press_of_event(event)?;
            crate::ui::shortcuts::action_for(press.mods, press.typed, prefs)
                .filter(|action| matches!(action, Action::Undo | Action::Redo | Action::Delete))
        })
    })
}

/// The command of the World view a key pressed this frame is bound to.
pub(super) fn world_command(ui: &egui::Ui, prefs: &crate::state::Prefs) -> Option<Action> {
    ui.input(|i| {
        (i.events.iter()).find_map(|event| {
            crate::ui::shortcuts::action_for_event(commands::Place::World, event, prefs)
        })
    })
}

/// Fly `camera` by the keys held, for a view that holds the keys; whether it moved.
pub(super) fn fly(ui: &egui::Ui, response: &egui::Response, camera: &mut FlyCamera) -> bool {
    // ⚠ The arrows are the camera's: without the lock egui moves the keyboard to the widget beside the view.
    crate::ui::focus_ring::reads_typed_text(ui.ctx(), response.id);
    let (along, across, up, fast) = super::world_viewer::keys(ui);
    // A letter held with the key of a command is that command's, not a step of the camera.
    let commanding = ui.input(|i| i.modifiers.command);
    if commanding || (along, across, up) == (0.0, 0.0, 0.0) {
        return false;
    }
    let dt = ui.input(|i| i.stable_dt).min(0.1);
    camera.fly(along, across, up, fast, dt);
    true
}

/// Run what the keys of a view asked: `keyed`, the app's Undo, Redo or Delete, where the view is `focused`, and `pressed`, the view's own command.
pub(super) fn run(
    ui: &egui::Ui,
    state: &mut AppState,
    focused: bool,
    keyed: Option<Action>,
    pressed: Option<Action>,
) {
    match (focused, keyed) {
        // ⚠ What the view has selected, whichever panel the dock counts as the last clicked; with nothing selected it says nothing.
        (true, Some(Action::Delete)) => {
            let held = state.world.peek();
            let picked = held.is_some_and(|held| held.picking().picked().is_some());
            if picked {
                state.delete_world_selection();
            }
        }
        (true, Some(action)) => commands::run_action(state, ui.ctx(), action),
        _ => {}
    }
    // ⚠ A key of the view with nothing to act on says nothing: Escape with nothing selected is no fault to tell a person of.
    if let Some(action) = pressed {
        if commands::of(state, action).is_some_and(|command| command.enabled.is_ok()) {
            commands::run_action(state, ui.ctx(), action);
        }
    }
}
