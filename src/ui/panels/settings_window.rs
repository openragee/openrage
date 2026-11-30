use crate::state::AppState;
use crate::ui::panel_state::PanelState;

use super::settings::{SettingsCategory, SettingsUiState};

#[derive(Default)]
pub struct SettingsWindow {
    pub open: bool,
    /// Asked for again since the window last came forward.
    raise: bool,
}

impl PanelState for SettingsWindow {
    const KEY: &'static str = "settings";
}

pub fn is_settings_open(state: &AppState) -> bool {
    state
        .panels
        .peek::<SettingsWindow>()
        .is_some_and(|s| s.open)
}

pub fn set_settings_open(state: &mut AppState, open: bool) {
    state.panels.get::<SettingsWindow>().open = open;
}

/// Open the window, or bring it forward when it is open behind the editor.
pub fn open_settings(state: &mut AppState) {
    let window = state.panels.get::<SettingsWindow>();
    window.open = true;
    window.raise = true;
}

pub fn open_settings_at(state: &mut AppState, category: SettingsCategory) {
    open_settings(state);
    let page = state.panels.get::<SettingsUiState>();
    page.category = category;
    page.query.clear();
}

/// Whether the window was asked for since this last answered, which it answers once.
pub fn take_raise(state: &mut AppState) -> bool {
    std::mem::take(&mut state.panels.get::<SettingsWindow>().raise)
}
