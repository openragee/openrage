//! The manipulator in the World view: the pointer handed to `crate::state::workbench`'s tool, the handles
//! painted over the frame, and the row of tools the Selection section shows.
//!
//! ⚠ The handles are painted by egui over the frame's image and by no pass of the renderer, so no light, exposure or
//! temporal pass of a title reaches them.

use glam::Vec2;
use or_renderer::FlyCamera;
use or_world::gizmo::{Handle, Mode, View};

use crate::state::AppState;
use crate::ui::accessible_name::named;
use crate::ui::theme;

/// Hand the frame's pointer over `response` to the manipulator, and turn `camera` by a drag that is not its own; what comes back is whether Escape gave a drag up and whether the pointer is on a handle.
pub(super) fn drive(
    ui: &egui::Ui,
    state: &mut AppState,
    response: &egui::Response,
    screen: &View,
    camera: &mut FlyCamera,
    clean: bool,
) -> (bool, bool) {
    state.workbench.maps.world_tool.view = Some([
        screen.origin.x,
        screen.origin.y,
        screen.size.x,
        screen.size.y,
    ]);
    let pixel = |at: egui::Pos2| Vec2::new(at.x, at.y);
    // A drag that starts on a handle is the manipulator's, and any other looks around.
    if !clean && response.drag_started_by(egui::PointerButton::Primary) {
        // ⚠ Where the button went down, not where the pointer is once the press counts as a drag: that is some pixels on.
        let pressed = ui.input(|i| i.pointer.press_origin());
        if let Some(at) = pressed.or(response.interact_pointer_pos()) {
            state.world_drag_begins(screen, pixel(at));
        }
    }
    let mut gave_up = false;
    // ⚠ A press that ended where the view was not drawn left no release behind: its drag would follow the next pointer.
    if state.workbench.maps.world_tool.dragging() && !response.dragged() && !response.drag_stopped()
    {
        state.world_drag_given_up();
    }
    if state.workbench.maps.world_tool.dragging() {
        if let Some(at) = response.interact_pointer_pos() {
            state.world_drag_moves(screen, pixel(at));
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            gave_up = state.world_drag_given_up();
        } else if response.drag_stopped() {
            state.world_drag_ends();
        }
    } else if response.dragged() {
        // ⚠ egui ends a press's drag at Escape, so the rest of a press whose drag was given up turns nothing.
        let by = response.drag_delta();
        camera.look(by.x, by.y);
    }
    state.world_tool_hovers(screen, response.hover_pos().map(pixel));
    let on_a_handle = state.workbench.maps.world_tool.hovered.is_some();
    (gave_up, on_a_handle)
}

/// How wide and in what colour a line of `handle` is drawn, lit where the pointer is over it.
fn handle_stroke(handle: Handle, hovered: bool) -> (f32, egui::Color32) {
    let [r, g, b, _] = match (hovered, handle) {
        (true, _) => [1.0, 0.95, 0.4, 1.0],
        (false, Handle::Axis(axis) | Handle::Plane(axis) | Handle::Ring(axis)) => axis.colour(),
        (false, Handle::Centre) => [0.95, 0.95, 0.95, 1.0],
    };
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    let width = if hovered { 3.0 } else { 2.0 };
    (width, egui::Color32::from_rgb(byte(r), byte(g), byte(b)))
}

/// Paint the manipulator at what is selected over the frame `screen` shows.
pub(super) fn paint(painter: &egui::Painter, state: &mut AppState, screen: &View) {
    let Some(gizmo) = state.world_gizmo(screen) else {
        return;
    };
    let hovered = state.workbench.maps.world_tool.hovered;
    for under in [true, false] {
        for (handle, [a, b]) in gizmo.lines() {
            let (Some(a), Some(b)) = (screen.project(a), screen.project(b)) else {
                continue;
            };
            let ends = [egui::pos2(a.x, a.y), egui::pos2(b.x, b.y)];
            let (width, colour) = handle_stroke(handle, hovered == Some(handle));
            let stroke = match under {
                // ⚠ A dark line under each: a handle is told from a bright wall and from a dark one.
                true => egui::Stroke::new(width + 2.0, egui::Color32::from_black_alpha(170)),
                false => egui::Stroke::new(width, colour),
            };
            painter.line_segment(ends, stroke);
        }
    }
}

/// The row of tools, what a drag does and the keys `keys` says the tools are on, as the Selection section shows them; the tool a person chose, where one was.
pub(super) fn tools(ui: &mut egui::Ui, tool: Mode, keys: &str) -> Option<Mode> {
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(tr!("Tool")).color(theme::TEXT_SECONDARY));
        for (mode, label, name) in [
            (
                Mode::Move,
                tr!("Move"),
                tr!("Move tool: drag an arrow or a square"),
            ),
            (Mode::Rotate, tr!("Turn"), tr!("Turn tool: drag a ring")),
            (
                Mode::Scale,
                tr!("Scale"),
                tr!("Scale tool: drag an arrow or the centre"),
            ),
        ] {
            if named(ui.selectable_label(tool == mode, label), name).clicked() {
                chosen = Some(mode);
            }
        }
    });
    let said = |ui: &mut egui::Ui, text: &str| {
        ui.label(egui::RichText::new(text).color(theme::TEXT_SECONDARY));
    };
    said(
        ui,
        tr!("Drag a handle in the view to change the object as one step of Undo; Escape gives a drag up"),
    );
    if !keys.is_empty() {
        said(ui, &tr!("With the view clicked: {keys}", keys = keys));
    }
    chosen
}
