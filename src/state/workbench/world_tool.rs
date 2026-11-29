//! The manipulator of the World screen: the handles at what is selected, the drag of one, and the one edit a drag ends as.
//!
//! The geometry is `or_world::gizmo`'s. A drag changes nothing but how the session's frame draws the picked node
//! (`WorldSession::shift_picked`); letting go applies one edit through `super::world_edit`, which is one step of Undo, and giving
//! the drag up applies none.
//!
//! ⚠ The shift stands after a drag is let go until the session says its selection again: the map an edit changed enters the
//! forest afresh, and without the shift the object would be drawn where it stood for the turns between.

use glam::{Mat4, Vec2, Vec3};
use or_world::caps::Capability;
use or_world::gizmo::{Drag, Gizmo, Handle, Mode, Snap, View};
use or_world::transform::Pose;

use super::world_edit::pose_of_picked;
use crate::state::AppState;

/// The tool of the World screen and the drag under way.
#[derive(Debug, Default)]
pub struct WorldTool {
    /// What a drag of a handle changes.
    pub mode: Mode,
    /// The handle under the pointer, or the one being dragged.
    pub hovered: Option<Handle>,
    drag: Option<Dragging>,
    /// A drag was applied and the session has not said its selection again yet.
    settling: bool,
    /// Where the view was last drawn, in points: its left, its top, its width and its height.
    pub view: Option<[f32; 4]>,
}

/// A drag of a handle that is under way.
#[derive(Debug, Clone)]
struct Dragging {
    drag: Drag,
    /// The address of what is dragged: a selection that names another thing ends the drag.
    of: String,
    start: Pose,
    now: Pose,
}

impl WorldTool {
    /// Whether a handle is being dragged.
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// The pose the drag under way stands its object at.
    pub fn dragged_to(&self) -> Option<Pose> {
        self.drag.as_ref().map(|drag| drag.now)
    }
}

fn matrix_of(pose: &Pose) -> Mat4 {
    let scale = Vec3::new(pose.scale_xy, pose.scale_xy, pose.scale_z);
    Mat4::from_scale_rotation_translation(scale, pose.rotation, pose.position)
}

/// What draws a thing that stands at `from` as it would stand at `to`.
fn shift_of(from: &Pose, to: &Pose) -> Mat4 {
    matrix_of(to) * matrix_of(from).inverse()
}

/// The frame the handles follow: the world's for a move, the object's own for a turn and a scale.
fn frame_of(mode: Mode, pose: &Pose) -> glam::Quat {
    match mode {
        Mode::Move => glam::Quat::IDENTITY,
        Mode::Rotate | Mode::Scale => pose.rotation,
    }
}

impl AppState {
    /// The address and the pose of what the World screen has selected, where its world states an edit store and an edit could be tried.
    fn world_tool_target(&mut self) -> Option<(String, Pose)> {
        if self.world_edit_refused().is_some() {
            return None;
        }
        // A GTA VI entity is named by its map's body and its place there, which its document's edit takes as they are.
        let of_documents = self.world_is_of_documents();
        let session = self.world.session()?;
        if !session.caps().has(Capability::Edits) {
            return None;
        }
        let picking = session.picking();
        let picked = picking.picked()?;
        // An object of an interior is placed by its interior's type file, which no edit of this screen changes.
        let takes = of_documents
            || or_world_gta5::entity_of_address(&picked.name.address)
                .is_some_and(|named| named.inside.is_none());
        takes.then(|| (picked.name.address.clone(), pose_of_picked(picked)))
    }

    /// The manipulator at what is selected as `screen` shows it, at the pose a drag under way holds it at; `None` where nothing can be changed.
    pub fn world_gizmo(&mut self, screen: &View) -> Option<Gizmo> {
        let (_, stood) = self.world_tool_target()?;
        let tool = &self.workbench.maps.world_tool;
        let pose = tool.dragged_to().unwrap_or(stood);
        Gizmo::at(tool.mode, pose.position, frame_of(tool.mode, &pose), screen)
    }

