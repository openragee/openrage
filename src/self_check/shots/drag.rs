//! A drag of the pointer, as a script plays one.

use super::Shell;
use crate::state::AppState;

/// The frames the pointer takes from where it is pressed to where it is let go.
const STEPS: u16 = 8;

impl Shell {
    /// Presses the primary button at `from`, moves to `to` and lets go, `modifiers` held throughout.
    pub(super) fn drag(
        &mut self,
        state: &mut AppState,
        from: egui::Pos2,
        to: egui::Pos2,
        modifiers: egui::Modifiers,
    ) -> Result<(), String> {
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        };
        self.drag_held(state, from, to, modifiers)?;
        self.frame_with(state, vec![button(to, false)], modifiers, None)
    }

    /// Presses the primary button at `from` and moves to `to`, where the button stays down for the frames that follow.
    pub(super) fn drag_held(
        &mut self,
        state: &mut AppState,
        from: egui::Pos2,
        to: egui::Pos2,
        modifiers: egui::Modifiers,
    ) -> Result<(), String> {
        let pressed = egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers,
        };
        self.frame_with(
            state,
            vec![egui::Event::PointerMoved(from)],
            modifiers,
            None,
        )?;
        self.frame_with(state, vec![pressed], modifiers, None)?;
        for step in 1..=STEPS {
            let at = from + (to - from) * (f32::from(step) / f32::from(STEPS));
            self.frame_with(state, vec![egui::Event::PointerMoved(at)], modifiers, None)?;
        }
        Ok(())
    }

    /// Lets the primary button go where the pointer is: the end of a drag [`Self::drag_held`] began.
    pub(super) fn drag_let_go(&mut self, state: &mut AppState) -> Result<(), String> {
        let at = self.ctx.input(|i| i.pointer.latest_pos());
        let let_go = egui::Event::PointerButton {
            pos: at.ok_or("no drag is held")?,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame_with(state, vec![let_go], egui::Modifiers::NONE, None)
    }
}
