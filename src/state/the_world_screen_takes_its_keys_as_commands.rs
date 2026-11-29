//! The World screen's keys and fields, through real frames of its view and its panel with no window: a field that holds the
//! keyboard takes its keys, the tools and the copy are commands a person binds again, Delete deletes what is selected, several
//! fields typed before one Enter are one step, and a world opened again with other options keeps its camera.
//!
//! ⚠ The fixture is the one the first edits are held on: the install `or-world-gta5` builds by hand and a scratch project.

use glam::{Vec2, Vec3};
use or_maps::changes::EntityChange;
use or_world::gizmo::Mode;

use super::prefs::Game;
use super::the_map_screen_holds_a_session::save;
use super::the_world_screen_edits_a_project::{
    changes, click, errors, rested, session, undo, world,
};
use super::the_world_screen_has_a_manipulator::{button, frame, key, moved, selected, SIZE};
use super::workbench::{pose_of_picked, TypedPose};
use super::world_session::tests::{answered, seen_at, CHILD_MIDDLE};
use super::{AppState, Prefs};
use crate::ui::commands::{self, Action};
use crate::ui::dock::Workspace;
use crate::ui::panels::registry::ids;
use crate::ui::panels::world_viewer::{draw_side, draw_view};
use crate::ui::shortcuts::{self, ShortcutMods};

/// Where the pointer rests over the view, clear of the panel beside it.
const OVER_THE_VIEW: Vec2 = Vec2::new(40.0, 500.0);
/// What the Add field is known to egui by.
const ADD_FIELD: &str = "world_add_field";

/// One frame of the view with the panel beside it, with `events`.
fn with_the_panel(ctx: &egui::Context, state: &mut AppState, events: Vec<egui::Event>) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(SIZE.x, SIZE.y),
        )),
        events,
        ..Default::default()
    };
    let _ = ctx.run_ui(input, |ui| {
        egui::Panel::right("the_world_panel")
            .exact_size(280.0)
            .show_inside(ui, |ui| draw_side(ui, state, None));
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show_inside(ui, |ui| draw_view(ui, state, None));
    });
}

fn letter(key: egui::Key, text: &str) -> Vec<egui::Event> {
    vec![self::key(key), egui::Event::Text(text.to_owned())]
}

#[test]
fn a_letter_typed_into_the_add_field_is_the_fields_and_flies_the_camera_only_once_no_field_holds_the_keyboard(
) {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _folders) = world(dir.path(), true);
    rested(&mut state);
    let ctx = egui::Context::default();
    with_the_panel(&ctx, &mut state, vec![moved(OVER_THE_VIEW)]);
    ctx.memory_mut(|memory| memory.request_focus(egui::Id::new(ADD_FIELD)));
    with_the_panel(&ctx, &mut state, Vec::new());
    assert!(
        ctx.egui_wants_keyboard_input(),
        "the Add field holds the keys"
    );
    let stood = session(&mut state).camera().position;

    // W goes down and stays down for some frames, with the pointer over the view all the while.
    with_the_panel(&ctx, &mut state, letter(egui::Key::W, "w"));
    with_the_panel(&ctx, &mut state, Vec::new());
    with_the_panel(&ctx, &mut state, Vec::new());
    assert_eq!(state.workbench.maps.world_add.text, "w");
    assert_eq!(
        session(&mut state).camera().position,
        stood,
        "a letter typed into a field flew the camera"
    );

    // The field lets the keyboard go with the key still down: the view takes it, and no letter more is typed.
    ctx.memory_mut(|memory| memory.surrender_focus(egui::Id::new(ADD_FIELD)));
    with_the_panel(&ctx, &mut state, Vec::new());
    with_the_panel(&ctx, &mut state, Vec::new());
    assert_eq!(state.workbench.maps.world_add.text, "w");
    assert_ne!(session(&mut state).camera().position, stood);
}

#[test]
fn a_tool_key_bound_again_chooses_the_tool_and_the_old_key_no_longer_does() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, ctx, _, _folders) = selected(dir.path());
    frame(&ctx, &mut state, vec![moved(OVER_THE_VIEW)]);
    let none = ShortcutMods::none();
    shortcuts::set_binding(&mut state.prefs, Action::WorldToolTurn, none, egui::Key::T)
        .expect("no command holds T");
    frame(&ctx, &mut state, vec![key(egui::Key::Num3)]);
    assert_eq!(state.workbench.maps.world_tool.mode, Mode::Move);
    frame(&ctx, &mut state, vec![key(egui::Key::T)]);
    assert_eq!(state.workbench.maps.world_tool.mode, Mode::Rotate);
    // A tool whose key was left alone is still on it.
    frame(&ctx, &mut state, vec![key(egui::Key::Num4)]);
    assert_eq!(state.workbench.maps.world_tool.mode, Mode::Scale);

    // The key of letting go, bound again, lets go; Escape then keeps the selection.
    shortcuts::set_binding(&mut state.prefs, Action::WorldLetGo, none, egui::Key::G)
        .expect("no command holds G");
    frame(&ctx, &mut state, vec![key(egui::Key::Escape)]);
    assert!(session(&mut state).picking().picked().is_some());
    frame(&ctx, &mut state, vec![key(egui::Key::G)]);
    assert!(session(&mut state).picking().picked().is_none());
    assert_eq!(errors(&state), Vec::<String>::new());
}

