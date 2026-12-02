//! The Appearance page: theme, accent, interface scale and font.

use crate::state::AppState;
use crate::ui::theme;

const ACCENT_PRESETS: [(&str, [u8; 3]); 7] = [
    (
        tr_key!("Blue"),
        crate::state::AppearancePrefs::DEFAULT_ACCENT,
    ),
    (tr_key!("Teal"), [0x00, 0x99, 0x88]),
    (tr_key!("Green"), [0x3a, 0x9a, 0x3a]),
    (tr_key!("Amber"), [0xd0, 0x8a, 0x00]),
    (tr_key!("Red"), [0xd0, 0x3a, 0x3a]),
    (tr_key!("Purple"), [0x86, 0x4c, 0xd8]),
    (tr_key!("Pink"), [0xd0, 0x4a, 0x9a]),
];

/// The Language row: System default, then each language in its own words; the choice applies from the next frame.
fn language_choice(ui: &mut egui::Ui, state: &mut AppState) {
    let mut chosen = state.prefs.language.clone();
    let system = crate::i18n::system_default();
    let shown = match &chosen {
        Some(code) => crate::i18n::languages()
            .iter()
            .find(|l| l.code.eq_ignore_ascii_case(code))
            .map_or_else(|| code.clone(), |l| l.name.clone()),
        None => tr!("System default ({language})", language = system.name),
    };
    let combo = egui::ComboBox::from_id_salt("appearance_language")
        .selected_text(shown)
        .show_ui(ui, |ui| {
            ui.selectable_value(
                &mut chosen,
                None,
                tr!("System default ({language})", language = system.name),
            );
            for language in crate::i18n::languages() {
                ui.selectable_value(
                    &mut chosen,
                    Some(language.code.clone()),
                    language.name.as_str(),
                );
            }
        });
    crate::ui::accessible_name::named(combo.response, tr!("Language")).on_hover_text(tr!(
        "The language of the menus, screens and messages. System default follows the language Windows shows; a language is a file in the languages folder of the configuration."
    ));
    if chosen != state.prefs.language {
        state.set_language(chosen);
    }
}

pub fn draw_appearance_page(ui: &mut egui::Ui, state: &mut AppState) {
    use crate::state::ThemeChoice;

    ui.heading(tr!("Appearance"));
    ui.add_space(theme::SPACING_HAIR);
    ui.label(
        egui::RichText::new(tr!(
            "Applies to every window at once and is remembered across launches. The \
             3D viewport keeps its own dark background."
        ))
        .small()
        .weak(),
    );
    ui.add_space(theme::SPACING_DEFAULT);

    let mut next = state.prefs.appearance.clone();

    egui::Grid::new("appearance_grid")
        .num_columns(2)
        .spacing([16.0, 10.0])
        .show(ui, |ui| {
            ui.label(tr!("Theme"));
            ui.horizontal(|ui| {
                for choice in ThemeChoice::ALL {
                    ui.radio_value(&mut next.theme, choice, choice.label());
                }
            });
            ui.end_row();

            ui.label(tr!("Accent"));
            ui.horizontal(|ui| {
                for (name, rgb) in ACCENT_PRESETS {
                    let colour = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                    let selected = next.accent == rgb;
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click());
                    ui.painter().rect_filled(rect, theme::RADIUS_SMALL, colour);
                    if selected {
                        ui.painter().rect_stroke(
                            rect.expand(2.0),
                            5.0,
                            egui::Stroke::new(2.0_f32, theme::TEXT_PRIMARY),
                            egui::StrokeKind::Outside,
                        );
                    }
                    if response.on_hover_text(crate::i18n::tr(name)).clicked() {
                        next.accent = rgb;
                    }
                }
                ui.add_space(theme::SPACING_SNUG);
                let any = ui.color_edit_button_srgb(&mut next.accent);
                crate::ui::accessible_name::named(any, tr!("Any accent colour"))
                    .on_hover_text(tr!("Any colour"));
            });
            ui.end_row();

            ui.label(tr!("Interface scale"));
            let scale = egui::ComboBox::from_id_salt("appearance_scale")
                .selected_text(format!("{}%", next.ui_scale_percent))
                .show_ui(ui, |ui| {
                    for step in crate::state::AppearancePrefs::SCALE_STEPS {
                        ui.selectable_value(&mut next.ui_scale_percent, step, format!("{step}%"));
                    }
                });
            crate::ui::accessible_name::named(scale.response, tr!("Interface scale"))
                .on_hover_text(tr!(
                    "On top of the scale Windows reports for this display. 100% is the \
                     display's own."
                ));
            ui.end_row();

            ui.label(tr!("Font"));
            let font = egui::ComboBox::from_id_salt("appearance_font")
                .selected_text(next.font.label())
                .show_ui(ui, |ui| {
                    for font in crate::app::gpu::available_fonts() {
                        let label = font.label();
                        ui.selectable_value(&mut next.font, font, label);
                    }
                });
            crate::ui::accessible_name::named(font.response, tr!("Font")).on_hover_text(tr!(
                "System fonts are listed only if installed. One that goes missing later \
                     falls back to the default, and the Log says so."
            ));
            ui.end_row();

            ui.label(tr!("Motion"));
            ui.checkbox(&mut next.reduce_motion, tr!("Reduce motion"))
                .on_hover_text(tr!(
                    "Sections, switches and scrolling change at once, with no animation."
                ));
            ui.end_row();

            ui.label(tr!("Language"));
            language_choice(ui, state);
            ui.end_row();
        });

    ui.add_space(theme::SPACING_LOOSE);
    if ui
        .add_enabled(
            next != crate::state::AppearancePrefs::default(),
            egui::Button::new(tr!("Restore defaults")),
        )
        .clicked()
    {
        next = crate::state::AppearancePrefs::default();
    }

    let unsaved = egui::Id::new("appearance_unsaved_while_held");
    let held = ui.input(|i| i.pointer.any_down());
    let pending = ui.data(|d| d.get_temp::<bool>(unsaved).unwrap_or(false));
    match save_step(next != state.prefs.appearance, held, pending) {
        SaveStep::Preview => {
            state.preview_appearance(next);
            ui.data_mut(|d| d.insert_temp(unsaved, true));
        }
        SaveStep::Save => {
            state.set_appearance(next);
            ui.data_mut(|d| d.remove::<bool>(unsaved));
        }
        SaveStep::SaveWhatWasPreviewed => {
            state.persist_appearance();
            ui.data_mut(|d| d.remove::<bool>(unsaved));
        }
        SaveStep::Nothing => {}
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SaveStep {
    Preview,
    Save,
    SaveWhatWasPreviewed,
    Nothing,
}

/// A colour dragged in the accent picker changes every frame, so while the
/// pointer is held a change only restyles, and `prefs.json` is written once
/// it is released.
fn save_step(changed: bool, held: bool, pending: bool) -> SaveStep {
    match (changed, held, pending) {
        (true, true, _) => SaveStep::Preview,
        (true, false, _) => SaveStep::Save,
        (false, false, true) => SaveStep::SaveWhatWasPreviewed,
        _ => SaveStep::Nothing,
    }
}
