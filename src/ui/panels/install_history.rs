//! The Install history panel: every write OpenRage made into the active install, newest first, with
//! Undo for the newest and Undo back to here for any.

use egui_phosphor::regular as ph;
use or_project::install_journal::StepId;

use crate::state::AppState;
use crate::ui::theme;

pub fn draw(ui: &mut egui::Ui, state: &mut AppState) {
    let root = state.prefs.active_game_root().cloned();
    let Some(root) = root else {
        theme::empty_message(
            ui,
            tr!("Choose a game install to see what OpenRage wrote into it"),
        );
        return;
    };
    if state.bg.mod_manager.history.as_ref().map(|h| &h.root) != Some(&root) {
        state.refresh_install_history();
    }
    let Some(history) = state.bg.mod_manager.history.clone() else {
        return;
    };

    let mut asked: Option<Option<StepId>> = None;
    let mut refresh = false;
    ui.horizontal(|ui| {
        if ui
            .button(tr!("{icon} Refresh", icon = ph::ARROW_CLOCKWISE))
            .on_hover_text(tr!("Read the install's journal again"))
            .clicked()
        {
            refresh = true;
        }
        let has_steps = history.steps.as_ref().is_ok_and(|s| !s.is_empty());
        if ui
            .add_enabled(
                has_steps,
                egui::Button::new(tr!("{icon} Undo", icon = ph::ARROW_COUNTER_CLOCKWISE)),
            )
            .on_hover_text(tr!("Put back the newest step"))
            .clicked()
        {
            asked = Some(None);
        }
    });
    let steps = match &history.steps {
        Ok(steps) => steps,
        Err(why) => {
            ui.label(egui::RichText::new(why).color(theme::WARNING));
            if refresh {
                state.refresh_install_history();
            }
            return;
        }
    };
    if steps.is_empty() {
        theme::empty_message(
            ui,
            tr!("OpenRage has written nothing into this install yet"),
        );
    }
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for step in steps.iter().rev() {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("{}.", step.id)).monospace());
                    ui.label(egui::RichText::new(&step.label).strong());
                    ui.label(egui::RichText::new(step.kind.word()).color(theme::ACCENT_TEXT));
                    let when =
                        std::time::UNIX_EPOCH + std::time::Duration::from_secs(step.when_unix);
                    ui.label(
                        egui::RichText::new(crate::state::prefs::ago(when))
                            .color(theme::TEXT_SECONDARY),
                    );
                    match step.not_undoable() {
                        Some(why) => {
                            ui.label(
                                egui::RichText::new(tr!("not undoable here"))
                                    .color(theme::TEXT_DISABLED),
                            )
                            .on_hover_text(why);
                        }
                        None => {
                            if ui
                                .small_button(tr!("Undo back to here"))
                                .on_hover_text(tr!(
                                    "Put back this step and every step after it, newest first"
                                ))
                                .clicked()
                            {
                                asked = Some(Some(step.id));
                            }
                        }
                    }
                });
                for path in &step.paths {
                    let text = path
                        .strip_prefix(&root)
                        .unwrap_or(path)
                        .display()
                        .to_string();
                    ui.label(
                        egui::RichText::new(text)
                            .monospace()
                            .small()
                            .color(theme::TEXT_SECONDARY),
                    );
                }
                ui.add_space(theme::SPACING_TIGHT);
            }
        });

    if refresh {
        state.refresh_install_history();
    }
    if let Some(to) = asked {
        state.undo_install_steps(to);
    }
}
