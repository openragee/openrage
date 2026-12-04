//! Settings ▸ About: whether OpenRage looks for a newer release, and a check on request.

use crate::state::AppState;
use crate::ui::theme;

pub fn draw_updates_section(ui: &mut egui::Ui, state: &mut AppState) {
    ui.add_space(theme::SPACING_DEFAULT);
    ui.heading(tr!("Updates"));
    ui.add_space(theme::SPACING_HAIR);

    let mut check = state.prefs.updates.check;
    if ui
        .checkbox(&mut check, tr!("Check for updates"))
        .on_hover_text(tr!(
            "Ask GitHub once a day whether a newer release is published, and say so in a banner. \
             Nothing is downloaded until you press Update now."
        ))
        .changed()
    {
        state.prefs.updates.check = check;
        crate::state::save_prefs(&state.prefs);
    }
    let mut pre = state.prefs.updates.include_prereleases;
    if ui
        .checkbox(&mut pre, tr!("Include pre-releases"))
        .on_hover_text(tr!("Count alpha and beta releases as newer versions too."))
        .changed()
    {
        state.prefs.updates.include_prereleases = pre;
        crate::state::save_prefs(&state.prefs);
    }

    ui.horizontal(|ui| {
        let checking = state.updater.is_checking();
        if ui
            .add_enabled(!checking, egui::Button::new(tr!("Check now")))
            .clicked()
        {
            state.check_for_updates();
        }
        let said = if checking {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
            Some(tr!("Checking…").to_owned())
        } else {
            state.updater.said.clone()
        };
        if let Some(said) = said {
            ui.label(
                egui::RichText::new(said)
                    .small()
                    .color(theme::TEXT_SECONDARY),
            );
        }
    });
    let hidden = state.updater.found.is_some() && state.updater.dismissed;
    if hidden && ui.button(tr!("Show the update")).clicked() {
        state.updater.dismissed = false;
    }
}
