//! The pills that pick a shading mode, and those of a World screen, where Shaded is offered for a world the game's own shaders draw and refused with its reason for any other.

use or_renderer::ShadingMode;

use crate::render::RenderBridge;
use crate::state::prefs::Game;
use crate::ui::theme;

/// Whether a World screen may draw its world in Shaded, or why not.
pub(crate) type WorldShaded = Result<(), String>;

/// Why the GTA VI world is not drawn in Shaded: its own programs are not run for a world.
pub(crate) fn gta6_world_shaded_refused() -> String {
    tr!("Shaded is not available for the GTA VI world yet: its own programs are not run for a world")
        .to_string()
}

/// Whether the world of GTA V's edition `game` may be drawn in Shaded: the Legacy game's once a pack of its shaders is read, `pack_read`, and the bake's `status` says how far that is where it is not.
pub(crate) fn gta5_world_shaded(game: Game, pack_read: bool, status: &str) -> WorldShaded {
    match (game, pack_read) {
        (Game::GtaVLegacy, true) => Ok(()),
        (Game::GtaVLegacy, false) => Err(tr!(
            "Shaded is offered once the game's shaders are translated from this install ({status})",
            status = status
        )
        .to_string()),
        _ => Err(tr!(
            "Shaded is not available for GTA V Enhanced yet: no Enhanced program is translated"
        )
        .to_string()),
    }
}

/// The pills of a World screen, as [`world_mode_pills`] draws them: the plain modes, Wireframe only where `wireframes`, and Shaded offered where `shaded` says so and refused with its reason where not.
pub(crate) fn world_pills(wireframes: bool, shaded: &WorldShaded) -> Vec<ModePill> {
    let wireframe = match wireframes {
        true => tr!("Wireframe"),
        false => tr!("This graphics device cannot draw a world as a wireframe"),
    };
    let shaded_says = match shaded {
        Ok(()) => tr!("Shaded: the world drawn by the game's own shaders").to_string(),
        Err(why) => why.clone(),
    };
    vec![
        (ShadingMode::Wireframe, wireframe.to_string(), wireframes),
        (ShadingMode::Solid, tr!("Solid").to_string(), true),
        (ShadingMode::Material, tr!("Material").to_string(), true),
        (ShadingMode::Shaded, shaded_says, shaded.is_ok()),
    ]
}

/// The pills that pick the mode a world is drawn in, where a drawable's viewport has its own; the one clicked.
// ⚠ The mode a person chose stays lit though the world is drawn in another: a world chosen Shaded whose pack is withheld is drawn in Material, and its panel says so.
pub(crate) fn world_mode_pills(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    bridge: &mut RenderBridge,
    shaded: &WorldShaded,
) -> Option<ShadingMode> {
    let pills = world_pills(bridge.world_wireframes(), shaded);
    let chosen = mode_pills(ui, rect, bridge.world_mode(), &pills);
    if let Some(mode) = chosen {
        bridge.set_world_mode(mode);
    }
    chosen
}

const PILL_W: f32 = 28.0;
const PILL_GAP: f32 = 2.0;

/// A pill: its mode, what its tooltip says, and whether it can be chosen.
pub(crate) type ModePill = (ShadingMode, String, bool);