#[test]
fn the_copy_is_a_command_on_its_key() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, ctx, _, _folders) = selected(dir.path());
    frame(&ctx, &mut state, vec![moved(OVER_THE_VIEW)]);
    let copy = egui::Event::Key {
        key: egui::Key::D,
        physical_key: Some(egui::Key::D),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    };
    frame(&ctx, &mut state, vec![copy]);
    assert_eq!(errors(&state), Vec::<String>::new());
    assert_eq!(state.workbench.maps.undo.len(), 1, "Ctrl+D copied nothing");
}

#[test]
fn delete_of_the_edit_menu_takes_what_the_world_view_has_selected() {
    let _english = crate::i18n::pin("en");
    let dir = tempfile::tempdir().unwrap();
    let (mut state, ctx, _, _folders) = selected(dir.path());
    // Edit ▸ Delete, with the World view the panel last clicked, is the deletion of what it has selected.
    (state.workspace_docks).reveal(Workspace::World, ids::WORLD_VIEW);
    assert_eq!(
        state.workspace_docks.focused(Workspace::World),
        Some(ids::WORLD_VIEW)
    );
    let delete = commands::of(&state, Action::Delete).expect("a command of the table");
    assert_eq!(delete.enabled, Ok(()));
    commands::run_action(&mut state, &ctx, Action::Delete);
    assert_eq!(errors(&state), Vec::<String>::new());
    assert_eq!(state.workbench.maps.undo.len(), 1);
    assert!(session(&mut state).picking().picked().is_none());
    // With nothing selected it says what to click first.
    let delete = commands::of(&state, Action::Delete).expect("a command of the table");
    assert!(delete.enabled.is_err());
}

#[test]
fn the_key_of_delete_pressed_while_the_view_holds_the_keyboard_deletes_what_is_selected() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _folders) = world(dir.path(), true);
    let ctx = egui::Context::default();
    frame(&ctx, &mut state, Vec::new());
    // A click in the view selects the child and gives the view the keyboard, as a person has it before the key.
    let (across, down) = seen_at(session(&mut state), SIZE.x / SIZE.y, CHILD_MIDDLE);
    let at = Vec2::new(across * SIZE.x, down * SIZE.y);
    frame(&ctx, &mut state, vec![moved(at)]);
    frame(&ctx, &mut state, vec![button(at, true)]);
    frame(&ctx, &mut state, vec![button(at, false)]);
    assert!(answered(session(&mut state)).picked().is_some());
    // ⚠ The window hands a key to no command while a widget holds the keyboard, so nothing but the view reads this one.
    assert!(
        ctx.egui_wants_keyboard_input(),
        "the view took the keyboard"
    );
    frame(&ctx, &mut state, vec![key(egui::Key::Delete)]);
    assert_eq!(errors(&state), Vec::<String>::new());
    assert_eq!(state.workbench.maps.undo.len(), 1, "Delete deleted nothing");
    assert!(session(&mut state).picking().picked().is_none());
    // With nothing selected the key says nothing and changes nothing.
    frame(&ctx, &mut state, vec![key(egui::Key::Delete)]);
    assert_eq!(errors(&state), Vec::<String>::new());
    assert_eq!(state.workbench.maps.undo.len(), 1);
}

