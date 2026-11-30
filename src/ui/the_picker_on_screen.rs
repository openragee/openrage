//! The picker and the dialogs of New as a person meets them: reached and answered with the keyboard alone, drawn whole in a
//! window 800 points wide, every control named, and each answer of the question a file of elsewhere asks leaving the
//! project as it says.
//!
//! ⚠ Read through AccessKit from whole frames of the shell; the file dialogs are the stand-ins of a test build, which answer
//! with the path a case names.

use super::every_control_has_a_name_a_screen_reader_can_speak::mute;
use super::frames_of_the_shell::{key, Shell};
use super::the_wardrobe_operations_on_screen::{
    a_shell_with_two_jackets, click_on, names, put, shows, until,
};
use crate::platform::file_dialogs;
use crate::ui::commands::{self, Action};
use crate::ui::theme;

/// The narrowest window the dialogs are held to, in points.
const WINDOW: (u32, u32) = (800, 600);

fn run(shell: &mut Shell, action: Action) {
    let ctx = shell.ctx.clone();
    commands::run_action(&mut shell.state, &ctx, action);
    shell.settled_sized(WINDOW);
}

fn press(shell: &mut Shell, events: Vec<egui::Event>) {
    shell.draw_sized(WINDOW, events);
    shell.settled_sized(WINDOW);
}

/// The model the first garment names, as the pack states it.
fn model_of_first(shell: &Shell) -> String {
    (shell.state.wardrobe_pack())
        .and_then(|p| p.read.as_ref().ok())
        .and_then(|read| read.wardrobe.garments[0].model.clone())
        .unwrap()
}

/// Each of `controls` is named in the last frame and lies whole inside a window of `WINDOW` points.
fn all_inside(shell: &Shell, controls: &[&str]) {
    let window = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(WINDOW.0 as f32, WINDOW.1 as f32),
    );
    for name in controls {
        let widget = (shell.described.iter())
            .find(|w| w.name.as_deref() == Some(*name))
            .unwrap_or_else(|| panic!("nothing is named `{name}`: {:?}", names(shell)));
        assert!(
            window.contains_rect(widget.bounds),
            "`{name}` leaves a window {WINDOW:?} wide: {:?}",
            widget.bounds
        );
    }
}

#[test]
fn a_file_of_elsewhere_asks_whether_to_import_or_only_reference_and_each_answer_leaves_the_project_as_it_says(
) {
    let _serial = theme::serial();
    let dir = tempfile::tempdir().unwrap();
    let (mut shell, folder) = a_shell_with_two_jackets(dir.path());
    let before = model_of_first(&shell);
    let elsewhere = put(dir.path(), &[("another jacket.ydd", b"another jacket")]).remove(0);
    let sources = || {
        let mut found: Vec<_> = std::fs::read_dir(folder.join("models"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        found.sort();
        found
    };
    let held = sources();

    // Cancel (Escape) does neither.
    file_dialogs::answer_next(elsewhere.clone());
    run(&mut shell, Action::ReplaceModel);
    click_on(&mut shell, "Browse…");
    let title = "Only reference it";
    assert!(shows(&shell, title), "{:?}", names(&shell));
    shell.settled_sized(WINDOW);
    all_inside(
        &shell,
        &["Import into the project", "Only reference it", "Cancel"],
    );
    let mut found = std::collections::BTreeMap::new();
    mute(&shell, "the question of a file of elsewhere", &mut found);
    assert!(found.is_empty(), "{found:?}");
    press(&mut shell, vec![key(egui::Key::Escape)]);
    assert!(!shows(&shell, title), "Escape closes the question");
    assert_eq!(model_of_first(&shell), before);
    assert_eq!(sources(), held, "and imported nothing");

    // Only reference leaves the file where it is and adds no source.
    file_dialogs::answer_next(elsewhere.clone());
    run(&mut shell, Action::ReplaceModel);
    click_on(&mut shell, "Browse…");
    click_on(&mut shell, "Only reference it");
    until(&mut shell, "the reference", |s| {
        model_of_first(s).ends_with(".ref.json")
    });
    assert!(elsewhere.is_file(), "the file stays where it was");
    assert_eq!(
        sources().len(),
        held.len() + 1,
        "only the reference is added: {:?}",
        sources()
    );
    assert!(
        !sources().iter().any(|n| n.contains("another jacket")),
        "no source was made of it: {:?}",
        sources()
    );

    // Import decompiles it into a source of the project.
    file_dialogs::answer_next(elsewhere.clone());
    run(&mut shell, Action::ReplaceModel);
    click_on(&mut shell, "Browse…");
    click_on(&mut shell, "Import into the project");
    until(&mut shell, "the source", |s| {
        model_of_first(s).ends_with(".drawables.src")
    });
    assert!(
        sources().iter().any(|n| n.contains("another jacket")),
        "a source was made of it: {:?}",
        sources()
    );
}

#[test]
fn the_picker_for_a_missing_model_names_the_garment_offers_only_what_is_there_and_chooses_nothing_for_the_person(
) {
    use crate::state::workbench::{Missing, Wanting};
    let _serial = theme::serial();
    let dir = tempfile::tempdir().unwrap();
    let (mut shell, folder) = a_shell_with_two_jackets(dir.path());
    let module = shell.state.wardrobe_module_id().unwrap();
    let (garment, model) = (shell.state.wardrobe_pack())
        .and_then(|p| p.read.as_ref().ok())
        .map(|read| {
            let first = &read.wardrobe.garments[0];
            (first.id.clone(), first.model.clone().unwrap())
        })
        .unwrap();
    std::fs::remove_dir_all(folder.join(&model)).expect("the model goes missing");

    shell.state.ask_for_a_file(Wanting::Locate {
        module,
        garment,
        what: Missing::Model,
    });
    shell.settled_sized(WINDOW);

    assert!(
        shows(&shell, "Locate the model of jbib_000_u"),
        "the title says which garment it is for: {:?}",
        names(&shell)
    );
    let rows: Vec<String> = names(&shell)
        .into_iter()
        .filter(|n| n.contains("jbib_0") && n.contains(", "))
        .collect();
    assert!(
        rows.iter().any(|n| n.contains("jbib_001_u"))
            && rows.iter().all(|n| !n.contains("jbib_000_u")),
        "the picker lists what is there and not the file that is missing: {rows:?}"
    );
    let choose = |shell: &Shell| {
        (shell.described.iter())
            .find(|w| w.name.as_deref() == Some("Choose"))
            .expect("a Choose button")
            .disabled
    };
    assert!(choose(&shell), "no row is chosen, so Choose waits");
    press(&mut shell, vec![key(egui::Key::Enter)]);
    assert!(
        shows(&shell, "Locate the model"),
        "Enter answers for nobody: the picker stays"
    );
    press(&mut shell, vec![key(egui::Key::ArrowDown)]);
    assert!(!choose(&shell), "a row the person walked to is chosen");
}
