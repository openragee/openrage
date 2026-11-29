//! The World screen's manipulator, through real frames of its view with no window: a drag that starts on a handle changes what
//! is selected as one step of Undo, a drag that starts anywhere else looks around, and Escape gives a drag up.
//!
//! ⚠ The fixture is the one the first edits are held on: the install `or-world-gta5` builds by hand and a scratch project.

use glam::{Quat, Vec2, Vec3};
use or_maps::changes::EntityChange;
use or_world::gizmo::{Axis, Gizmo, Handle, Mode, View};

use super::the_map_screen_holds_a_session::{said, save};
use super::the_world_screen_edits_a_project::{
    changes, click, errors, pack, places, rested, session, stands_at, undo, world,
};
use super::workbench::pose_of_picked;
use super::world_session::tests::{answered, CHILD_MIDDLE};
use super::{AppState, ToastType};
use crate::ui::panels::world_viewer::draw_view;

pub(super) const SIZE: Vec2 = Vec2::new(800.0, 600.0);
/// Where the first child of the hand-built ladder stands.
const STOOD: Vec3 = Vec3::new(150.0, 0.0, 0.0);
/// How far a place read back through a pixel may be from the place asked for, in metres.
const NEAR: f32 = 0.02;

/// One frame of the view over the whole of a window, with `events`.
pub(super) fn frame(ctx: &egui::Context, state: &mut AppState, events: Vec<egui::Event>) {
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

pub(super) fn button(at: Vec2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: egui::pos2(at.x, at.y),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

pub(super) fn moved(to: Vec2) -> egui::Event {
    egui::Event::PointerMoved(egui::pos2(to.x, to.y))
}

pub(super) fn key(key: egui::Key) -> egui::Event {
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
pub(super) fn selected(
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

#[test]
fn a_drag_that_starts_off_a_handle_looks_around_and_moves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, ctx, gizmo, _folders) = selected(dir.path());
    let view = screen(&mut state);
    let from = Vec2::new(40.0, 500.0);
    assert_eq!(gizmo.pick(&view, from), None, "no handle stands there");
    let looked = session(&mut state).camera();

    press_and_drag(&ctx, &mut state, from, from + Vec2::new(90.0, -30.0));
    assert!(!state.workbench.maps.world_tool.dragging());
    assert_eq!(shift(&mut state), None);
    frame(
        &ctx,
        &mut state,
        vec![button(from + Vec2::new(90.0, -30.0), false)],
    );

    let camera = session(&mut state).camera();
    assert_ne!((camera.yaw, camera.pitch), (looked.yaw, looked.pitch));
    assert_eq!(camera.position, looked.position);
    assert_eq!(state.workbench.maps.undo.len(), 0);
    assert!(!state.map_edits_unwritten());
    assert!(stands_at(&rested(&mut state), STOOD));
    let still = answered(session(&mut state));
    assert_eq!(still.picked().map(|picked| picked.position), Some(STOOD));
}

#[test]
fn escape_gives_a_drag_up_with_nothing_applied_and_keeps_the_selection() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, ctx, gizmo, _folders) = selected(dir.path());
    let view = screen(&mut state);
    let axis = longest_arrow(&gizmo, &view);
    let on_the_arrow = gizmo.origin + axis.direction() * gizmo.reach * 0.6;
    let from = view.project(on_the_arrow).expect("the arrow is in view");
    let to = (view.project(on_the_arrow + axis.direction() * gizmo.reach * 0.5)).expect("in view");
    press_and_drag(&ctx, &mut state, from, to);
    assert!(state.workbench.maps.world_tool.dragging() && shift(&mut state).is_some());
    let looked = session(&mut state).camera();

    frame(&ctx, &mut state, vec![key(egui::Key::Escape)]);
    assert!(!state.workbench.maps.world_tool.dragging());
    assert_eq!(shift(&mut state), None);
    // The button is still held: the rest of the press neither drags the object nor turns the camera.
    frame(&ctx, &mut state, vec![moved(to + Vec2::new(40.0, 25.0))]);
    frame(
        &ctx,
        &mut state,
        vec![button(to + Vec2::new(40.0, 25.0), false)],
    );
    let camera = session(&mut state).camera();
    assert_eq!((camera.yaw, camera.pitch), (looked.yaw, looked.pitch));

    assert_eq!(state.workbench.maps.undo.len(), 0);
    assert!(!state.map_edits_unwritten());
    assert!(!pack(&state).join("m_hd.metadata.src").exists());
    assert!(stands_at(&rested(&mut state), STOOD));
    let still = answered(session(&mut state));
    assert_eq!(
        still.picked().map(|picked| picked.position),
        Some(STOOD),
        "Escape let the selection go with the drag"
    );
}

/// The two axes a ring about `axis` is drawn in, as the manipulator orders them.
fn ring_axes(axis: Axis) -> (Vec3, Vec3) {
    match axis {
        Axis::X => (Vec3::Y, Vec3::Z),
        Axis::Y => (Vec3::Z, Vec3::X),
        Axis::Z => (Vec3::X, Vec3::Y),
    }
}

