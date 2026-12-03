//! The World screen's first edits: an object of a GTA V install selected by a click is moved and deleted in the open project, each
//! as one step of Undo, drawn by the next selection with nothing written, and written when the project is saved.
//!
//! ⚠ Built with no window and no game: the install is the one `or-world-gta5` builds by hand for the conformance kit, and the
//! project is made from the Maps template in a scratch folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::Vec3;
use or_maps::changes::{source_changes, EntityChange, SourceChanges};

use super::the_map_screen_holds_a_session::{said, save, sources};
use super::the_wardrobe_workspace::bare;
use crate::state::front_door::{NewProject, Template};
use crate::state::workbench::pose_of_picked;
use crate::state::world_session::tests::{
    answered, at_rest, over_the_child, seen_at, Device, CHILD_MIDDLE,
};
use crate::state::world_session::{ray_through, Picking, Selection, WorldSession};
use crate::state::Workspace;
use crate::state::{AppState, ToastType};
use crate::ui::commands::{self, Action};
use or_world::pick::Picked;

const ASPECT: f32 = 4.0 / 3.0;

/// The app with the hand-built install's world open and at rest over the first child, on the World screen; with a project of one empty maps content where `with_project`.
pub(in crate::state) fn world(
    dir: &Path,
    with_project: bool,
) -> (AppState, [tempfile::TempDir; 2]) {
    let project = with_project.then(|| {
        let mut draft = NewProject::new(Template::Maps, dir.to_path_buf());
        draft.set_name("city".into());
        draft.create().expect("the template makes a project").file
    });
    world_over(project)
}

/// [`world`], over the project at `project` where one is given.
pub(in crate::state) fn world_over(project: Option<PathBuf>) -> (AppState, [tempfile::TempDir; 2]) {
    let (session, key, folders) = over_the_child();
    let mut state = bare();
    if let Some(project) = project {
        state.load_project_from(project);
    }
    (state.prefs.game_paths).set(key.game, Some(key.install.clone()));
    state.prefs.active_game = Some(key.game);
    state.world.hold(Box::new(session));
    state.active_workspace = Workspace::World;
    (state, folders)
}

pub(in crate::state) fn session(state: &mut AppState) -> &mut dyn WorldSession {
    state.world.session().expect("the session is held")
}

/// The session at rest with its camera where it stands, and what it then hands a frame.
pub(in crate::state) fn rested(state: &mut AppState) -> Arc<Selection> {
    let eye = session(state).camera().position;
    at_rest(session(state), eye, &mut Device::default())
}

/// Click what the view shows at `point` of the world, and what the session answers.
pub(in crate::state) fn click(state: &mut AppState, point: Vec3) -> Arc<Picked> {
    rested(state);
    let session = session(state);
    let (across, down) = seen_at(session, ASPECT, point);
    let ray = ray_through(&session.camera(), ASPECT, across, down).expect("a view");
    session.click(ray);
    match answered(session) {
        Picking::Picked(picked) => picked,
        other => panic!("nothing was picked at {point}: {other:?}"),
    }
}

/// Where each instance of `selection` stands.
pub(in crate::state) fn places(selection: &Selection) -> Vec<Vec3> {
    let instances = &selection.instances;
    (0..instances.len())
        .filter_map(|at| instances.position(at))
        .collect()
}

pub(in crate::state) fn stands_at(selection: &Selection, at: Vec3) -> bool {
    places(selection)
        .iter()
        .any(|place| place.distance(at) < 1e-3)
}

pub(in crate::state) fn errors(state: &AppState) -> Vec<String> {
    said(state, ToastType::Error)
}

/// The folder of the project's maps content.
pub(in crate::state) fn pack(state: &AppState) -> PathBuf {
    let project = state.project_path.as_ref().expect("a project is open");
    let stated = or_maps::store::Project::of(project, state.project_carried.container.clone());
    stated
        .expect("a maps content")
        .folder()
        .expect("its folder")
}

/// What the source `name` of the pack changed of the game's file it was made of.
pub(in crate::state) fn changes(state: &AppState, name: &str) -> or_maps::changes::MapChanges {
    match source_changes(&pack(state).join(name)).expect("the source compares") {
        SourceChanges::Map(changes) => changes,
        SourceChanges::Types(_) => panic!("{name} is a map file"),
    }
}

pub(in crate::state) fn undo(state: &mut AppState) {
    commands::run_action(state, &egui::Context::default(), Action::Undo);
}