    /// Say which handle the pointer at the pixel `at` is over, for it to be drawn apart.
    pub fn world_tool_hovers(&mut self, screen: &View, at: Option<Vec2>) {
        if self.workbench.maps.world_tool.dragging() {
            return;
        }
        let over = at.and_then(|at| self.world_gizmo(screen)?.pick(screen, at));
        self.workbench.maps.world_tool.hovered = over;
    }

    /// Begin a drag at the pixel `at` of `screen`: `true` where a handle of the manipulator stands there, and the drag is then the manipulator's.
    pub fn world_drag_begins(&mut self, screen: &View, at: Vec2) -> bool {
        let Some((of, start)) = self.world_tool_target() else {
            return false;
        };
        let Some(gizmo) = self.world_gizmo(screen) else {
            return false;
        };
        let (Some(handle), Some(ray)) = (gizmo.pick(screen, at), screen.ray(at)) else {
            return false;
        };
        let Some(drag) = Drag::begin(gizmo, handle, start, &ray) else {
            return false;
        };
        let tool = &mut self.workbench.maps.world_tool;
        tool.hovered = Some(handle);
        tool.settling = false;
        tool.drag = Some(Dragging {
            drag,
            of,
            start,
            now: start,
        });
        true
    }

    /// Take the drag under way to the pixel `at` of `screen`: the object is drawn there, and nothing is changed.
    pub fn world_drag_moves(&mut self, screen: &View, at: Vec2) {
        let target = self.world_tool_target().map(|(of, _)| of);
        let dragged = self.workbench.maps.world_tool.drag.as_ref();
        match dragged.map(|dragging| Some(&dragging.of) == target.as_ref()) {
            None => return,
            // What is selected is another thing: an Undo or a click took the dragged one away.
            Some(false) => {
                self.world_drag_given_up();
                return;
            }
            Some(true) => {}
        }
        let Some(dragging) = self.workbench.maps.world_tool.drag.as_mut() else {
            return;
        };
        if let Some(ray) = screen.ray(at) {
            dragging.now = dragging.drag.pose(&ray, Snap::default());
        }
        let shift = shift_of(&dragging.start, &dragging.now);
        if let Some(session) = self.world.session() {
            session.shift_picked(Some(shift));
        }
    }

    /// Let the drag under way go: what it came to is applied as one edit, a step of Undo, and nothing where it came to no change.
    pub fn world_drag_ends(&mut self) {
        let tool = &mut self.workbench.maps.world_tool;
        let Some(dragging) = tool.drag.take() else {
            return;
        };
        tool.hovered = None;
        let (start, now) = (dragging.start, dragging.now);
        if now == start {
            return self.world_shift_ends();
        }
        // ⚠ Each asks for what its handle changed alone: the rest stays as the map file states it, not as a drawn matrix gives it back.
        match dragging.drag.mode {
            Mode::Move => self.move_world_selection(now.position),
            Mode::Rotate => self.turn_world_selection(now.position, now.rotation),
            Mode::Scale => self.scale_world_selection(now.scale_xy, now.scale_z),
        }
        self.workbench.maps.world_tool.settling = true;
        self.world_tool_settles();
    }

    /// Give the drag under way up with nothing applied; `true` where one was under way.
    pub fn world_drag_given_up(&mut self) -> bool {
        let tool = &mut self.workbench.maps.world_tool;
        let was = tool.drag.take().is_some();
        tool.hovered = None;
        if was {
            self.world_shift_ends();
        }
        was
    }

    /// Once a frame, after the session was polled: the shift of a drag that was applied ends when the selection is said again.
    pub fn world_tool_settles(&mut self) {
        if !self.workbench.maps.world_tool.settling {
            return;
        }
        let waits = (self.world.session()).is_some_and(|session| session.pick_pending());
        if !waits {
            self.world_shift_ends();
        }
    }

    fn world_shift_ends(&mut self) {
        self.workbench.maps.world_tool.settling = false;
        if let Some(session) = self.world.session() {
            session.shift_picked(None);
        }
    }
}
