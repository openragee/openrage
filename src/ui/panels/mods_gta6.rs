//! The GTA VI part of the Mods panel: the mod packages the active install is brought to, in order,
//! the rows two of them change, a package made from the edits, and Install, which asks one
//! question before anything in the game folder is touched.

use egui_phosphor::regular as ph;

use crate::state::gta6_modding::mod_package::Gta6Mods;
use crate::state::AppState;
use crate::ui::theme;

const ABOUT: &str = "gta6_mod_package_about";
const APPLY: &str = "gta6_mod_packages_apply";

/// What the user did this frame, applied once the list is no longer borrowed.
#[derive(Default)]
struct Asked {
    make: bool,
    add: bool,
    install: bool,
    all_out: bool,
    refresh: bool,
    nudge: Option<(usize, bool)>,
    drop: Option<usize>,
    drop_unread: Option<usize>,
    compare: bool,
    open_change: Option<usize>,
}

/// The GTA VI install's packages, at the top of the Mods panel.
pub fn draw(ui: &mut egui::Ui, state: &mut AppState) {
    if state.gta6_packages_stale() {
        state.refresh_gta6_packages();
    }
    let mut asked = Asked::default();
    heading(
        ui,
        tr!("GTA VI mod packages"),
        tr!("Each package is a folder of new bodies and a mod.json naming the archive and row each replaces."),
    );
    ui.horizontal_wrapped(|ui| {
        let make = ui.button(tr!("Make a package from the edits…")).on_hover_text(tr!(
            "Write every row saved into an open GTA VI archive's tree into a package folder; nothing in the game folder is written"
        ));
        asked.make = make.clicked();
        asked.add = ui.button(tr!("Add a package folder…")).clicked();
        let install = (ui.button(tr!("Install the list…")))
            .on_hover_text(tr!("Bring the game folder to the list, after one question"));
        asked.install = install.clicked();
        let all_out = (ui.button(tr!("Take every package out…"))).on_hover_text(tr!(
            "Put back the original of every archive a package replaced, after one question"
        ));
        asked.all_out = all_out.clicked();
        let refresh = ui.button(tr!("{icon} Refresh", icon = ph::ARROW_CLOCKWISE));
        asked.refresh = refresh.clicked();
    });
    if let Some(mods) = state.panels.peek::<Gta6Mods>() {
        list(ui, mods, &mut asked);
        changes(ui, mods, &mut asked);
    }
    ui.add_space(theme::SPACING_DEFAULT);

    if asked.compare {
        state.compare_gta6_mods();
    }
    if let Some(at) = asked.open_change {
        state.open_gta6_mod_change(at);
    }
    if asked.refresh {
        state.refresh_gta6_packages();
    }
    if asked.make {
        state.ask_gta6_package();
    }
    if asked.add {
        state.pick_gta6_package();
    }
    if let Some((at, up)) = asked.nudge {
        state.move_gta6_package(at, up);
    }
    if let Some(at) = asked.drop {
        state.drop_gta6_package(at);
    }
    if let Some(at) = asked.drop_unread {
        state.drop_unread_gta6_package(at);
    }
    if asked.install || asked.all_out {
        state.ask_apply_gta6_packages(asked.all_out);
    }
}

fn heading(ui: &mut egui::Ui, title: &str, hover: &str) {
    ui.add_space(theme::SPACING_RELAXED);
    ui.label(egui::RichText::new(title).strong())
        .on_hover_text(hover);
}

fn weak(ui: &mut egui::Ui, text: &str) {
    let text = egui::RichText::new(text)
        .small()
        .color(theme::TEXT_SECONDARY);
    ui.add(egui::Label::new(text).wrap());
}

fn warn(ui: &mut egui::Ui, text: &str) {
    let text = egui::RichText::new(text).small().color(theme::WARNING);
    ui.add(egui::Label::new(text).wrap());
}

