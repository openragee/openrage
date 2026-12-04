//! Shared world viewer host state on the device: shading mode, Shaded-pass lifecycle, drawn and
//! cost counters, and the two viewer backends (`gta6` for GTA VI's direct viewer and `plain` for
//! contract-driven sessions).

use or_renderer::ShadingMode;

use super::RenderBridge;

#[path = "world_budget.rs"]
mod budget;
#[path = "world_gta5_shaded.rs"]
mod gta5_shaded;
#[path = "world_gta6.rs"]
mod gta6;
#[path = "world_gta6_cast.rs"]
mod gta6_cast;
#[path = "world_host.rs"]
mod host;
#[path = "world_kept.rs"]
mod kept;
#[path = "world_layout.rs"]
mod layout;
#[path = "world_plain.rs"]
mod plain;
#[path = "world_ready.rs"]
mod ready;
#[cfg(test)]
#[path = "world_shown_tests.rs"]
mod shown_tests;
#[path = "world_textures.rs"]
mod textures;

use budget::Budgets;
pub use budget::WorldCost;
pub use textures::CpuTexture;

/// What the world viewer drew last, for the screen to say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorldDrawn {
    /// Instances the selection gave, and those of them the camera sees.
    pub selected: usize,
    pub seen: usize,
    pub draws: usize,
    pub models: usize,
    /// Textures on the device, and those no pack holds or that did not read.
    pub textures: usize,
    pub textures_unread: usize,
    /// The bytes of device memory the pages and the textures hold.
    pub bytes: u64,
    /// The pages of vertices and indices the models share.
    pub pages: usize,
}

#[derive(Default)]
pub(super) struct WorldGpu {
    /// What the device may hold, worked out the first frame.
    budgets: Option<Budgets>,
    /// The mode a person chose for a world; Material until one is chosen.
    mode: Option<ShadingMode>,
    /// Whether the world on screen may be drawn in Shaded: its title's programs are translated and read. Said by its panel each frame.
    pub(super) shaded_offered: bool,
    /// Whether the overlay marks what its own shader does not draw of a Shaded world.
    marks_refused: bool,
    /// The pack the frame of a Shaded world was made for, by its epoch; none while no world is drawn in Shaded.
    shaded_for: Option<u64>,
    /// Whether the world panel asked for the world this frame.
    pub(super) shown: bool,
    drawn: WorldDrawn,
    pub(super) cost: WorldCost,
    /// GTA VI's direct world viewer on the device.
    gta6: gta6::Gta6WorldGpu,
    /// A world a session feeds through the seam, drawn in the plain pass.
    pub(super) plain: plain::Plain,
    /// What the day and the install's settings give the lights of a Shaded world; none while it has no day.
    pub(super) lit_by: Option<super::world_lights::LitBy>,
    /// What the last Shaded frame of the world was lit by.
    pub(super) lights_drawn: super::world_lights::LightsDrawn,
}

impl RenderBridge {
    /// The mode a person chose for a world: Material until one is chosen.
    pub fn world_mode(&self) -> ShadingMode {
        self.world.mode.unwrap_or(ShadingMode::Material)
    }

    /// The plain mode a world is drawn in where it is not drawn in Shaded: the one chosen, and Material where Shaded was.
    pub(super) fn world_plain_mode(&self) -> ShadingMode {
        match self.world_mode() {
            ShadingMode::Shaded => ShadingMode::Material,
            plain => plain,
        }
    }

    /// Draw a world in `mode` from the next frame on; a mode a world has no drawing for is not taken, and Shaded only where the world on screen is offered it.
    pub fn set_world_mode(&mut self, mode: ShadingMode) {
        let plain = matches!(mode, ShadingMode::Solid | ShadingMode::Material);
        let shaded = mode == ShadingMode::Shaded && self.world_shaded_drawable();
        if plain || shaded || (mode == ShadingMode::Wireframe && self.world_wireframes()) {
            self.world.mode = Some(mode);
        }
    }

    /// Say whether the world on screen may be drawn in Shaded, which its panel knows by its title: asked each frame, and forgotten by the next.
    pub fn offer_world_shaded(&mut self, offered: bool) {
        self.world.shaded_offered = offered;
    }

