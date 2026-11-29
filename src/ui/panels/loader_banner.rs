//! The banner over a GTA VI Xbox Series build that offers to install the mod loader that came with this OpenRage.

use crate::state::front_door::{LoaderOffer, Offered};
use crate::state::AppState;
use crate::ui::theme;

pub fn draw(ui: &mut egui::Ui, state: &mut AppState, offer: Offered) {
    ui.horizontal_wrapped(|ui| {
        let found = tr!(
            "Detected: {emulators}.",
            emulators = offer.emulators.join(", ")
        );
        ui.label(egui::RichText::new(found).color(theme::TEXT_SECONDARY));
        let says = match offer.what {
            LoaderOffer::Missing => tr!(
                "OpenRage's mod loader is not installed. Install it to play with the mods in \
                 this build's mods folder, without changing the game's archives."
            ),
            LoaderOffer::Differs => tr!(
                "A different version of OpenRage's mod loader is installed. Install the one \
                 that came with this OpenRage."
            ),
        };
        ui.label(egui::RichText::new(says).color(theme::TEXT_SECONDARY));
        if ui.button(tr!("Install")).clicked() {
            state.install_bundled_loader(&offer.emulators);
        }
        if ui.button(tr!("Not now")).clicked() {
            state.front_door.loader.decline();
        }
    });
}
