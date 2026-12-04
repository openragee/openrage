//! A world staged for the World screen, and the clicks, keys and frames that drive it.

use crate::state::front_door::{NewProject, Template};
use crate::state::tests::support::maps::said;
use crate::state::tests::support::wardrobe::bare;
use crate::state::world_session::tests::{
    answered, at_rest, over_the_child, seen_at, Device, CHILD_MIDDLE,
};
use crate::state::world_session::{ray_through, Picking, Selection, WorldSession};
use crate::state::{AppState, ToastType, Workspace};
use crate::ui::commands::{self, Action};
use crate::ui::panels::world_viewer::draw_view;
use glam::{Vec2, Vec3};
use or_maps::changes::{source_changes, SourceChanges};
use or_world::gizmo::{Gizmo, View};
use or_world::pick::Picked;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const ASPECT: f32 = 4.0 / 3.0;

/// The app with the hand-built install's world open and at rest over the first child, on the World screen; with a project of one empty maps content where `with_project`.
pub(crate) fn world(dir: &Path, with_project: bool) -> (AppState, [tempfile::TempDir; 2]) {
    let project = with_project.then(|| {
        let mut draft = NewProject::new(Template::Maps, dir.to_path_buf());
        draft.set_name("city".into());
        draft.create().expect("the template makes a project").file
    });
    world_over(project)
}

/// [`world`], over the project at `project` where one is given.
fn world_over(project: Option<PathBuf>) -> (AppState, [tempfile::TempDir; 2]) {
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

pub(crate) fn session(state: &mut AppState) -> &mut dyn WorldSession {
    state.world.session().expect("the session is held")
}

/// The session at rest with its camera where it stands, and what it then hands a frame.
pub(crate) fn rested(state: &mut AppState) -> Arc<Selection> {
    let eye = session(state).camera().position;
    at_rest(session(state), eye, &mut Device::default())
}

/// Click what the view shows at `point` of the world, and what the session answers.
pub(crate) fn click(state: &mut AppState, point: Vec3) -> Arc<Picked> {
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
pub(crate) fn places(selection: &Selection) -> Vec<Vec3> {
    let instances = &selection.instances;
    (0..instances.len())
        .filter_map(|at| instances.position(at))
        .collect()
}

pub(crate) fn stands_at(selection: &Selection, at: Vec3) -> bool {
    places(selection)
        .iter()
        .any(|place| place.distance(at) < 1e-3)
}

pub(crate) fn errors(state: &AppState) -> Vec<String> {
    said(state, ToastType::Error)
}

/// The folder of the project's maps content.
pub(crate) fn pack(state: &AppState) -> PathBuf {
    let project = state.project_path.as_ref().expect("a project is open");
    let stated = or_maps::store::Project::of(project, state.project_carried.container.clone());
    stated
        .expect("a maps content")
        .folder()
        .expect("its folder")
}

/// What the source `name` of the pack changed of the game's file it was made of.
pub(crate) fn changes(state: &AppState, name: &str) -> or_maps::changes::MapChanges {
    match source_changes(&pack(state).join(name)).expect("the source compares") {
        SourceChanges::Map(changes) => changes,
        SourceChanges::Types(_) => panic!("{name} is a map file"),
    }
}

pub(crate) fn undo(state: &mut AppState) {
    commands::run_action(state, &egui::Context::default(), Action::Undo);
}

pub(crate) const SIZE: Vec2 = Vec2::new(800.0, 600.0);

/// Where the first child of the hand-built ladder stands.
pub(crate) const STOOD: Vec3 = Vec3::new(150.0, 0.0, 0.0);

/// One frame of the view over the whole of a window, with `events`.
pub(crate) fn frame(ctx: &egui::Context, state: &mut AppState, events: Vec<egui::Event>) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(SIZE.x, SIZE.y),
        )),
        events,
        ..Default::default()
    };
    let _ = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show_inside(ui, |ui| draw_view(ui, state, None));
    });
}

pub(crate) fn button(at: Vec2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: egui::pos2(at.x, at.y),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

pub(crate) fn moved(to: Vec2) -> egui::Event {
    egui::Event::PointerMoved(egui::pos2(to.x, to.y))
}

pub(crate) fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

/// The view as the frames above draw it.
pub(crate) fn screen(state: &mut AppState) -> View {
    View {
        view_proj: session(state).camera().view_proj(SIZE.x / SIZE.y),
        origin: Vec2::ZERO,
        size: SIZE,
    }
}

/// The app over the hand-built world with a project open, the first child selected and one frame drawn, with the manipulator at it.
pub(crate) fn selected(
    dir: &std::path::Path,
) -> (AppState, egui::Context, Gizmo, [tempfile::TempDir; 2]) {
    let (mut state, folders) = world(dir, true);
    let picked = click(&mut state, CHILD_MIDDLE);
    assert_eq!(picked.position, STOOD);
    let ctx = egui::Context::default();
    frame(&ctx, &mut state, Vec::new());
    let view = screen(&mut state);
    let gizmo = state.world_gizmo(&view).expect("a manipulator at it");
    (state, ctx, gizmo, folders)
}
