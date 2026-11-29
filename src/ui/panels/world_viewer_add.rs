//! The Add row of the World panel's Selection section: a model's name answered from the game's models as it is typed, the models
//! it lists with a choice by the keyboard, and the button that copies what is picked.

use super::world_viewer_plain::{warned, Asked};
use crate::state::workbench::{Suggested, WorldAdd};
use crate::ui::accessible_name::named;
use crate::ui::theme;

/// What the field is known to egui by, so the arrows are its own while it holds the keyboard.
const FIELD: &str = "world_add_field";

/// A model as a row of the list: its name, or its hash where no file of the game names it.
pub(super) fn row_text((hash, name): &Suggested) -> String {
    match name {
        Some(name) => name.clone(),
        None => format!("0x{hash:08X}"),
    }
}

/// The Add row: the field, the models `listed` under it, and Duplicate for what is `picked` with the key `copy_key` says it is on; greyed with the reason where `refused` gives one.
pub(super) fn add(
    ui: &mut egui::Ui,
    add: &mut WorldAdd,
    listed: &[Suggested],
    refused: Option<&str>,
    picked: bool,
    copy_key: Option<&str>,
) -> Option<Asked> {
    let mut asked = None;
    add.chosen = add.chosen.min(listed.len().saturating_sub(1));
    let id = egui::Id::new(FIELD);
    ui.add_enabled_ui(refused.is_none(), |ui| {
        // ⚠ Before the field is drawn: an arrow egui still holds would move the keyboard to the widget beside it.
        if ui.memory(|memory| memory.has_focus(id)) {
            let pressed = |ui: &mut egui::Ui, key: egui::Key| {
                ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key))
            };
            if pressed(ui, egui::Key::ArrowDown) && add.chosen + 1 < listed.len() {
                add.chosen += 1;
            }
            if pressed(ui, egui::Key::ArrowUp) {
                add.chosen = add.chosen.saturating_sub(1);
            }
        }
        ui.horizontal(|ui| {
            ui.label(tr!("Add"));
            let field = egui::TextEdit::singleline(&mut add.text)
                .id(id)
                .hint_text(tr!("A model's name, or its hash"))
                .desired_width(f32::INFINITY);
            let field = named(
                ui.add(field),
                tr!("The model to add where the centre of the view meets the world: the arrows choose among the models listed, and Enter adds the one chosen, as one step of Undo"),
            );
            if field.changed() {
                add.chosen = 0;
            }
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if let (true, Some(model)) = (entered, listed.get(add.chosen)) {
                asked = Some(Asked::Add(model.clone()));
                field.request_focus();
            }
        });
        for (at, model) in listed.iter().enumerate() {
            let row = ui.selectable_label(at == add.chosen, row_text(model));
            if row.clicked() {
                asked = Some(Asked::Add(model.clone()));
            }
        }
        if listed.is_empty() && !add.text.trim().is_empty() {
            ui.label(
                egui::RichText::new(tr!("No model of the game is called that"))
                    .color(theme::TEXT_SECONDARY),
            );
        }
        let hover = tr!(
            "Puts a copy of the object beside it, in the project's map of added objects, as one step of Undo"
        );
        let hover = match copy_key {
            Some(key) => format!("{hover} ({key})"),
            None => hover.to_string(),
        };
        let copy = ui
            .add_enabled(picked, egui::Button::new(tr!("Duplicate")))
            .on_hover_text(hover);
        if copy.clicked() {
            asked = Some(Asked::Duplicate);
        }
    });
    if add.pending() {
        ui.label(
            egui::RichText::new(tr!(
                "Waiting for where the centre of the view meets the world…"
            ))
            .color(theme::TEXT_SECONDARY),
        );
    }
    match refused {
        Some(why) => warned(ui, why),
        None => {
            ui.label(
                egui::RichText::new(tr!(
                    "An added object goes into a map of the project's own, which a build for a FiveM server ships in a resource its manifest declares a map"
                ))
                .color(theme::TEXT_SECONDARY),
            );
        }
    }
    asked
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame of the Add row over `listed`, with `events` as what the keyboard did, and what it asked.
    // A key is pressed and let go within the frame: egui reads a second press of a key never let go as the first repeating.
    fn frame(
        ctx: &egui::Context,
        adding: &mut WorldAdd,
        listed: &[Suggested],
        events: Vec<egui::Event>,
    ) -> Option<Asked> {
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut asked = None;
        let _ = ctx.run_ui(input, |ui| {
            asked = add(ui, adding, listed, None, false, None);
        });
        asked
    }

    fn key(key: egui::Key) -> Vec<egui::Event> {
        let event = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        vec![event(true), event(false)]
    }

    #[test]
    fn the_arrows_choose_among_the_models_listed_and_enter_adds_the_one_chosen() {
        let ctx = egui::Context::default();
        let mut adding = WorldAdd::default();
        let listed = [(1, Some("a_one".to_owned())), (2, None), (3, None)];
        // An arrow is the field's only while it holds the keyboard.
        frame(&ctx, &mut adding, &listed, Vec::new());
        frame(&ctx, &mut adding, &listed, key(egui::Key::ArrowDown));
        assert_eq!(adding.chosen, 0);

        ctx.memory_mut(|memory| memory.request_focus(egui::Id::new(FIELD)));
        frame(&ctx, &mut adding, &listed, Vec::new());
        for stands in [1, 2, 2] {
            let asked = frame(&ctx, &mut adding, &listed, key(egui::Key::ArrowDown));
            assert!(asked.is_none());
            assert_eq!(adding.chosen, stands, "the choice stops at the last listed");
        }
        frame(&ctx, &mut adding, &listed, key(egui::Key::ArrowUp));
        assert_eq!(adding.chosen, 1);
        // The arrows left the keyboard with the field, so Enter is the field's.
        let asked = frame(&ctx, &mut adding, &listed, key(egui::Key::Enter));
        let Some(Asked::Add(model)) = asked else {
            panic!("Enter added nothing");
        };
        assert_eq!(model, (2, None));

        // A list that grew shorter holds the choice inside it.
        frame(&ctx, &mut adding, &listed[..1], Vec::new());
        assert_eq!(adding.chosen, 0);
    }
}
