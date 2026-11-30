//! The pills that pick a shading mode, and those of a World screen, where Shaded is offered and refused with its reason.

use or_renderer::ShadingMode;

use crate::render::RenderBridge;
use crate::ui::theme;

/// Why a world is not drawn in Shaded: no title's world is drawn by the game's own shaders.
pub(crate) fn world_shaded_refused() -> String {
    tr!("Shaded is not available for a world yet: no world is drawn by the game's own shaders")
        .to_string()
}

/// The pills of a World screen, as [`world_mode_pills`] draws them: the plain modes, Wireframe only where `wireframes`, and Shaded offered but refused with its reason.
pub(crate) fn world_pills(wireframes: bool) -> Vec<ModePill> {
    let wireframe = match wireframes {
        true => tr!("Wireframe"),
        false => tr!("This graphics device cannot draw a world as a wireframe"),
    };
    vec![
        (ShadingMode::Wireframe, wireframe.to_string(), wireframes),
        (ShadingMode::Solid, tr!("Solid").to_string(), true),
        (ShadingMode::Material, tr!("Material").to_string(), true),
        (ShadingMode::Shaded, world_shaded_refused(), false),
    ]
}

/// The pills that pick the mode a world is drawn in, where a drawable's viewport has its own; the one clicked.
pub(crate) fn world_mode_pills(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    bridge: &mut RenderBridge,
) -> Option<ShadingMode> {
    let pills = world_pills(bridge.world_wireframes());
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
    fn a_world_is_offered_the_four_modes_and_shaded_is_refused_with_its_reason() {
        let pills = world_pills(true);
        let modes: Vec<ShadingMode> = pills.iter().map(|pill| pill.0).collect();
        use ShadingMode::{Material, Shaded, Solid, Wireframe};
        assert_eq!(modes, [Wireframe, Solid, Material, Shaded]);
        assert_eq!(pills[3], (Shaded, world_shaded_refused(), false));
        assert!(pills[..3].iter().all(|pill| pill.2));
        // A click on a plain mode chooses it, and a click on Shaded chooses nothing.
        assert_eq!(clicked(&pills, 0), Some(Wireframe));
        assert_eq!(clicked(&pills, 1), Some(Solid));
        assert_eq!(clicked(&pills, 3), None);
        // A device that draws no triangle as lines is refused its wireframe, with the reason.
        let pills = world_pills(false);
        assert!(!pills[0].2 && pills[0].1 != tr!("Wireframe"));
        assert_eq!(clicked(&pills, 0), None);
    }
}