#[test]
fn a_turn_typed_again_and_again_is_drawn_as_typed_and_written_as_a_turn_alone() {
    let _english = crate::i18n::pin("en");
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _folders) = world(dir.path(), true);
    let picked = click(&mut state, CHILD_MIDDLE);
    let stood = pose_of_picked(&picked);
    // ⚠ Many turns: a scale read back from a turned matrix is one only for some of them.
    let turns: Vec<glam::Quat> = (1..=16)
        .map(|step| {
            let by = step as f32;
            glam::Quat::from_euler(glam::EulerRot::ZYX, by * 0.37, by * 0.11, by * -0.05)
        })
        .collect();
    for &turn in &turns {
        // The pose a frame reads back from what is drawn, as the panel's fields make one.
        let now = answered(session(&mut state));
        let now = now.picked().expect("the child stays picked");
        state.turn_world_selection(pose_of_picked(now).position, turn);
        assert_eq!(errors(&state), Vec::<String>::new());
        rested(&mut state);
        let drawn = answered(session(&mut state));
        let drawn = drawn.picked().expect("the child stays picked").rotation;
        assert!(drawn.dot(turn).abs() > 1.0 - 1e-6, "{drawn} is not {turn}");
    }
    save(&mut state);
    let written = changes(&state, "m_hd.metadata.src");
    let [kept] = written.changed.as_slice() else {
        panic!("{} entities changed", written.changed.len());
    };
    let [EntityChange::Turned { from, to }] = kept.changes.as_slice() else {
        panic!("a turn alone was typed: {:?}", kept.changes);
    };
    assert!(glam::Quat::from_array(*from).dot(stood.rotation).abs() > 1.0 - 1e-6);
    assert!(glam::Quat::from_array(*to).dot(turns[15]).abs() > 1.0 - 1e-6);
}

#[test]
fn a_selection_the_map_changed_under_is_refused_with_its_sentence_and_changes_nothing() {
    let _english = crate::i18n::pin("en");
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _folders) = world(dir.path(), true);
    // The first child is deleted, and Undo puts it back: the map is a source the session holds.
    click(&mut state, CHILD_MIDDLE);
    state.delete_world_selection();
    undo(&mut state);
    let picked = click(&mut state, CHILD_MIDDLE);
    assert_eq!(picked.name.place, 0);
    // Redo takes it out again under the selection, which no poll has let go yet: the entity at its place is another.
    commands::run_action(&mut state, &egui::Context::default(), Action::Redo);
    let (steps, held) = (state.workbench.maps.undo.len(), sources(&pack(&state)));
    state.move_world_selection(picked.position + Vec3::new(0.0, 0.0, 10.0));
    assert_eq!(
        errors(&state),
        ["m_hd.ymap changed since this object was selected, so nothing was changed: click the object again"]
    );
    assert_eq!(state.workbench.maps.undo.len(), steps);
    assert_eq!(sources(&pack(&state)), held);
    let after = rested(&mut state);
    assert!(
        !places(&after).iter().any(|place| place.z == 10.0),
        "{:?}",
        places(&after)
    );
    // The selection is let go once the session has seen the map change.
    assert_eq!(answered(session(&mut state)), Picking::Nothing);
}

/// One frame of the World view over the whole of a window 800 by 600, with `events` and the modifier keys `held`.
fn frame(
    ctx: &egui::Context,
    state: &mut AppState,
    events: Vec<egui::Event>,
    held: egui::Modifiers,
) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        events,
        modifiers: held,
        ..Default::default()
    };
    let _ = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show_inside(ui, |ui| {
                crate::ui::panels::world_viewer::draw_view(ui, state, None)
            });
    });
}

#[test]
fn undo_pressed_while_the_view_holds_the_keyboard_takes_the_move_back() {
    let _english = crate::i18n::pin("en");
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _folders) = world(dir.path(), true);
    let ctx = egui::Context::default();
    let none = egui::Modifiers::NONE;
    frame(&ctx, &mut state, Vec::new(), none);
    // A click in the view selects the child, and gives the view the keyboard its flying keys need.
    let (across, down) = seen_at(session(&mut state), 800.0 / 600.0, CHILD_MIDDLE);
    let at = egui::pos2(across * 800.0, down * 600.0);
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&ctx, &mut state, vec![egui::Event::PointerMoved(at)], none);
    frame(&ctx, &mut state, vec![button(true)], none);
    frame(&ctx, &mut state, vec![button(false)], none);
    let picked = answered(session(&mut state));
    let stood = picked.picked().expect("the child is picked").position;
    assert!(
        ctx.egui_wants_keyboard_input(),
        "the view took the keyboard"
    );
    let up = stood + Vec3::new(0.0, 0.0, 10.0);
    state.move_world_selection(up);
    assert!(stands_at(&rested(&mut state), up));

    // The window leaves Undo to whatever holds the keyboard, so the view runs it; the key with it flies nowhere.
    let eye = session(&mut state).camera().position;
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    };
    let undo = egui::Modifiers::COMMAND;
    frame(&ctx, &mut state, vec![key(egui::Key::Z, undo)], undo);
    assert_eq!(errors(&state), Vec::<String>::new());
    assert_eq!(
        state.workbench.maps.undo.len(),
        0,
        "the step was taken back"
    );
    assert_eq!(session(&mut state).camera().position, eye);
    assert!(stands_at(&rested(&mut state), stood));
    // Redo, by its key, makes it again.
    let redo = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
    frame(&ctx, &mut state, vec![key(egui::Key::Z, redo)], redo);
    assert_eq!(state.workbench.maps.undo.len(), 1);
    assert!(stands_at(&rested(&mut state), up));
}
