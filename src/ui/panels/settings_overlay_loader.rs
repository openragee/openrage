//! Settings ▸ Editing ▸ Mods overlay: whether the game itself reads the overlay, and what to add when it does not.

use std::path::Path;

use or_title::game::{GameProfile, OverlayLoaderReport};

use crate::state::overlay_loader::why_unread;
use crate::state::AppState;
use crate::ui::theme;

/// What makes the active install's game read the overlay, as found in its folder, with what to add when it would not.
pub fn draw(ui: &mut egui::Ui, state: &mut AppState) {
    let Some(root) = state.prefs.active_game_root().cloned() else {
        return;
    };
    let Some(reading) = state.overlay_loader(&root) else {
        return;
    };
    let (profile, report) = (reading.profile, reading.report.clone());
    let (label, exe) = (profile.label(), profile.executable_name());

    match &report {
        Err(why) => {
            ui.label(
                egui::RichText::new(tr!(
                    "Could not look in {root} for what makes {label} read the overlay: {why}",
                    label = label,
                    why = why,
                    root = root.display()
                ))
                .weak(),
            );
        }
        Ok(report) if report.reads() => {
            let mut there: Vec<&str> = report.redirects.iter().map(|r| r.file).collect();
            there.extend(report.loader);
            ui.colored_label(
                theme::SUCCESS,
                tr!(
                    "{label} reads this overlay: {there} stands beside {exe}.",
                    label = label,
                    exe = exe,
                    there = there.join(" and ")
                ),
            );
        }
        Ok(report) => draw_what_is_missing(ui, profile, &root, report),
    }

    ui.add_space(theme::SPACING_HAIR);
    if ui
        .button(tr!("Check again"))
        .on_hover_text(tr!(
            "Look in the install folder again, after adding or removing a file there"
        ))
        .clicked()
    {
        state.recheck_overlay_loader(&root);
    }
    ui.add_space(theme::SPACING_SNUG);
}

fn draw_what_is_missing(
    ui: &mut egui::Ui,
    profile: &dyn GameProfile,
    root: &Path,
    report: &OverlayLoaderReport,
) {
    let (label, exe) = (profile.label(), profile.executable_name());
    ui.colored_label(
        theme::WARNING,
        tr!("{label} will not read this overlay.", label = label),
    );
    if let Some(why) = why_unread(profile, report) {
        ui.label(why);
    }
    if !report.for_other_titles.is_empty() {
        ui.label(
            egui::RichText::new(tr!(
                "{for_other_titles} serves another edition and does nothing for {label}.",
                label = label,
                for_other_titles = report.for_other_titles.join(" and ")
            ))
            .weak(),
        );
    }

    if report.lacks_redirect() {
        ui.add_space(theme::SPACING_TIGHT);
        ui.label(tr!(
            "Put one of these in {root}, beside {exe}:",
            exe = exe,
            root = root.display()
        ));
        for plugin in report.rules.redirects {
            ui.horizontal(|ui| {
                ui.monospace(plugin.file);
                ui.hyperlink_to(plugin.project.name, plugin.project.page);
                if plugin.loads_itself {
                    ui.label(egui::RichText::new(tr!("starts itself")).weak());
                }
            });
        }
    }
    if report.needs_loader_file() {
        ui.add_space(theme::SPACING_TIGHT);
        let lead = if report.lacks_loader() {
            tr!("Put an ASI loader")
        } else {
            tr!("Unless it starts itself, a plugin also needs an ASI loader")
        };
        ui.label(tr!(
            "{lead} named {loader_files} beside {exe}, from one of:",
            lead = lead,
            exe = exe,
            loader_files = report.rules.loader_files.join(" or ")
        ));
        ui.horizontal(|ui| {
            for project in report.rules.loader_projects {
                ui.hyperlink_to(project.name, project.page);
            }
        });
    }
    ui.add_space(theme::SPACING_TIGHT);
    ui.label(
        egui::RichText::new(tr!(
            "These are separate projects. OpenRage names and links them, and downloads, \
             bundles and installs none of them."
        ))
        .weak(),
    );
}