#[test]
fn a_place_and_a_scale_typed_before_one_enter_are_one_step_of_undo_that_holds_both() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _folders) = world(dir.path(), true);
    let picked = click(&mut state, CHILD_MIDDLE);
    let stood = pose_of_picked(&picked);
    let to = stood.position + Vec3::new(2.0, -1.0, 0.5);
    state.place_world_selection(TypedPose {
        position: Some(to),
        rotation: None,
        scale: Some((2.0, 3.0)),
    });
    assert_eq!(errors(&state), Vec::<String>::new());
    assert_eq!(state.workbench.maps.undo.len(), 1);
    rested(&mut state);
    let now = answered(session(&mut state));
    let now = pose_of_picked(now.picked().expect("it stays selected"));
    assert!(now.position.distance(to) < 1e-4, "{}", now.position);
    assert_eq!((now.scale_xy, now.scale_z), (2.0, 3.0));

    save(&mut state);
    let written = changes(&state, "m_hd.metadata.src");
    let [kept] = written.changed.as_slice() else {
        panic!("{} entities changed", written.changed.len());
    };
    let moved = |change: &EntityChange| matches!(change, EntityChange::Moved { .. });
    let scaled = |change: &EntityChange| matches!(change, EntityChange::Scaled { .. });
    // ⚠ A place and a scale and nothing else: no turn, which nobody typed.
    assert!(
        kept.changes.len() == 2
            && kept.changes.iter().any(moved)
            && kept.changes.iter().any(scaled),
        "{:?}",
        kept.changes
    );

    // One Undo takes both back.
    undo(&mut state);
    rested(&mut state);
    let back = answered(session(&mut state));
    let back = pose_of_picked(back.picked().expect("it stays selected"));
    assert!(back.position.distance(stood.position) < 1e-4);
    assert_eq!(
        (back.scale_xy, back.scale_z),
        (stood.scale_xy, stood.scale_z)
    );
}

#[test]
fn a_world_opened_again_with_other_options_is_flown_from_where_the_camera_stood() {
    let folders = tempfile::tempdir().expect("a scratch folder");
    let mut state = AppState::from_prefs(Prefs::default());
    let install = folders.path().to_path_buf();
    (state.prefs.game_paths).set(Game::GtaVLegacy, Some(install));
    state.prefs.active_game = Some(Game::GtaVLegacy);
    let first = state.world_session().expect("a session of the folder");
    let started = first.camera();
    let mut flown = started.clone();
    flown.position += Vec3::new(1234.0, -567.0, 89.0);
    (flown.yaw, flown.pitch) = (1.25, -0.5);
    first.set_camera(flown.clone());
    first.set_hour(21.5);

    let kinds = first.option_kinds();
    let level = (
        kinds[0].id,
        or_world::slots::OptionValue::Named("a-pack".into()),
    );
    state.world.choose(Game::GtaVLegacy, vec![level.clone()]);
    let again = state.world_session().expect("the world opened again");
    assert_eq!(again.key().options, vec![level]);
    assert_eq!(state.world.opened, 2, "another session");
    let again = state.world_session().expect("the world opened again");
    let camera = again.camera();
    assert_eq!(
        (camera.position, camera.yaw, camera.pitch),
        (flown.position, flown.yaw, flown.pitch)
    );
    assert_ne!(camera.position, started.position);
    assert_eq!(again.hour(), 21.5);
}

#[test]
fn why_a_world_did_not_open_is_said_in_the_language_in_use_with_what_its_reader_named() {
    use or_world::contract::WorldError;

    use super::world_session::Standing;
    let folders = tempfile::tempdir().expect("a scratch folder");
    let mut state = AppState::from_prefs(Prefs::default());
    (state.prefs.game_paths).set(Game::GtaVLegacy, Some(folders.path().to_path_buf()));
    state.prefs.active_game = Some(Game::GtaVLegacy);
    // A folder that is no install does not open.
    let started = std::time::Instant::now();
    let said_in = |state: &mut AppState, language: &str| {
        let _pinned = crate::i18n::pin(language);
        let session = state.world_session().expect("the session is held");
        session.poll();
        match session.standing() {
            Standing::Failed(why) => Some(why),
            _ => None,
        }
    };
    let english = loop {
        if let Some(why) = said_in(&mut state, "en") {
            break why;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "an empty folder was still opening"
        );
        std::thread::sleep(std::time::Duration::from_millis(15));
    };
    let french = said_in(&mut state, "fr").expect("it stays failed");

    // The sentence is one the core states for a kind of failure, and what follows it names the file in the reader's own words.
    let io = std::io::Error::other("");
    let (what, why) = (String::new(), String::new());
    let kinds = [
        WorldError::Io { what, source: io },
        WorldError::Unread {
            what: String::new(),
            why,
        },
        WorldError::Lacks(""),
        WorldError::NotItsGame(""),
        WorldError::Cancelled,
    ];
    let sentence = (kinds.iter().map(WorldError::sentence))
        .find(|sentence| english.starts_with(sentence.key()))
        .unwrap_or_else(|| panic!("no sentence of the core begins `{english}`"));
    let in_french = {
        let _pinned = crate::i18n::pin("fr");
        crate::i18n::tr(sentence.key()).to_string()
    };
    assert_ne!(in_french, sentence.key(), "the French catalog holds it");
    assert!(french.starts_with(&in_french), "{french}");
    let named = english.strip_prefix(sentence.key()).expect("it begins so");
    assert!(named.starts_with(" (") && named.len() > 3, "{english}");
    assert_eq!(french.strip_prefix(in_french.as_str()), Some(named));
}
