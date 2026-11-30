//! The small pieces the power windows share: a line of a dry run or a review as a person reads it, and the filled button of the action a window exists for.

use crate::ui::theme;

/// `line` with its arrows drawn as arrows.
pub(super) fn arrows(line: &str) -> String {
    line.replace(" -> ", " → ")
}

/// The button of the one action a window is for, filled so that it reads apart from Cancel.
pub(super) fn primary(text: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text.to_string()).color(theme::ON_ACCENT.get()))
        .fill(theme::ACCENT.get())
}
