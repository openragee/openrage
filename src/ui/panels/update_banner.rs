//! The banner under the menu bar that names a newer release of OpenRage, and offers to install it or restart into it.

use crate::state::updater::manual_words;
use crate::state::AppState;
use crate::ui::theme;

pub fn draw(ui: &mut egui::Ui, state: &mut AppState) {
    let updater = &state.updater;
    let shown = updater.installed.is_some()
        || (updater.found.is_some() && !updater.dismissed && !updater.is_installing());
    if !shown {
        return;
    }
    egui::Panel::top("update_banner").show_inside(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            if let Some((version, _)) = state.updater.installed.clone() {
                ui.label(
                    egui::RichText::new(tr!(
                        "OpenRage {version} is installed. Restart to use it; the previous files \
                         are kept until then.",
                        version = version
                    ))
                    .color(theme::TEXT_SECONDARY),
                );
                if ui.button(tr!("Restart now")).clicked() {
                    state.restart_into_update();
                }
                if ui.button(tr!("Later")).clicked() {
                    state.updater.installed = None;
                }
                return;
            }
            let Some(release) = state.updater.found.clone() else {
                return;
            };
            ui.label(
                egui::RichText::new(tr!(
                    "OpenRage {version} is available (this is {current}).",
                    version = release.version,
                    current = env!("CARGO_PKG_VERSION")
                ))
                .color(theme::TEXT_SECONDARY),
            );
            match state.updater.manual {
                Some(manual) => {
                    ui.label(
                        egui::RichText::new(manual_words(manual)).color(theme::TEXT_SECONDARY),
                    );
                }
                None => {
                    if ui
                        .button(tr!("Update now"))
                        .on_hover_text(tr!(
                            "Download the release, check it against its checksum and replace \
                             this install's files; the Jobs list shows its progress"
                        ))
                        .clicked()
                    {
                        state.start_update_install();
                    }
                }
            }
            if ui.button(tr!("Release notes")).clicked() {
                ui.ctx()
                    .open_url(egui::OpenUrl::new_tab(&release.notes_url));
            }
            if ui.button(tr!("Later")).clicked() {
                state.updater.dismissed = true;
            }
        });
    });
}
