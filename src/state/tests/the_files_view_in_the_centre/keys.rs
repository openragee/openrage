//! The Files view from the keyboard.

use super::*;

/// F2 as winit hands it over, run through the registry as the key dispatcher runs a press.
fn f2(ctx: &egui::Context, state: &mut AppState) {
    use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
    let pressed = crate::ui::shortcuts::action_for_press(
        &Key::Named(NamedKey::F2),
        PhysicalKey::Code(KeyCode::F2),
        ModifiersState::empty(),
        false,
        &state.prefs,
    )
    .expect("F2 is bound");
    crate::ui::commands::run_action(state, ctx, pressed);
    frame(ctx, state, Vec::new());
}

#[test]
fn f2_renames_in_place_and_a_taken_name_is_refused_with_both_files_left_as_they_were() {
    let (mut state, doc) = browsing();
    let ctx = egui::Context::default();
    settled(&ctx, &mut state);
    key(&ctx, &mut state, egui::Key::End);
    f2(&ctx, &mut state);
    let notes = node(&state, doc, "notes.txt");
    assert!(
        ui_state(&mut state).is_renaming_in_centre(doc, notes),
        "F2 edits the name where the row is"
    );
    frame(&ctx, &mut state, Vec::new());
    frame(
        &ctx,
        &mut state,
        vec![egui::Event::Text("readme.txt".into())],
    );
    key(&ctx, &mut state, egui::Key::Enter);
    assert_eq!(name_of(&state, doc, notes), "readme.txt");

    f2(&ctx, &mut state);
    frame(&ctx, &mut state, Vec::new());
    frame(&ctx, &mut state, vec![egui::Event::Text("big.bin".into())]);
    key(&ctx, &mut state, egui::Key::Enter);
    assert_eq!(
        name_of(&state, doc, notes),
        "readme.txt",
        "the taken name is refused"
    );
    assert!(node(&state, doc, "big.bin") != notes);
    assert!(
        ui_state(&mut state).is_renaming_in_centre(doc, notes),
        "the editor stays open on the refused name"
    );
}

/// A press of a named key as the editor's window handles it: a command bound to the key runs
/// and takes it, else it reaches the panels. What the press ran.
fn pressed(
    ctx: &egui::Context,
    state: &mut AppState,
    (named, code, egui_key): (
        winit::keyboard::NamedKey,
        winit::keyboard::KeyCode,
        egui::Key,
    ),
) -> Option<crate::ui::commands::Action> {
    use winit::keyboard::{Key, ModifiersState, PhysicalKey};
    let ran = crate::ui::shortcuts::action_for_press(
        &Key::Named(named),
        PhysicalKey::Code(code),
        ModifiersState::empty(),
        false,
        &state.prefs,
    );
    match ran {
        Some(action) => {
            crate::ui::commands::run_action(state, ctx, action);
            frame(ctx, state, Vec::new());
        }
        None => key(ctx, state, egui_key),
    }
    ran
}

fn delete_key() -> (
    winit::keyboard::NamedKey,
    winit::keyboard::KeyCode,
    egui::Key,
) {
    use winit::keyboard::{KeyCode, NamedKey};
    (NamedKey::Delete, KeyCode::Delete, egui::Key::Delete)
}

#[test]
fn delete_asks_before_anything_goes() {
    let (mut state, doc) = browsing();
    let ctx = egui::Context::default();
    settled(&ctx, &mut state);
    key(&ctx, &mut state, egui::Key::End);
    pressed(&ctx, &mut state, delete_key());
    let asked = state.prompts.delete.clone().expect("Delete asks first");
    assert_eq!(asked.name, "notes.txt");
    assert_eq!(
        listed(&state, doc).len(),
        4,
        "nothing went before the answer"
    );
}

#[test]
fn the_files_view_deletes_on_the_key_the_user_bound_to_delete_and_no_other() {
    use crate::ui::commands::Action;
    use crate::ui::shortcuts::{force_set_binding, ShortcutMods};
    use winit::keyboard::{KeyCode, NamedKey};

    let (mut state, doc) = browsing();
    let ctx = egui::Context::default();
    settled(&ctx, &mut state);
    key(&ctx, &mut state, egui::Key::End);

    // Delete moves to F8: the key it left runs nothing, and the Files view leaves the file be.
    force_set_binding(
        &mut state.prefs,
        Action::Delete,
        ShortcutMods::none(),
        egui::Key::F8,
    );
    assert_eq!(pressed(&ctx, &mut state, delete_key()), None);
    assert!(
        state.prompts.delete.is_none(),
        "the Files view asked to delete on Delete, which is bound to something else"
    );
    assert_eq!(listed(&state, doc).len(), 4);
    let f8 = (NamedKey::F8, KeyCode::F8, egui::Key::F8);
    assert_eq!(pressed(&ctx, &mut state, f8), Some(Action::Delete));
    assert_eq!(
        state
            .prompts
            .delete
            .as_ref()
            .map(|asked| asked.name.as_str()),
        Some("notes.txt"),
        "the key Delete was bound to asks to delete"
    );
    state.prompts.delete = None;
    frame(&ctx, &mut state, Vec::new());

    // And Delete bound to another command runs that command, not a delete.
    force_set_binding(
        &mut state.prefs,
        Action::ShowGrid,
        ShortcutMods::none(),
        egui::Key::Delete,
    );
    let grid = state.prefs.viewport.show_grid;
    assert_eq!(
        pressed(&ctx, &mut state, delete_key()),
        Some(Action::ShowGrid)
    );
    assert_ne!(state.prefs.viewport.show_grid, grid);
    assert!(state.prompts.delete.is_none());
    assert_eq!(listed(&state, doc).len(), 4);
}
