//! The Weapons screen's panels: the weapons of a pack, the weapon selected, and the weapon assembled.
//!
//! ⚠ **Thin by design.** Every rule, every read and every write is `or-weapons`'s and runs through `state.workbench.weapons`; a
//! panel reads what the last scan left and asks for a change.

mod fields;
mod list;
mod preview;
mod weapon;

pub use list::bar as draw_bar;
pub use list::draw as draw_list;
pub use preview::draw as draw_preview;
pub use weapon::draw as draw_weapon;

use crate::state::AppState;
use crate::ui::panel_state::PanelState;

/// What the panels keep between frames.
#[derive(Default)]
pub struct WeaponsUi {
    /// The list's rectangle in the pass it was last drawn, which is where a drop is the Weapons screen's.
    drop: Option<(egui::Rect, u64)>,
    /// The same for the assembled weapon, which a drop of weapon files lands on as well.
    drop_preview: Option<(egui::Rect, u64)>,
}

impl PanelState for WeaponsUi {
    const KEY: &'static str = "weapons";
}

/// The list's rectangle as drawn this frame, none when it was not drawn.
pub fn drop_rect(state: &AppState) -> Option<egui::Rect> {
    state.panels.get::<WeaponsUi>()?.drop.map(|(rect, _)| rect)
}

/// Whether a drop at `at` lands on the Weapons screen's list or its assembled weapon, as drawn in this pass.
pub fn accepts_drop_at(ctx: &egui::Context, state: &AppState, at: egui::Pos2) -> bool {
    let pass = ctx.cumulative_pass_nr();
    state.panels.get::<WeaponsUi>().is_some_and(|ui| {
        [ui.drop, ui.drop_preview]
            .into_iter()
            .flatten()
            .any(|(rect, drawn)| drawn == pass && rect.contains(at))
    })
}

pub(super) use super::{action_button, step_button, STEP_BUTTON};
