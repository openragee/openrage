//! The banner over a GTA VI Xbox Series build that offers to install the mod loader that came with this OpenRage.

use crate::state::front_door::LoaderOffer;
use crate::state::AppState;
use crate::ui::theme;

pub fn draw(ui: &mut egui::Ui, state: &mut AppState, offer: LoaderOffer) {
    ui.horizontal_wrapped(|ui| {
        let says = match offer {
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
            state.install_bundled_loader();
        }
        if ui.button(tr!("Not now")).clicked() {
            state.front_door.loader.decline();
        }
    });
}