    /// Whether a frame of the world on screen can be drawn by the game's own programs: its panel offers it and a pack of them is read.
    pub fn world_shaded_drawable(&self) -> bool {
        self.world.shaded_offered && self.game_scene.pack.is_some()
    }

    /// Whether the world is drawn in Shaded this frame: a person chose it and it can be.
    pub fn world_shaded(&self) -> bool {
        self.world.mode == Some(ShadingMode::Shaded) && self.world_shaded_drawable()
    }

    /// Mark, over a Shaded frame of the world, what the game's default shader drew in place of its own and what was not drawn, or mark nothing.
    pub fn mark_world_refusals(&mut self, marked: bool) {
        self.renderer.set_world_refusals_marked(marked);
        self.world.marks_refused = marked;
    }

    /// Whether the overlay marks what its own shader does not draw of a Shaded world.
    pub fn world_refusals_marked(&self) -> bool {
        self.world.marks_refused
    }

    /// How many pipelines the Shaded frames of the world still wait for: what one of them draws is left out until it comes.
    pub fn world_shaded_waiting(&self) -> usize {
        let report = self
            .renderer
            .world_fed_report()
            .filter(|_| self.world_shaded());
        report.map_or(0, |report| report.pipelines.building())
    }

    /// What the last Shaded frame of the world drew by the game's own programs and left out; none where it is not drawn by them.
    pub fn world_shaded_report(&self) -> Option<or_renderer::world::FedReport> {
        let report = self
            .renderer
            .world_fed_report()
            .filter(|_| self.world_shaded());
        report.cloned()
    }

    /// Make the frame of the game's own programs ready for a world where `shaded`, with no drawable's surfaces in it, and give it back to a drawable's viewport where not.
    pub(super) fn frame_world_shaded(&mut self, shaded: bool) {
        let pack = self.game_scene.pack.clone().filter(|_| shaded);
        let Some(pack) = pack else {
            if self.world.shaded_for.take().is_some() {
                self.renderer.set_world_pack(&self.device, None);
                self.renderer.clear_deferred();
            }
            return;
        };
        // ⚠ A drawable's viewport drawn in the same frame prepares its own surfaces into the one frame of the game's programs: they are no part of a world, and the frame is made empty again.
        let of_a_drawable = self.game_scene.key.is_some() || self.dressed.held.game_key.is_some();
        let made = self.world.shaded_for == Some(self.game_scene.pack_epoch);
        if made && self.renderer.has_deferred() && !of_a_drawable {
            return;
        }
        // What a drawable's viewport prepared is not the world's: its own path makes it again when it is shown.
        self.drop_game_scene();
        let made = self
            .renderer
            .prepare_deferred(&self.device, &self.queue, &pack, &[]);
        match made {
            Ok(_) => {
                self.renderer.set_world_pack(&self.device, Some(pack));
                self.world.shaded_for = Some(self.game_scene.pack_epoch);
            }
            Err(error) => {
                tracing::warn!(%error, "the frame of the game's programs did not prepare, so the world is drawn in Material");
                self.world.shaded_for = None;
                self.world.mode = Some(ShadingMode::Material);
            }
        }
    }

    /// Whether the device draws a world as a wireframe.
    pub fn world_wireframes(&self) -> bool {
        self.renderer.world_wireframes()
    }

    /// What the world viewer drew last.
    pub fn world_drawn(&self) -> WorldDrawn {
        self.world.drawn
    }

    /// What the last frame of the world cost the CPU, and what its draws ask of the device.
    pub fn world_cost(&self) -> (WorldCost, or_renderer::world::WorldCalls) {
        (self.world.cost, self.renderer.world_calls())
    }

    /// Take the world away where no panel asked for it this frame.
    pub(super) fn end_world(&mut self) {
        if !self.world.shown {
            self.frame_world_shaded(false);
        }
        if !self.world.shown && self.renderer.has_world() {
            host::hand_nothing((&mut self.renderer, &*self.device, &*self.queue));
            self.world.gta6.forget_layout();
            self.world.plain.forget_layout();
        }
    }
}
