//! What a screen reader is told of a drawn frame.

use crate::ui::tests::support::shell::Shell;
use egui::accesskit::Role;
use std::collections::BTreeMap;

/// Whether `role` is a control: something a user presses, ticks, picks or types in.
fn is_control(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::CheckBox
            | Role::RadioButton
            | Role::ComboBox
            | Role::TextInput
            | Role::Slider
            | Role::SpinButton
            | Role::Link
            | Role::ColorWell
    )
}

/// Whether `name` has a character that is not whitespace and not from the icon font.
pub(crate) fn speakable(name: &str) -> bool {
    name.chars()
        .any(|c| !c.is_whitespace() && !(''..='').contains(&c))
}

/// The controls of `shell`'s last frame that have no name to speak, with where.
pub(crate) fn mute(shell: &Shell, page: &str, found: &mut BTreeMap<String, usize>) {
    for widget in shell.described.iter().filter(|w| is_control(w.role)) {
        if !widget.name.as_deref().is_some_and(speakable) {
            let at = widget.bounds;
            let name = widget.name.clone().unwrap_or_default();
            *found
                .entry(format!(
                    "{page}: a {:?} named {name:?} at {at:?}",
                    widget.role
                ))
                .or_default() += 1;
        }
    }
}
