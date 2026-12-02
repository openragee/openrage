//! What the World panel says of a GTA V world a person chose to see in Shaded: what the frame of the game's own shaders drew, what it left out, what is fed as the game feeds it, what is not fed yet, and what no note or file verifies.

use or_renderer::ShadingMode;

use super::plain::{said, warned};
use crate::render::RenderBridge;
use crate::state::prefs::Game;

/// What the panel says of a world a person chose to see in Shaded.
pub(super) struct Shaded {
    /// Whether this world may be drawn in Shaded, or why not.
    offered: super::super::viewport::mode_pills::WorldShaded,
    /// What the last frame drew by the game's own shaders and left out; none where it is drawn in Material.
    report: Option<or_renderer::world::FedReport>,
    /// Whether the overlay marks what its own shader does not draw.
    marked: bool,
    /// How many of the entities the frame was handed ask the time cycle for their ambient light, and are drawn at one.
    asking: usize,
    /// What the frame drew of the water and the fog.
    water: super::water::Water,
    /// What the frame was lit by.
    lights: crate::render::LightsDrawn,
    /// Whether the frame's exposure is measured by the game's passes, and whether the game's composite pass maps it to the screen.
    post: (bool, bool),
}

/// The most reasons the Shaded section lists.
const MOST_REASONS: usize = 6;

impl Shaded {
    /// What `bridge` drew of the world of `game` where a person chose Shaded, the bake of its pack being as far as `pack_status` says; none in any other mode.
    pub(super) fn seen(bridge: &RenderBridge, game: Game, pack_status: &str) -> Option<Self> {
        if bridge.world_mode() != ShadingMode::Shaded {
            return None;
        }
        let pack_read = bridge.game_shaders_available();
        Some(Self {
            offered: super::super::viewport::mode_pills::gta5_world_shaded(
                game,
                pack_read,
                pack_status,
            ),
            report: bridge.world_shaded_report(),
            marked: bridge.world_refusals_marked(),
            asking: bridge.world_asking_the_cycle(),
            water: super::water::Water::seen(bridge),
            lights: bridge.world_lights_drawn().unwrap_or_default(),
            post: bridge.world_post_chain(),
        })
    }

    /// Say what the frame drew by the game's own shaders, what it left out and what is not fed yet; the new setting of the marks where a person switched them.
    pub(super) fn section(&self, ui: &mut egui::Ui) -> Option<bool> {
        section(ui, self)
    }
}

