//! The Map screen's panels: the map sets of a pack and what they place, the plan seen from above, the scene with its manipulator, and the
//! selection.
//!
//! ⚠ **Thin by design.** Every rule, every read and every write is `or-maps`'s and runs through `state.workbench.maps`; a panel reads what the
//! last scan left, draws it, and asks for a change. The manipulator's geometry is `or_world::gizmo`'s: a panel turns a pointer into a ray and
//! the ray into a pose.

mod entity;
mod list;
mod plan;
mod scanned;
mod scanned_author;
mod scanned_pose;
mod scene;
mod world;

pub use entity::draw as draw_selection;
pub use list::bar as draw_bar;
pub use list::draw as draw_list;
pub use plan::draw as draw_plan;
pub use scene::draw as draw_scene;

use crate::state::AppState;
use crate::ui::panel_state::PanelState;

/// What the panels keep between frames.
#[derive(Default)]
pub struct MapsUi {
    /// The list's rectangle in the pass it was last drawn, which is where a drop is the Map screen's.
    drop: Option<(egui::Rect, u64)>,
    /// The same for the plan and the scene, which a drop of map files lands on as well.
    drop_plan: Option<(egui::Rect, u64)>,
    drop_scene: Option<(egui::Rect, u64)>,
    /// The manipulator's drag that is under way.
    drag: Option<scene::Dragging>,
    /// An entity dragged along the plan.
    plan_drag: Option<plan::PlanDrag>,
    /// Where on the plan, in the world, a rectangle that marks entities began and where it reaches.
    plan_marking: Option<(glam::Vec2, glam::Vec2)>,
    /// Which GTA VI world data the plan draws over a scanned map.
    world: world::Shown,
}

impl PanelState for MapsUi {
    const KEY: &'static str = "maps";
}

/// The list's rectangle as drawn this frame, none when it was not drawn.
pub fn drop_rect(state: &AppState) -> Option<egui::Rect> {
    state.panels.get::<MapsUi>()?.drop.map(|(rect, _)| rect)
}

/// Whether a drop at `at` lands on the Map screen's list, plan or scene, as drawn in this pass.
pub fn accepts_drop_at(ctx: &egui::Context, state: &AppState, at: egui::Pos2) -> bool {
    let pass = ctx.cumulative_pass_nr();
    state.panels.get::<MapsUi>().is_some_and(|ui| {
        [ui.drop, ui.drop_plan, ui.drop_scene]
            .into_iter()
            .flatten()
            .any(|(rect, drawn)| drawn == pass && rect.contains(at))
    })
}

/// A name for people: its text where the files or the pack give one, else what the index of names holds, else the spelling a source's XML gives.
pub(super) fn shown(state: &AppState, name: &or_maps::Name) -> String {
    name.text
        .clone()
        .or_else(|| {
            state
                .install
                .name_index
                .name_of(name.hash)
                .map(str::to_string)
        })
        .unwrap_or_else(|| name.shown())
}

pub(super) use super::{action_button, step_button, STEP_BUTTON};