/// What is installed now, the list in order, the folders that did not read, and the conflicts.
fn list(ui: &mut egui::Ui, mods: &Gta6Mods, asked: &mut Asked) {
    match &mods.installed {
        Some(Ok(installed)) if installed.order.is_empty() => {
            weak(ui, tr!("No mod package is installed in the game folder."));
        }
        Some(Ok(installed)) => weak(
            ui,
            &tr!(
                "Installed now, in order: {packages}",
                packages = installed.order.join(", ")
            ),
        ),
        Some(Err(why)) => warn(
            ui,
            &tr!(
                "What the game folder holds installed does not read: {reason}",
                reason = why
            ),
        ),
        None => {}
    }
    if mods.packages.is_empty() && mods.unread.is_empty() {
        weak(
            ui,
            tr!("No package is in the list. Add a package folder, or make one from the edits."),
        );
    }
    let count = mods.packages.len();
    for (at, (package, folder)) in mods.packages.iter().zip(&mods.folders).enumerate() {
        ui.horizontal(|ui| {
            let up = ui.add_enabled(at > 0, egui::Button::new(ph::ARROW_UP));
            if up.on_hover_text(tr!("Earlier: it wins less")).clicked() {
                asked.nudge = Some((at, true));
            }
            let down = ui.add_enabled(at + 1 < count, egui::Button::new(ph::ARROW_DOWN));
            if down.on_hover_text(tr!("Later: it wins more")).clicked() {
                asked.nudge = Some((at, false));
            }
            ui.label(format!("{}.", at + 1));
            ui.label(egui::RichText::new(&package.name).strong());
            if !package.version.is_empty() {
                ui.label(egui::RichText::new(&package.version).color(theme::ACCENT_TEXT));
            }
            ui.label(tr_n!("{count} row", "{count} rows", package.files.len()));
            let drop = ui.small_button(ph::X).on_hover_text(tr!(
                "Take it out of the list; the game folder changes only at Install"
            ));
            if drop.clicked() {
                asked.drop = Some(at);
            }
        });
        if !package.author.is_empty() {
            weak(ui, &tr!("By {author}", author = package.author));
        }
        if !package.about.is_empty() {
            weak(ui, &package.about);
        }
        weak(ui, &folder.display().to_string());
    }
    for (at, (_, why)) in mods.unread.iter().enumerate() {
        ui.horizontal(|ui| {
            warn(ui, why);
            if ui.small_button(ph::X).clicked() {
                asked.drop_unread = Some(at);
            }
        });
    }
    if mods.conflicts.is_empty() {
        return;
    }
    heading(
        ui,
        tr!("Rows two packages change"),
        tr!("The later package in the list wins each."),
    );
    let names = crate::state::rpf9_scan::rpf9_table::resolver_if_built();
    for conflict in &mods.conflicts {
        let winner = conflict.packages.last().map_or("", String::as_str);
        let row: Vec<String> = (conflict.row.iter())
            .map(|part| shown_part(names.as_deref(), part))
            .collect();
        let said = tr!(
            "{archive}: {row} is changed by {packages}; {winner} wins",
            archive = conflict.archive,
            row = row.join(" > "),
            packages = conflict.packages.join(", "),
            winner = winner
        );
        weak(ui, &said);
    }
}

/// A row part as the names already built resolve a `hash_` part, else as it is written.
fn shown_part(names: Option<&or_io::container::rpf::NameResolver>, part: &str) -> String {
    let hash = (part.strip_prefix("hash_"))
        .filter(|hex| hex.len() == 16)
        .and_then(|hex| u64::from_str_radix(hex, 16).ok());
    hash.and_then(|hash| names?.lookup(hash))
        .map_or_else(|| part.to_owned(), str::to_owned)
}

/// The rows the installed packages changed, by package, under a button that compares them again.
fn changes(ui: &mut egui::Ui, mods: &Gta6Mods, asked: &mut Asked) {
    let installed = matches!(&mods.installed, Some(Ok(i)) if !i.order.is_empty());
    if !installed {
        return;
    }
    heading(
        ui,
        tr!("Changes"),
        tr!("Each row whose body differs from the original the installer kept, by the package that changed it."),
    );
    asked.compare = (ui.button(tr!("Compare with the kept originals")))
        .on_hover_text(tr!(
            "Read each archive the packages changed beside its kept original, as a job; nothing is written"
        ))
        .clicked();
    let Some(found) = &mods.changes else {
        return;
    };
    if found.rows.is_empty() && found.refused.is_empty() {
        weak(
            ui,
            tr!("No row differs from the originals the installer kept."),
        );
    }
    for (package, rows) in crate::state::gta6_modding::mod_package_changes::by_package(found) {
        let name = match package {
            Some(name) => name.to_owned(),
            None => tr!("Changed by a package the list does not hold").to_string(),
        };
        ui.label(egui::RichText::new(name).strong());
        for at in rows {
            let change = &found.rows[at];
            let mut line = format!("{}: {}", change.archive, change.row.join(" > "));
            if !change.kind.is_empty() {
                line = format!("{line}  ({})", change.kind);
            }
            if let Some((differ, of)) = change.differ {
                line += &format!(
                    "  {}",
                    tr!(
                        "{differ} of {total} bytes differ",
                        differ = differ,
                        total = of
                    )
                );
            }
            let row = ui.add(
                egui::Label::new(egui::RichText::new(line).small())
                    .sense(egui::Sense::click())
                    .wrap(),
            );
            let row = row.on_hover_text(tr!("Double-click to open it in the Files tree"));
            if row.double_clicked() {
                asked.open_change = Some(at);
            }
            if let Some(what) = &change.what {
                weak(ui, what);
            }
        }
    }
    for (archive, why) in &found.refused {
        warn(
            ui,
            &tr!(
                "{archive} was not compared: {reason}",
                archive = archive,
                reason = why
            ),
        );
    }
}

