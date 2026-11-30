//! The keys of GTA VI's World view, through real frames of the view with no window: a field that holds the keyboard takes its
//! keys, and letting go is the command of the World place, on the key a person bound it to. Delete's key is held by `whole`.
//!
//! ⚠ The view flies the viewer of the process, and the selection is the session's: the session here is a shell over a viewer of
//! this test's own, of the same install, so the view keeps it.

use glam::{Vec2, Vec3};

use super::Viewer;
use crate::state::prefs::Game;
use crate::state::the_world_screen_has_a_manipulator::{key, moved, SIZE};
use crate::state::AppState;
use crate::ui::panels::world_viewer::draw_view;

/// Where the pointer rests over the view, clear of the panel beside it.
pub(super) const OVER_THE_VIEW: Vec2 = Vec2::new(40.0, 500.0);
/// What the field beside the view is known to egui by.
const FIELD: &str = "a_field_beside_the_gta_vi_view";

/// One frame of GTA VI's view with a panel beside it that holds a field of text, with `events`.
pub(super) fn frame(
    ctx: &egui::Context,
    state: &mut AppState,
    text: &mut String,
    events: Vec<egui::Event>,
) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(SIZE.x, SIZE.y),
        )),
        events,
        ..Default::default()
    };
    let _ = ctx.run_ui(input, |ui| {
        egui::Panel::right("a_panel_beside_the_gta_vi_view")
            .exact_size(280.0)
            .show_inside(ui, |ui| {
                ui.add(egui::TextEdit::singleline(text).id(egui::Id::new(FIELD)));
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show_inside(ui, |ui| draw_view(ui, state, None));
    });
}

/// An app whose World screen shows the GTA VI build at `install`, an empty folder.
pub(super) fn showing(install: &std::path::Path) -> AppState {
    let mut state = AppState::new();
    (state.prefs.game_paths).set(Game::GtaVI, Some(install.to_path_buf()));
    state.prefs.active_game = Some(Game::GtaVI);
    assert!(
        !crate::ui::panels::world_viewer::fed(&state),
        "GTA VI's own view"
    );
    state
}

/// Puts the viewer of the process back at rest when the test that drew GTA VI's view ends.
// ⚠ The view opens that viewer on the test's folder, and the index it began stays a running job of the whole process until a frame polls it: every test that counts the jobs would list it. Held after the serial lock, so it goes first.
pub(super) struct AtRest;

impl Drop for AtRest {
    fn drop(&mut self) {
        *super::viewer() = Viewer::default();
    }
}

fn flown() -> Vec3 {
    super::viewer().camera.position
}

#[test]
fn a_letter_typed_into_a_field_beside_gta_vis_view_is_the_fields_and_flies_the_camera_only_once_no_field_holds_the_keyboard(
) {
    let _serial = crate::ui::theme::serial();
    let _rest = AtRest;
    let dir = tempfile::tempdir().expect("a scratch folder");
    let mut state = showing(dir.path());
    let (ctx, mut text) = (egui::Context::default(), String::new());
    frame(&ctx, &mut state, &mut text, vec![moved(OVER_THE_VIEW)]);
    ctx.memory_mut(|memory| memory.request_focus(egui::Id::new(FIELD)));
    frame(&ctx, &mut state, &mut text, Vec::new());
    assert!(ctx.egui_wants_keyboard_input(), "the field holds the keys");
    let stood = flown();

    // W goes down and stays down for some frames, with the pointer over the view all the while.
    let w = vec![key(egui::Key::W), egui::Event::Text("w".to_owned())];
    frame(&ctx, &mut state, &mut text, w);
    frame(&ctx, &mut state, &mut text, Vec::new());
    frame(&ctx, &mut state, &mut text, Vec::new());
    assert_eq!(text, "w");
    assert_eq!(
        flown(),
        stood,
        "a letter typed into a field flew the camera"
    );

    // The field lets the keyboard go with the key still down: the view takes it, and no letter more is typed.
    ctx.memory_mut(|memory| memory.surrender_focus(egui::Id::new(FIELD)));
    frame(&ctx, &mut state, &mut text, Vec::new());
    frame(&ctx, &mut state, &mut text, Vec::new());
    assert_eq!(text, "w");
    assert_ne!(flown(), stood);
}
