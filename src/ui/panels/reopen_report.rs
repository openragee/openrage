//! The report of a reopened pack: what became of it, and the files that could not be placed with where each was kept.

use egui_extras::{Column, TableBuilder};

use crate::state::front_door::{counted, spoken};
use crate::state::workbench::ReopenReport;
use crate::state::AppState;
use crate::ui::theme;

const ROW_HEIGHT: f32 = 20.0;
/// How many notes the window lists.
const MAX_LISTED: usize = 6;

/// What a press in the window asks for.
#[derive(Default)]
struct Asked {
    open: bool,
    show: bool,
}

pub fn draw(ctx: &egui::Context, state: &mut AppState) {
    if !state.workbench.reopen.shown {
        return;
    }
    let Some(shown) = state.workbench.reopen.report().cloned() else {
        state.workbench.reopen.shown = false;
        return;
    };
    let mut open = true;
    let mut asked = Asked::default();
    egui::Window::new(tr!("Pack imported"))
        .id(egui::Id::new("reopen_report"))
        .open(&mut open)
        .collapsible(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .default_size([640.0, 420.0])
        .show(ctx, |ui| body(ui, &shown, &mut asked));
    if asked.show {
        crate::platform::shell::reveal(&shown.into);
    }
    if asked.open {
        state.open_reopened_project();
    }
    let escaped =
        ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !ctx.egui_wants_keyboard_input();
    if !open || escaped {
        state.workbench.reopen.shown = false;
    }
}

/// How many problems the report lists before it points at the Problems list for the rest.
const MAX_BROKEN: usize = 8;

/// What the rules of the Wardrobe found wrong in the pack made: a line for each, the worst first, and a clean pack says so.
fn broken(ui: &mut egui::Ui, made: &or_wardrobe::reopen::Reopened) {
    if made.broken.is_empty() {
        ui.label(
            egui::RichText::new(tr!("The Wardrobe's rules found nothing wrong in it."))
                .color(theme::SUCCESS),
        );
        return;
    }
    let worst = made
        .broken
        .iter()
        .any(|b| b.severity == or_wardrobe::rules::Severity::Error);
    ui.label(
        egui::RichText::new(tr!(
            "{count} found in it by the Wardrobe's rules; the Problems list shows them too:",
            count = counted(made.broken.len(), "problem")
        ))
        .color(if worst { theme::ERROR } else { theme::WARNING }),
    );
    let mut listed: Vec<_> = made.broken.iter().collect();
    listed.sort_by_key(|b| std::cmp::Reverse(b.severity));
    for found in listed.iter().take(MAX_BROKEN) {
        let line = match &found.garment {
            Some(garment) => format!("{garment}: {}", found.message),
            None => found.message.clone(),
        };
        let colour = match found.severity {
            or_wardrobe::rules::Severity::Error => theme::ERROR,
            _ => theme::WARNING,
        };
        ui.add(egui::Label::new(egui::RichText::new(line).small().color(colour)).wrap());
    }
    if listed.len() > MAX_BROKEN {
        ui.label(
            egui::RichText::new(tr!("and {count} more", count = listed.len() - MAX_BROKEN))
                .small()
                .color(theme::TEXT_SECONDARY),
        );
    }
}

/// `text` with its first letter in capitals, as the engine's notes start in the middle of a sentence.
fn as_a_sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn body(ui: &mut egui::Ui, shown: &ReopenReport, asked: &mut Asked) {
    let made = &shown.made;
    let file = shown
        .built
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    ui.add(
        egui::Label::new(tr!(
            "{pack} is now a project of sources: {garments} and {textures}, read from {file}.",
            file = file,
            pack = made.pack,
            garments = counted(made.garments, "garment"),
            textures = counted(made.textures, "texture")
        ))
        .wrap(),
    );
    let folder = shown.into.display().to_string();
    ui.add(egui::Label::new(egui::RichText::new(&folder).small().monospace()).truncate())
        .on_hover_text(folder);
    ui.add(
        egui::Label::new(
            egui::RichText::new(
                tr!("The pack was not changed, and this made that folder and nothing else. There is no Undo: deleting the folder takes it back."),
            )
            .small()
            .color(theme::TEXT_SECONDARY),
        )
        .wrap(),
    );
    ui.add_space(theme::SPACING_TIGHT);

    if made.unplaced.is_empty() {
        ui.label(
            egui::RichText::new(tr!("Every file of the pack was placed.")).color(theme::SUCCESS),
        );
    } else {
        ui.label(
            egui::RichText::new(tr!(
                "{count} could not be placed where it would be used:",
                count = counted(made.unplaced.len(), "file")
            ))
            .color(theme::WARNING),
        );
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .max_scroll_height(220.0)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::initial(200.0).at_least(80.0).clip(true))
            .column(Column::remainder().at_least(160.0).clip(true))
            .header(ROW_HEIGHT, |mut header| {
                for title in [tr!("File of the pack"), tr!("What became of it")] {
                    header.col(|ui| {
                        ui.label(egui::RichText::new(title).color(theme::TEXT_SECONDARY));
                    });
                }
            })
            .body(|body| {
                body.rows(ROW_HEIGHT, made.unplaced.len(), |mut row| {
                    let Some(left) = made.unplaced.get(row.index()) else {
                        return;
                    };
                    row.col(|ui| {
                        ui.label(&left.path).on_hover_text(&left.path);
                    });
                    row.col(|ui| {
                        ui.label(&left.why).on_hover_text(&left.why);
                    });
                });
            });
    }
    broken(ui, made);
    for note in made.notes.iter().take(MAX_LISTED) {
        let note = as_a_sentence(&spoken(note));
        ui.add(egui::Label::new(egui::RichText::new(note).small().color(theme::WARNING)).wrap());
    }
    ui.add_space(theme::SPACING_TIGHT);
    ui.add(
        egui::Label::new(
            egui::RichText::new(
                tr!("This reads files. A build of the project reads back what it wrote; nothing says the game loads it."),
            )
            .small()
            .color(theme::TEXT_SECONDARY),
        )
        .wrap(),
    );

    ui.add_space(theme::SPACING_DEFAULT);
    ui.horizontal(|ui| {
        if ui
            .button(tr!("Open project"))
            .on_hover_text(tr!(
                "Open the new project, here or in a new window when one is open"
            ))
            .clicked()
        {
            asked.open = true;
        }
        if ui
            .button(tr!("Reveal in the file manager"))
            .on_hover_text(tr!("Show the new project folder in the file manager"))
            .clicked()
        {
            asked.show = true;
        }
    });
}
