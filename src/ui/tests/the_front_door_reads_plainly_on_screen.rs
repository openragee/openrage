//! The front door as a person reads it on a first launch and on a return: every way in is on the page, the text that orients is
//! as large as the page's own, a card's main action is a button, and the questions say what they do in plain sentences.
//!
//! Read through AccessKit and the painted text of whole frames of the shell, in the smallest window the editor has and the default one.

use crate::ui::tests::support::front_door::a_first_launch;
use crate::ui::tests::support::shell::{names, shows};

const SMALLEST: (u32, u32) = (1280, 720);

#[test]
fn a_first_launch_shows_every_install_and_what_starts_a_project_above_the_fold_with_no_panel_around(
) {
    let mut shell = a_first_launch();
    shell.settled_sized(SMALLEST);
    let said = names(&shell);
    let installs: Vec<_> = (shell.described.iter())
        .filter(|w| w.role == egui::accesskit::Role::Button)
        .filter(|w| {
            (w.name.as_deref()).is_some_and(|n| n == "Open" || n.ends_with("Choose its folder…"))
        })
        .collect();
    assert!(installs.len() >= 2, "no row of an install: {said:?}");
    let fold = SMALLEST.1 as f32;
    for install in installs {
        assert!(
            install.bounds.max.y <= fold,
            "an install's button is under the fold, at {:?}",
            install.bounds
        );
    }
    for name in [
        "New project…",
        "Clothing pack",
        "Open file…",
        "Read the guide",
    ] {
        let bottom = (shell.described.iter())
            .filter(|w| w.name.as_deref().is_some_and(|n| n.contains(name)))
            .map(|w| w.bounds.max.y)
            .max_by(f32::total_cmp)
            .unwrap_or_else(|| panic!("nothing shows `{name}`: {said:?}"));
        assert!(bottom <= fold, "`{name}` is under the fold, at {bottom}");
    }
    for panel in [
        "No install, folder or archive open",
        "Nothing open",
        "Nothing selected",
    ] {
        assert!(
            !shows(&shell, panel),
            "a panel that says `{panel}` stands beside the page: {said:?}"
        );
    }
}