#[test]
fn the_tool_keys_choose_turn_and_scale_and_each_changes_its_own_part_of_the_pose_alone() {
    let _english = crate::i18n::pin("en");
    let dir = tempfile::tempdir().unwrap();
    let (mut state, ctx, _, _folders) = selected(dir.path());
    assert_eq!(state.workbench.maps.world_tool.mode, Mode::Move);
    let stood = pose_of_picked(answered(session(&mut state)).picked().expect("selected"));

    // 3 is Turn: a drag along the ring that faces the camera most turns the object about that ring's axis by the angle dragged.
    frame(&ctx, &mut state, vec![moved(Vec2::new(40.0, 500.0))]);
    frame(&ctx, &mut state, vec![key(egui::Key::Num3)]);
    assert_eq!(state.workbench.maps.world_tool.mode, Mode::Rotate);
    let view = screen(&mut state);
    let gizmo = state.world_gizmo(&view).expect("a manipulator at it");
    let towards = (gizmo.origin - session(&mut state).camera().position).normalize();
    let mut axes = Axis::ALL;
    axes.sort_by(|a, b| {
        let facing = |axis: &Axis| towards.dot(axis.direction()).abs();
        facing(b).total_cmp(&facing(a))
    });
    let about = axes[0];
    let (a, b) = ring_axes(about);
    let on_the_ring = |angle: f32| {
        let at = gizmo.origin + (a * angle.cos() + b * angle.sin()) * gizmo.reach * 0.8;
        view.project(at).expect("the ring is in view")
    };
    let (began, turned) = (0.7f32, 0.5f32);
    let from = on_the_ring(began);
    assert_eq!(gizmo.pick(&view, from), Some(Handle::Ring(about)));
    press_and_drag(&ctx, &mut state, from, on_the_ring(began + turned));
    frame(
        &ctx,
        &mut state,
        vec![button(on_the_ring(began + turned), false)],
    );
    assert_eq!(errors(&state), Vec::<String>::new());
    assert_eq!(state.workbench.maps.undo.len(), 1);
    rested(&mut state);
    let now = pose_of_picked(answered(session(&mut state)).picked().expect("selected"));
    let wanted = Quat::from_axis_angle(about.direction(), turned) * stood.rotation;
    assert!(
        now.rotation.dot(wanted).abs() > 1.0 - 1e-4,
        "{} is not {wanted}",
        now.rotation
    );
    assert_eq!(now.position, stood.position);
    assert_eq!((now.scale_xy, now.scale_z), (stood.scale_xy, stood.scale_z));

    // 4 is Scale, and 2 is Move again.
    frame(&ctx, &mut state, vec![key(egui::Key::Num4)]);
    assert_eq!(state.workbench.maps.world_tool.mode, Mode::Scale);
    frame(&ctx, &mut state, vec![key(egui::Key::Num2)]);
    assert_eq!(state.workbench.maps.world_tool.mode, Mode::Move);

    // A scale, as the Selection section's field asks one: its own step, and the place and the turn stay the file's.
    state.scale_world_selection(2.0, 0.5);
    assert_eq!(errors(&state), Vec::<String>::new());
    assert!(said(&state, ToastType::Success).contains(&"Scaled hd_a".to_string()));
    assert_eq!(state.workbench.maps.undo.len(), 2);
    rested(&mut state);
    let scaled = pose_of_picked(answered(session(&mut state)).picked().expect("selected"));
    assert!((scaled.scale_xy - 2.0).abs() < 1e-5 && (scaled.scale_z - 0.5).abs() < 1e-5);
    save(&mut state);
    let written = changes(&state, "m_hd.metadata.src");
    let [kept] = written.changed.as_slice() else {
        panic!("{} entities changed", written.changed.len());
    };
    let scales: Vec<_> = (kept.changes.iter())
        .filter(|change| matches!(change, EntityChange::Scaled { .. }))
        .collect();
    assert_eq!(
        scales,
        [&EntityChange::Scaled {
            from: [stood.scale_xy, stood.scale_z],
            to: [2.0, 0.5]
        }]
    );
    assert!(
        !(kept.changes.iter()).any(|change| matches!(change, EntityChange::Moved { .. })),
        "a turn and a scale moved it: {:?}",
        kept.changes
    );
    undo(&mut state);
    rested(&mut state);
    let back = pose_of_picked(answered(session(&mut state)).picked().expect("selected"));
    assert_eq!(
        (back.scale_xy, back.scale_z),
        (stood.scale_xy, stood.scale_z)
    );
}

/// One frame of another screen: the World view is not drawn, and `events` reach no widget of it.
fn elsewhere(ctx: &egui::Context, events: Vec<egui::Event>) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(SIZE.x, SIZE.y),
        )),
        events,
        ..Default::default()
    };
    let _ = ctx.run_ui(input, |_| {});
}