fn section(ui: &mut egui::Ui, shaded: &Shaded) -> Option<bool> {
    ui.strong(tr!("Shaded"));
    let Some(report) = &shaded.report else {
        // The frame is Material, and says why.
        match &shaded.offered {
            Err(why) => warned(ui, why),
            Ok(()) => warned(
                ui,
                tr!("Drawn in Material: no pack of the game's shaders is read"),
            ),
        }
        return None;
    };
    let meshes = |listed: &std::collections::BTreeMap<(String, String), usize>| {
        listed.values().sum::<usize>()
    };
    said(
        ui,
        &tr!(
            "{own} meshes are drawn by their own shader, {stood_in} by the game's default shader, and {left} are not drawn",
            own = report.own,
            stood_in = meshes(&report.by_default),
            left = meshes(&report.refused)
        ),
    );
    // Each effect that is not drawn by its own shader, with the reason as the renderer gives it.
    let reasons = report.by_default.iter().chain(&report.refused);
    for ((effect, why), count) in reasons.take(MOST_REASONS) {
        said(ui, &format!("{effect}: {why} ({count})"));
    }
    if report.own_decals + report.own_forward + report.own_water > 0 {
        said(
            ui,
            &tr!(
                "Of those drawn by their own shader, {decals} are decals laid over the surfaces, {blended} blend over the lit frame and {water} are the water of a river, a pool or a fountain",
                decals = report.own_decals,
                blended = report.own_forward,
                water = report.own_water
            ),
        );
    }
    let later: usize = report.not_drawn_yet.values().sum();
    if later > 0 {
        said(
            ui,
            &tr!(
                "{count} meshes of what blends by a copy of the frame are not drawn yet",
                count = later
            ),
        );
    }
    let building = report.pipelines.building();
    if building > 0 {
        said(
            ui,
            &tr!("{count} shaders are still being built", count = building),
        );
    }
    let mut marked = shaded.marked;
    let switched = ui
        .checkbox(&mut marked, tr!("Mark what its own shader does not draw"))
        .changed();
    shaded.water.section(ui);
    if report.batch_draws > 0 || !report.batches_not_drawn.is_empty() {
        said(
            ui,
            &tr!(
                "{draws} draws of grass lists by the game's grass shader place {tufts} tufts, one draw for every tuft of a list; {left} meshes of grass lists are not drawn",
                draws = report.batch_draws,
                tufts = report.batch_instances,
                left = meshes(&report.batches_not_drawn)
            ),
        );
    }
    said(
        ui,
        tr!("Fed as the game feeds it: each entity's ambient light where its file states it, its fade, its tint, its interior flag, the clock, the sun's shadow, how wet its weather leaves the world, and the wind its weather blows on its trees and its grass"),
    );
    said(
        ui,
        &tr!(
            "Not fed yet, and drawn as for one model alone: the ambient light of {count} entities that ask the time cycle for it",
            count = shaded.asking
        ),
    );
    said(
        ui,
        tr!("Not fed to the trees and the grass: the gusts and the turns of the wind, which blows as its weather's least from where the game's begins; what a passing car or a foot stirs; and the thinning and the shrinking of grass with distance, which the game works out by a compute pass that is not run"),
    );
    said(
        ui,
        tr!("A stated limit: the grass the game scatters over the ground at run time is not drawn"),
    );
    said(
        ui,
        tr!("Not drawn in the sky: the cloud hats, whose list and keyframes are read and whose layers no pass draws yet. What a surface reflects is the sky alone, with nothing of the world in it"),
    );
    match shaded.post {
        (true, true) => said(
            ui,
            tr!("The exposure is measured from the lit frame by the game's own passes, and the frame is mapped to the screen by the game's composite pass, which adds the bloom and the day's vignette"),
        ),
        (true, false) => said(
            ui,
            tr!("The exposure is measured from the lit frame by the game's own passes; the frame is mapped to the screen by the game's simple pass"),
        ),
        (false, _) => said(
            ui,
            tr!("The exposure is the one worked out for the day's light, as for one model alone: nothing is measured"),
        ),
    }
    said(
        ui,
        tr!("Not fed to the pass that maps the frame: the blur of what lies far, the rays of the sun, what the lens leaves on the picture and the film's noise. The exposure follows the last frame's by one frame's time, where the game takes the mean of thirty"),
    );
    let lit = &shaded.lights;
    said(
        ui,
        &tr!(
            "Lit by {drawn} lights, each by the game's own pass for its shape: {models} lights of models and {far} far lights of maps are lit, {given_way} far lights gave way to a model's light, {capped} are past the most a frame draws, and {glows} glows are drawn about their sources",
            drawn = lit.drawn,
            models = lit.of_models,
            far = lit.far,
            given_way = lit.given_way,
            capped = lit.past_the_cap,
            glows = lit.glows
        ),
    );
    said(
        ui,
        tr!("Not fed to the lights: what a light's flags state, its flashing, its shadow, the lights an archetype's own file gives it, the glow of a far light, and the far lights seen from afar as sprites; no light lights what blends"),
    );
    said(
        ui,
        tr!("Not fed to what blends: the fog's rays and the lights of a model; it takes the day's fog by its own shader, as what is opaque takes it from the pass over depth"),
    );
    said(
        ui,
        &tr!(
            "{count} meshes of far tree cards are left out: their materials state no alpha to cut under, and the frame has neither the coverage by alpha nor the sub-sampled alpha that cuts them in the game",
            count = meshes(&report.left_out)
        ),
    );
    // ⚠ A frame can be right by every check here and still differ from the game in these four: only a capture of the running game's constants settles them.
    warned(
        ui,
        tr!("Unverified, as no note or file states the game's rule: the path of the sun and the moon, the blend of two weathers with a region, the order of modifiers, and how the fog and sky variables are mapped"),
    );
    warned(
        ui,
        tr!("Unverified as well: which forward shader the game picks by the number of lights that reach a surface; the one for no light is drawn"),
    );
    warned(
        ui,
        tr!("Unverified of the lights: what the colour bytes of a far light count in, that a far light's reach is scaled as a model's light's is out of doors, how wide a glow is drawn for its stated size, and how the depth is read about it"),
    );
    warned(
        ui,
        tr!("Unverified of the trees and the grass: which way each shared turn of a tuft runs about the upright, and the height of the water under a tree, taken from the level's water file where the game asks a map of its own"),
    );
    switched.then_some(marked)
}