/// The questions the GTA VI part asks: what a package says of itself, and the one before the game folder is touched.
pub fn draw_questions(ctx: &egui::Context, state: &mut AppState) {
    draw_about(ctx, state);
    draw_apply(ctx, state);
}

fn draw_about(ctx: &egui::Context, state: &mut AppState) {
    let Some(rows) = state.panels.peek::<Gta6Mods>().and_then(|m| m.asking) else {
        return;
    };
    let mut about = state.panels.get::<Gta6Mods>().about.clone();
    let mut answer = None;
    super::question_titled(ctx, ABOUT, tr!("Make a mod package"), 480.0, |ui| {
        ui.label(tr_n!(
            "{count} edited row is written into the package, with a mod.json naming its archive and row. Only rows saved into their tree are packaged: save a document with unsaved edits into its row first.",
            "{count} edited rows are written into the package, with a mod.json naming each one's archive and row. Only rows saved into their tree are packaged: save a document with unsaved edits into its row first.",
            rows
        ));
        ui.add_space(theme::SPACING_SNUG);
        egui::Grid::new("gta6_mod_package_about_grid")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label(tr!("Name"));
                ui.text_edit_singleline(&mut about.name);
                ui.end_row();
                ui.label(tr!("Version"));
                ui.text_edit_singleline(&mut about.version);
                ui.end_row();
                ui.label(tr!("Author"));
                ui.text_edit_singleline(&mut about.author);
                ui.end_row();
                ui.label(tr!("About"));
                ui.text_edit_multiline(&mut about.about);
                ui.end_row();
            });
        ui.add_space(theme::SPACING_SNUG);
        ui.horizontal(|ui| {
            let named = !about.name.trim().is_empty();
            let make = egui::Button::new(tr!("Choose a folder and make it…"));
            if ui.add_enabled(named, make).clicked() {
                answer = Some(true);
            }
            if ui.button(tr!("Cancel")).clicked() {
                answer = Some(false);
            }
        });
    });
    if super::question_escaped(ctx, ABOUT) {
        answer = Some(false);
    }
    state.panels.get::<Gta6Mods>().about = about.clone();
    match answer {
        Some(true) => state.make_gta6_package(about),
        Some(false) => state.panels.get::<Gta6Mods>().asking = None,
        None => {}
    }
}

fn draw_apply(ctx: &egui::Context, state: &mut AppState) {
    let Some(asked) = state.gta6_apply_question().cloned() else {
        return;
    };
    let mut answer = None;
    super::question_titled(ctx, APPLY, asked.title(), 560.0, |ui| {
        for line in asked.said() {
            ui.label(line);
            ui.add_space(theme::SPACING_TIGHT);
        }
        ui.add_space(theme::SPACING_SNUG);
        ui.horizontal(|ui| {
            let go = match asked.folders.is_empty() {
                true => tr!("Take them out"),
                false => tr!("Install"),
            };
            if ui.button(go).clicked() {
                answer = Some(true);
            }
            if ui.button(tr!("Cancel")).clicked() {
                answer = Some(false);
            }
        });
    });
    if super::question_escaped(ctx, APPLY) {
        answer = Some(false);
    }
    if let Some(go) = answer {
        state.answer_gta6_apply(go);
    }
}

#[cfg(test)]
mod tests {
    use super::shown_part;

    #[test]
    fn a_hash_part_shows_the_name_the_built_names_hold_and_any_other_part_as_written() {
        let hash = or_io::gta6::hash::name_hash64(b"zq/row.meta");
        let mut names = or_io::container::rpf::NameResolver::new();
        names.insert(hash, "zq/row.meta");
        let part = format!("hash_{hash:016x}");
        assert_eq!(shown_part(Some(&names), &part), "zq/row.meta");
        assert_eq!(
            shown_part(None, &part),
            part,
            "no names built: the hash stays"
        );
        assert_eq!(shown_part(Some(&names), "hash_12"), "hash_12");
        assert_eq!(shown_part(Some(&names), "zq/other.meta"), "zq/other.meta");
    }
}
