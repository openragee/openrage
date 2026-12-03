//! The World screen's manipulator, through real frames of its view with no window: a drag that starts on a handle changes what
//! is selected as one step of Undo, a drag that starts anywhere else looks around, and Escape gives a drag up.
//!
//! ⚠ The fixture is the one the first edits are held on: the install `or-world-gta5` builds by hand and a scratch project.

use glam::{Vec2, Vec3};
use or_world::gizmo::{Axis, Gizmo, Handle, View};

use super::the_map_screen_holds_a_session::said;
use super::the_world_screen_edits_a_project::{
    click, errors, pack, places, rested, session, stands_at, undo, world,
};
use crate::state::world_session::tests::{answered, CHILD_MIDDLE};
use crate::state::{AppState, ToastType};
use crate::ui::panels::world_viewer::draw_view;

pub(in crate::state) const SIZE: Vec2 = Vec2::new(800.0, 600.0);
/// Where the first child of the hand-built ladder stands.
const STOOD: Vec3 = Vec3::new(150.0, 0.0, 0.0);
/// How far a place read back through a pixel may be from the place asked for, in metres.
const NEAR: f32 = 0.02;

/// One frame of the view over the whole of a window, with `events`.
pub(in crate::state) fn frame(ctx: &egui::Context, state: &mut AppState, events: Vec<egui::Event>) {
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

pub(in crate::state) fn button(at: Vec2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: egui::pos2(at.x, at.y),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

pub(in crate::state) fn moved(to: Vec2) -> egui::Event {
    egui::Event::PointerMoved(egui::pos2(to.x, to.y))
}

pub(in crate::state) fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

/// The view as the frames above draw it.
fn screen(state: &mut AppState) -> View {
    View {
        view_proj: session(state).camera().view_proj(SIZE.x / SIZE.y),
        origin: Vec2::ZERO,
        size: SIZE,
    }
}

/// Press at `from`, and take the pointer to `to` with the button held.
fn press_and_drag(ctx: &egui::Context, state: &mut AppState, from: Vec2, to: Vec2) {
    frame(ctx, state, vec![moved(from)]);
    frame(ctx, state, vec![button(from, true)]);
    frame(ctx, state, vec![moved((from + to) / 2.0)]);
    frame(ctx, state, vec![moved(to)]);
}

/// The shift the session's frame draws what is picked through.
fn shift(state: &mut AppState) -> Option<glam::Mat4> {
    session(state).feed().expect("an open world").picked_shift()
}

/// The app over the hand-built world with a project open, the first child selected and one frame drawn, with the manipulator at it.
pub(in crate::state) fn selected(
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

/// The arrow of `gizmo` that is longest on `view`, which a pointer follows best.
fn longest_arrow(gizmo: &Gizmo, view: &View) -> Axis {
    let long = |axis: Axis| {
        let (from, to) = (
            view.project(gizmo.origin),
            view.project(gizmo.origin + axis.direction() * gizmo.reach),
        );
        from.zip(to).map_or(0.0, |(from, to)| from.distance(to))
    };
    let mut axes = Axis::ALL;
    axes.sort_by(|a, b| long(*b).total_cmp(&long(*a)));
    axes[0]
}

#[test]
fn a_drag_of_an_arrow_moves_what_is_selected_by_the_dragged_distance_as_one_step_of_undo() {
    let _english = crate::i18n::pin("en");
    let dir = tempfile::tempdir().unwrap();
    let (mut state, ctx, gizmo, _folders) = selected(dir.path());
    let view = screen(&mut state);
    let axis = longest_arrow(&gizmo, &view);
    let along = axis.direction();
    // From a place on the arrow, clear of the squares at its root and of its head, half the arrow's length further along it.
    let dragged = gizmo.reach * 0.5;
    let on_the_arrow = gizmo.origin + along * gizmo.reach * 0.6;
    let from = view.project(on_the_arrow).expect("the arrow is in view");
    let to = (view.project(on_the_arrow + along * dragged)).expect("its end is in view");
    assert_eq!(gizmo.pick(&view, from), Some(Handle::Axis(axis)));
    let looked = session(&mut state).camera();

    // While the button is held the object is drawn there, and nothing is changed: no step, no import, no edit to write.
    press_and_drag(&ctx, &mut state, from, to);
    assert!(state.workbench.maps.world_tool.dragging());
    let drawn = shift(&mut state).expect("the drag is drawn");
    let stands = drawn.transform_point3(STOOD);
    let wanted = STOOD + along * dragged;
    assert!(stands.distance(wanted) < NEAR, "{stands} is not {wanted}");
    assert_eq!(state.workbench.maps.undo.len(), 0);
    assert!(!state.map_edits_unwritten());
    assert!(!pack(&state).join("m_hd.metadata.src").exists());
    let camera = session(&mut state).camera();
    assert_eq!(
        (camera.yaw, camera.pitch),
        (looked.yaw, looked.pitch),
        "a drag of a handle turned the camera"
    );

    // Let go: one move, one step, drawn by the next selection where the drag left it.
    frame(&ctx, &mut state, vec![button(to, false)]);
    assert_eq!(errors(&state), Vec::<String>::new());
    assert!(!state.workbench.maps.world_tool.dragging());
    assert_eq!(state.workbench.maps.undo.len(), 1);
    assert!(said(&state, ToastType::Success).contains(&"Moved hd_a".to_string()));
    let after = rested(&mut state);
    let near = |at: Vec3| places(&after).iter().any(|place| place.distance(at) < NEAR);
    assert!(
        near(wanted) && !stands_at(&after, STOOD),
        "{:?}",
        places(&after)
    );
    let again = answered(session(&mut state));
    let at = again.picked().expect("it stays selected").position;
    assert!(at.distance(wanted) < NEAR, "{at} is not {wanted}");
    // Only the dragged axis moved: the others are as the map file states them, bit for bit.
    for other in Axis::ALL.into_iter().filter(|other| *other != axis) {
        assert_eq!(at.dot(other.direction()), STOOD.dot(other.direction()));
    }
    // The frame after the selection is said again draws it as its body stands it, through no shift.
    frame(&ctx, &mut state, Vec::new());
    assert_eq!(shift(&mut state), None);

    undo(&mut state);
    assert!(stands_at(&rested(&mut state), STOOD));
    assert_eq!(state.workbench.maps.undo.len(), 0);
}
