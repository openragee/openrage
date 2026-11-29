//! The World screen's first edits: an object of a GTA V install selected by a click is moved and deleted in the open project, each
//! as one step of Undo, drawn by the next selection with nothing written, and written when the project is saved.
//!
//! ⚠ Built with no window and no game: the install is the one `or-world-gta5` builds by hand for the conformance kit, and the
//! project is made from the Maps template in a scratch folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::Vec3;
use or_maps::changes::{source_changes, EntityChange, SourceChanges};

use super::front_door::{NewProject, Template};
use super::the_map_screen_holds_a_session::{said, save, sources};
use super::the_wardrobe_workspace::bare;
use super::workbench::{pose_of_picked, NoWorldEdit};
use super::world_session::tests::{
    answered, at_rest, over_the_child, seen_at, Device, CHILD_MIDDLE, OVER_THE_CHILD,
};
use super::world_session::{ray_through, Picking, Selection, WorldSession};
use super::{AppState, ToastType};
use crate::hand_built::{CHILD_GUIDS, FAR_EYE};
use crate::ui::commands::{self, Action};
use crate::ui::dock::Workspace;
use or_world::pick::Picked;

const ASPECT: f32 = 4.0 / 3.0;
/// Where the second child of the hand-built ladder stands, and the middle of its one triangle.
const OTHER_CHILD: Vec3 = Vec3::new(-150.0, 0.0, 0.0);

/// The app with the hand-built install's world open and at rest over the first child, on the World screen; with a project of one empty maps content where `with_project`.
pub(super) fn world(dir: &Path, with_project: bool) -> (AppState, [tempfile::TempDir; 2]) {
    let project = with_project.then(|| {
        let mut draft = NewProject::new(Template::Maps, dir.to_path_buf());
        draft.set_name("city".into());
        draft.create().expect("the template makes a project").file
    });
    world_over(project)
}

