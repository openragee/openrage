//! What the World panel says of the water and the fog of a GTA V world seen in Shaded: how much of the sea the game's water shader drew, whether the day's fog is laid over depth, what is a stated limit and what is not fed.

use super::world_viewer_plain::{said, warned};
use crate::render::RenderBridge;

/// What the last Shaded frame of a world drew of its water and its fog.
pub(super) struct Water {
    /// What it drew of the sea; none where the world has no sea or no pack.
    sea: Option<or_renderer::world::SeaReport>,
    /// Whether the day's fog was laid over depth.
    fog: bool,
}

impl Water {
    pub(super) fn seen(bridge: &RenderBridge) -> Self {
        Self {
            sea: bridge.world_sea_report(),
            fog: bridge.world_fog_applied(),
        }
    }

    /// Say what was drawn of the water and the fog, the stated limits, and what is not fed.
    pub(super) fn section(&self, ui: &mut egui::Ui) {
        match &self.sea {
            Some(sea) => match &sea.not_drawn {
                Some(why) => warned(ui, &tr!("The water is not drawn: {why}", why = why)),
                None => said(
                    ui,
                    &tr!(
                        "{drawn} of {sheets} sheets of water are drawn by the game's water shader; {hidden} are out of view or past its reach, and {left} quads of the water file are no sheet",
                        drawn = sea.drawn,
                        sheets = sea.sheets,
                        hidden = sea.out_of_view + sea.past_the_reach,
                        left = sea.left_out.total()
                    ),
                ),
            },
            None => warned(
                ui,
                &tr!(
                    "The water is not drawn: {why}",
                    why = tr!("the install's water file or its tuning was not read")
                ),
            ),
        }
        match self.fog {
            true => said(
                ui,
                tr!("The day's fog is laid over depth by the game's own pass"),
            ),
            false => warned(
                ui,
                tr!("No fog is laid over depth: the pack has no pass for it, or the world has no day"),
            ),
        }
        said(
            ui,
            tr!("Stated limits of the water: it lies calm, as the game moves its height and its ripples outside its shaders; it reflects the map of the sky, as the picture the game draws for its reflection is not drawn; the sea past the level's quads and the foam of a river are not drawn"),
        );
        said(
            ui,
            tr!("Not fed to the water: the foam and the wet the game's simulation lays, the wind on its ripples, and the rays of the sun through the fog"),
        );
    }
}