/// Draw `pills` at the top right of `rect`, the one of `active` lit; the mode of the one clicked, which is never one that cannot be chosen.
pub(super) fn mode_pills(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    active: ShadingMode,
    pills: &[ModePill],
) -> Option<ShadingMode> {
    const ROUNDING: f32 = 11.0;

    let total_w = PILL_W * pills.len() as f32 + PILL_GAP * (pills.len() as f32 - 1.0);
    let row_origin = egui::pos2(rect.right() - 8.0 - total_w, rect.top() + 8.0);
    let row_rect = egui::Rect::from_min_size(
        row_origin,
        egui::vec2(total_w, super::viewport::SHADING_PILL_H),
    );

    ui.painter()
        .rect_filled(row_rect.expand(4.0), ROUNDING + 2.0, theme::overlay_bg());

    let mut chosen = None;
    for (i, (mode, tooltip, enabled)) in pills.iter().enumerate() {
        let x = row_origin.x + i as f32 * (PILL_W + PILL_GAP);
        let pill_rect = egui::Rect::from_min_size(
            egui::pos2(x, row_origin.y),
            egui::vec2(PILL_W, super::viewport::SHADING_PILL_H),
        );
        let id = ui.id().with(("shading_pill", *mode as u8));
        let sense = match enabled {
            true => egui::Sense::click(),
            false => egui::Sense::hover(),
        };
        let resp = ui.interact(pill_rect, id, sense);

        let is_active = active == *mode;
        let bg = if is_active {
            theme::ACCENT.get()
        } else if resp.hovered() && *enabled {
            theme::BG_L2.gamma_multiply(1.4)
        } else {
            theme::BG_L2.get()
        };
        let fg = if is_active {
            theme::ON_ACCENT.get()
        } else if *enabled {
            theme::TEXT_PRIMARY.get()
        } else {
            theme::TEXT_DISABLED.get().gamma_multiply(0.5)
        };

        ui.painter().rect_filled(pill_rect, ROUNDING, bg);
        if !is_active {
            ui.painter().rect_stroke(
                pill_rect,
                ROUNDING,
                egui::Stroke::new(1.0_f32, theme::BORDER),
                egui::StrokeKind::Inside,
            );
        }

        super::viewport::draw_shading_icon(ui.painter(), pill_rect.center(), *mode, fg);

        if resp.clicked() && *enabled {
            chosen = Some(*mode);
        }
        let _ = resp.on_hover_text(tooltip.as_str());
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mode chosen by a click on pill `at` of `pills`, drawn at the top right of a screen.
    fn clicked(pills: &[ModePill], at: usize) -> Option<ShadingMode> {
        let ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
        let count = pills.len() as f32;
        let left = rect.right() - 8.0 - (PILL_W * count + PILL_GAP * (count - 1.0));
        let pos = egui::pos2(
            left + at as f32 * (PILL_W + PILL_GAP) + PILL_W / 2.0,
            rect.top() + 8.0 + super::super::viewport::SHADING_PILL_H / 2.0,
        );
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let frames = [
            vec![egui::Event::PointerMoved(pos)],
            vec![button(true)],
            vec![button(false)],
            Vec::new(),
        ];
        let mut chosen = None;
        for events in frames {
            let input = egui::RawInput {
                screen_rect: Some(rect),
                events,
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                chosen = chosen.or(mode_pills(ui, rect, ShadingMode::Material, pills));
            });
        }
        chosen
    }

    #[test]
    fn a_world_is_offered_the_four_modes_and_shaded_is_refused_with_its_reason_where_no_game_program_draws_it(
    ) {
        let refused = Err(gta6_world_shaded_refused());
        let pills = world_pills(true, &refused);
        let modes: Vec<ShadingMode> = pills.iter().map(|pill| pill.0).collect();
        use ShadingMode::{Material, Shaded, Solid, Wireframe};
        assert_eq!(modes, [Wireframe, Solid, Material, Shaded]);
        assert_eq!(pills[3], (Shaded, gta6_world_shaded_refused(), false));
        assert!(pills[..3].iter().all(|pill| pill.2));
        // A click on a plain mode chooses it, and a click on Shaded chooses nothing.
        assert_eq!(clicked(&pills, 0), Some(Wireframe));
        assert_eq!(clicked(&pills, 1), Some(Solid));
        assert_eq!(clicked(&pills, 3), None);
        // A device that draws no triangle as lines is refused its wireframe, with the reason.
        let pills = world_pills(false, &refused);
        assert!(!pills[0].2 && pills[0].1 != tr!("Wireframe"));
        assert_eq!(clicked(&pills, 0), None);
    }

    #[test]
    fn shaded_is_offered_for_the_legacy_world_once_a_pack_is_read_and_refused_with_its_reason_until_then(
    ) {
        use ShadingMode::Shaded;
        // The Legacy game's world with its pack read: the pill is enabled, and a click chooses it.
        let offered = gta5_world_shaded(Game::GtaVLegacy, true, "ready");
        assert_eq!(offered, Ok(()));
        let pills = world_pills(true, &offered);
        assert!(pills[3].2);
        assert_eq!(clicked(&pills, 3), Some(Shaded));
        // With no pack the pill is disabled and says how far the bake is.
        let baking = gta5_world_shaded(Game::GtaVLegacy, false, "12 of 4970");
        let why = baking.clone().expect_err("no pack is read");
        assert!(why.contains("12 of 4970"), "{why}");
        let pills = world_pills(true, &baking);
        assert_eq!((pills[3].1.as_str(), pills[3].2), (why.as_str(), false));
        assert_eq!(clicked(&pills, 3), None);
        // The Enhanced game's is refused whether a pack is read or not, with another reason, and so is GTA VI's.
        for pack_read in [false, true] {
            let enhanced = gta5_world_shaded(Game::GtaVEnhanced, pack_read, "ready");
            let said = enhanced.expect_err("no Enhanced program is translated");
            assert!(said != why && said != gta6_world_shaded_refused());
        }
    }
}