/// [`world`], over the project at `project` where one is given.
pub(super) fn world_over(project: Option<PathBuf>) -> (AppState, [tempfile::TempDir; 2]) {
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

pub(super) fn session(state: &mut AppState) -> &mut dyn WorldSession {
    state.world.session().expect("the session is held")
}

/// The session at rest with its camera where it stands, and what it then hands a frame.
pub(super) fn rested(state: &mut AppState) -> Arc<Selection> {
    let eye = session(state).camera().position;
    at_rest(session(state), eye, &mut Device::default())
}

/// Click what the view shows at `point` of the world, and what the session answers.
pub(super) fn click(state: &mut AppState, point: Vec3) -> Arc<Picked> {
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

/// The camera put where it sees the second child as the fixture's camera sees the first: across the parent, within the distance it gives way at.
fn look_at_the_other(state: &mut AppState) {
    let session = session(state);
    let mut camera = session.camera();
    let eye = Vec3::new(-OVER_THE_CHILD.x, OVER_THE_CHILD.y, OVER_THE_CHILD.z);
    let towards = OTHER_CHILD + (CHILD_MIDDLE - Vec3::new(150.0, 0.0, 0.0)) - eye;
    camera.position = eye;
    camera.yaw = (-towards.x).atan2(towards.y) + 0.12;
    camera.pitch = towards.z.atan2(towards.truncate().length()) + 0.08;
    session.set_camera(camera);
}

/// Where each instance of `selection` stands.
pub(super) fn places(selection: &Selection) -> Vec<Vec3> {
    let instances = &selection.instances;
    (0..instances.len())
        .filter_map(|at| instances.position(at))
        .collect()
}

pub(super) fn stands_at(selection: &Selection, at: Vec3) -> bool {
    places(selection)
        .iter()
        .any(|place| place.distance(at) < 1e-3)
}

pub(super) fn errors(state: &AppState) -> Vec<String> {
    said(state, ToastType::Error)
}

/// The folder of the project's maps content.
pub(super) fn pack(state: &AppState) -> PathBuf {
    let project = state.project_path.as_ref().expect("a project is open");
    let stated = or_maps::store::Project::of(project, state.project_carried.container.clone());
    stated
        .expect("a maps content")
        .folder()
        .expect("its folder")
}

/// What the source `name` of the pack changed of the game's file it was made of.
pub(super) fn changes(state: &AppState, name: &str) -> or_maps::changes::MapChanges {
    match source_changes(&pack(state).join(name)).expect("the source compares") {
        SourceChanges::Map(changes) => changes,
        SourceChanges::Types(_) => panic!("{name} is a map file"),
    }
}

pub(super) fn undo(state: &mut AppState) {
    commands::run_action(state, &egui::Context::default(), Action::Undo);
}

#[test]
fn a_move_of_the_selection_is_one_step_of_undo_drawn_at_once_and_written_when_the_project_is_saved()
{
    let _english = crate::i18n::pin("en");
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _folders) = world(dir.path(), true);
    assert_eq!(state.world_edit_refused(), None);
    let picked = click(&mut state, CHILD_MIDDLE);
    let stood = Vec3::new(150.0, 0.0, 0.0);
    assert_eq!((picked.name.place, picked.position), (0, stood));
    assert!(stands_at(&rested(&mut state), stood));

    // Ten metres up: the game's map comes into the project, and the move is held, not written.
    let up = stood + Vec3::new(0.0, 0.0, 10.0);
    state.move_world_selection(up);
    assert_eq!(errors(&state), Vec::<String>::new());
    let told = said(&state, ToastType::Success);
    assert!(
        told.contains(&"m_hd.ymap is now a map of this project".to_string())
            && told.contains(&"Moved hd_a".to_string()),
        "{told:?}"
    );
    let source = "m_hd.metadata.src";
    assert!(pack(&state).join(source).is_dir(), "the map was imported");
    assert!(state.map_edits_unwritten());
    assert!(
        changes(&state, source).is_empty(),
        "the move was written before a save"
    );
    let as_imported = sources(&pack(&state));

    // The next selection the driver hands a frame has it at the new place, and the selection is said again there.
    let moved = rested(&mut state);
    assert!(
        stands_at(&moved, up) && !stands_at(&moved, stood),
        "{:?}",
        places(&moved)
    );
    let again = answered(session(&mut state));
    assert_eq!(again.picked().map(|picked| picked.position), Some(up));

    // Undo, by the key of Edit on the World screen, puts it back, and Redo moves it again: one step each way.
    assert_eq!(state.workbench.maps.undo.len(), 1);
    undo(&mut state);
    assert_eq!(errors(&state), Vec::<String>::new());
    let back = rested(&mut state);
    assert!(
        stands_at(&back, stood) && !stands_at(&back, up),
        "{:?}",
        places(&back)
    );
    assert_eq!(state.workbench.maps.undo.len(), 0);
    commands::run_action(&mut state, &egui::Context::default(), Action::Redo);
    assert!(stands_at(&rested(&mut state), up));
    assert_eq!(
        sources(&pack(&state)),
        as_imported,
        "nothing was written by a step"
    );

    // The save writes the source, which then states exactly that move against the game's file.
    save(&mut state);
    assert!(!state.map_edits_unwritten());
    let written = changes(&state, source);
    assert_eq!((written.added.len(), written.deleted.len()), (0, 0));
    let [kept] = written.changed.as_slice() else {
        panic!("{} entities changed", written.changed.len());
    };
    assert_eq!(kept.base.guid, CHILD_GUIDS[0]);
    assert_eq!(
        kept.changes,
        [EntityChange::Moved {
            from: stood.to_array(),
            to: up.to_array()
        }]
    );

    // A world opened later over the saved project draws the move from its first frame, and what is clicked there is the source's.
    let project = state.project_path.clone();
    drop(state);
    let (mut later, _folders) = world_over(project);
    assert!(
        stands_at(&rested(&mut later), stood),
        "nothing is laid before a frame"
    );
    later.world_follows_the_project();
    let drawn = rested(&mut later);
    assert!(
        stands_at(&drawn, up) && !stands_at(&drawn, stood),
        "{:?}",
        places(&drawn)
    );
    // With the project closed the install's own map is drawn again.
    later.project_path = None;
    later.world_follows_the_project();
    assert!(stands_at(&rested(&mut later), stood));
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
fn a_delete_takes_the_far_model_that_stood_for_the_object_alone_in_one_step_of_undo() {
    let _english = crate::i18n::pin("en");
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _folders) = world(dir.path(), true);
    let stood = Vec3::new(150.0, 0.0, 0.0);

    // The first child goes alone: the far model of the ladder still stands for the second.
    click(&mut state, CHILD_MIDDLE);
    state.delete_world_selection();
    assert_eq!(errors(&state), Vec::<String>::new());
    assert!(said(&state, ToastType::Success).contains(&"Deleted hd_a".to_string()));
    assert_eq!(session(&mut state).picking(), Picking::Nothing);
    let without = rested(&mut state);
    assert!(!stands_at(&without, stood), "{:?}", places(&without));
    assert!(stands_at(
        &at_rest(session(&mut state), FAR_EYE, &mut Device::default()),
        Vec3::ZERO
    ));

    // The second takes the far model with it, in one step: nothing of the ladder draws from near or from afar.
    look_at_the_other(&mut state);
    let other = click(&mut state, OTHER_CHILD + (CHILD_MIDDLE - stood));
    assert_eq!(other.name.archetype_name.as_deref(), Some("hd_b"));
    assert_eq!(
        other.name.place, 0,
        "the second child is the first entity the map now holds"
    );
    let steps = state.workbench.maps.undo.len();
    state.delete_world_selection();
    assert_eq!(errors(&state), Vec::<String>::new());
    let told = said(&state, ToastType::Success);
    assert!(
        told.contains(&"Deleted hd_b with its far models: 2 objects".to_string()),
        "{told:?}"
    );
    assert_eq!(state.workbench.maps.undo.len(), steps + 1);
    assert!(pack(&state).join("m_lod.metadata.src").is_dir());
    assert_eq!(places(&rested(&mut state)), []);
    let afar = at_rest(session(&mut state), FAR_EYE, &mut Device::default());
    assert!(!stands_at(&afar, Vec3::ZERO), "{:?}", places(&afar));

    // One Undo puts both back.
    undo(&mut state);
    assert_eq!(errors(&state), Vec::<String>::new());
    assert!(stands_at(&rested(&mut state), Vec3::ZERO));
    look_at_the_other(&mut state);
    assert!(stands_at(&rested(&mut state), OTHER_CHILD));
    commands::run_action(&mut state, &egui::Context::default(), Action::Redo);

    // Saved, the two sources state exactly the deletions against the game's files.
    save(&mut state);
    let hd = changes(&state, "m_hd.metadata.src");
    let gone: Vec<u32> = hd.deleted.iter().map(|entity| entity.guid).collect();
    assert_eq!(gone, CHILD_GUIDS);
    assert!(hd.added.is_empty() && hd.changed.is_empty());
    let lod = changes(&state, "m_lod.metadata.src");
    assert_eq!(
        (lod.deleted.len(), lod.added.len(), lod.changed.len()),
        (1, 0, 0)
    );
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

#[test]
fn with_no_project_an_edit_is_refused_and_says_a_project_is_needed() {
    let _english = crate::i18n::pin("en");
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _folders) = world(dir.path(), false);
    assert_eq!(state.world_edit_refused(), Some(NoWorldEdit::NoProject));
    let picked = click(&mut state, CHILD_MIDDLE);
    state.move_world_selection(picked.position + Vec3::Z);
    state.delete_world_selection();
    let warned = said(&state, ToastType::Warning);
    assert_eq!(warned.len(), 2, "{warned:?}");
    assert!(warned[0].starts_with("A project is needed to change the world"));
    assert!(stands_at(&rested(&mut state), Vec3::new(150.0, 0.0, 0.0)));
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