#[test]
fn a_drag_whose_release_the_view_did_not_see_is_given_up_and_the_pointer_no_longer_carries_the_object(
) {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, ctx, gizmo, _folders) = selected(dir.path());
    let view = screen(&mut state);
    let axis = longest_arrow(&gizmo, &view);
    let on_the_arrow = gizmo.origin + axis.direction() * gizmo.reach * 0.6;
    let from = view.project(on_the_arrow).expect("the arrow is in view");
    let to = (view.project(on_the_arrow + axis.direction() * gizmo.reach * 0.5)).expect("in view");
    press_and_drag(&ctx, &mut state, from, to);
    assert!(state.workbench.maps.world_tool.dragging() && shift(&mut state).is_some());

    // The button comes up while another screen is drawn: the view never hears of it.
    elsewhere(&ctx, Vec::new());
    elsewhere(&ctx, vec![button(to, false)]);
    frame(&ctx, &mut state, vec![moved(to + Vec2::new(30.0, 10.0))]);
    assert!(!state.workbench.maps.world_tool.dragging());
    assert_eq!(shift(&mut state), None);
    frame(&ctx, &mut state, vec![moved(to + Vec2::new(60.0, 20.0))]);
    assert_eq!(shift(&mut state), None);
    assert_eq!(state.workbench.maps.undo.len(), 0);
    assert!(!state.map_edits_unwritten());
    assert!(stands_at(&rested(&mut state), STOOD));
}

#[test]
fn a_digit_typed_into_a_field_while_the_pointer_is_over_the_view_chooses_no_tool() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, ctx, _, _folders) = selected(dir.path());
    let mut typed = String::new();
    // A field beside the view holds the keyboard, and the pointer rests over the view.
    let mut with_a_field = |state: &mut AppState, events: Vec<egui::Event>, focus: bool| {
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
            egui::Area::new(egui::Id::new("a_field_beside_the_view"))
                .fixed_pos(egui::pos2(600.0, 20.0))
                .show(ui.ctx(), |ui| {
                    let field = ui.text_edit_singleline(&mut typed);
                    if focus {
                        field.request_focus();
                    }
                });
        });
    };
    with_a_field(&mut state, vec![moved(Vec2::new(40.0, 500.0))], true);
    with_a_field(&mut state, Vec::new(), false);
    assert!(ctx.egui_wants_keyboard_input(), "the field holds the keys");
    with_a_field(&mut state, vec![key(egui::Key::Num3)], false);
    assert_eq!(
        state.workbench.maps.world_tool.mode,
        Mode::Move,
        "a digit typed into a field chose a tool"
    );
}

#[test]
fn a_drag_of_the_scale_handle_that_points_up_scales_up_alone_and_a_scale_not_above_nought_is_refused(
) {
    let _english = crate::i18n::pin("en");
    let dir = tempfile::tempdir().unwrap();
    let (mut state, ctx, _, _folders) = selected(dir.path());
    let stood = pose_of_picked(answered(session(&mut state)).picked().expect("selected"));
    frame(&ctx, &mut state, vec![moved(Vec2::new(40.0, 500.0))]);
    frame(&ctx, &mut state, vec![key(egui::Key::Num4)]);
    assert_eq!(state.workbench.maps.world_tool.mode, Mode::Scale);
    let view = screen(&mut state);
    let gizmo = state.world_gizmo(&view).expect("a manipulator at it");
    let up = gizmo.frame * Vec3::Z;
    // From the middle of the handle to half its reach further out: half as tall again.
    let from =
        (view.project(gizmo.origin + up * gizmo.reach * 0.6)).expect("the handle is in view");
    let to = view
        .project(gizmo.origin + up * gizmo.reach * 1.1)
        .expect("in view");
    assert_eq!(gizmo.pick(&view, from), Some(Handle::Axis(Axis::Z)));
    press_and_drag(&ctx, &mut state, from, to);
    frame(&ctx, &mut state, vec![button(to, false)]);
    assert_eq!(errors(&state), Vec::<String>::new());
    assert_eq!(state.workbench.maps.undo.len(), 1);
    assert!(said(&state, ToastType::Success).contains(&"Scaled hd_a".to_string()));
    rested(&mut state);
    let now = pose_of_picked(answered(session(&mut state)).picked().expect("selected"));
    let wanted = stood.scale_z * 1.5;
    assert!(
        (now.scale_z - wanted).abs() < 0.02,
        "{} is not {wanted}",
        now.scale_z
    );
    assert_eq!(now.scale_xy, stood.scale_xy);
    assert_eq!(
        (now.position, now.rotation),
        (stood.position, stood.rotation)
    );

    // A scale no map can state is refused aloud, with no step and nothing changed.
    for (across, up) in [
        (0.0, 1.0),
        (1.0, -2.0),
        (f32::NAN, 1.0),
        (1.0, f32::INFINITY),
    ] {
        let before = errors(&state).len();
        state.scale_world_selection(across, up);
        assert_eq!(
            errors(&state).len(),
            before + 1,
            "{across} and {up} were taken"
        );
        assert_eq!(state.workbench.maps.undo.len(), 1);
    }
    rested(&mut state);
    let kept = pose_of_picked(answered(session(&mut state)).picked().expect("selected"));
    assert_eq!((kept.scale_xy, kept.scale_z), (now.scale_xy, now.scale_z));
}
