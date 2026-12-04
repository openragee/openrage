//! The front door after a second look: one name for one thing, a line that promises only what a drop does, the two words for a game
//! file said where a newcomer first reads them, and the questions that say who and what they act on.
//!
//! Read through AccessKit and the painted shapes of whole frames of the shell, in the smallest window the editor has and the default one.

use crate::state::front_door::Template;
use crate::state::ThemeChoice;
use crate::ui::tests::support::front_door::{a_first_launch, a_project};
use crate::ui::tests::support::shell::{names, shows, Shell};

const SMALLEST: (u32, u32) = (1280, 720);
const SIZES: [(u32, u32); 2] = [SMALLEST, (1600, 900)];

/// A first launch on the page of the game, with a project of the person's own among the recent ones.
fn a_return(dir: &std::path::Path) -> Shell {
    let mut shell = a_first_launch();
    let file = a_project(dir, "clothes", Template::Clothing);
    shell.state.prefs.recent_projects = vec![file];
    shell
}

#[test]
fn the_page_leaves_what_a_drop_does_to_the_hint_of_a_held_drag_on_every_launch() {
    for size in SIZES {
        let again = tempfile::tempdir().expect("a scratch folder");
        for mut shell in [a_first_launch(), a_return(again.path())] {
            shell.settled_sized(size);
            let said = names(&shell);
            for line in [
                "drop a project",
                "Open looks at a game file",
                "Import turns it into a source",
            ] {
                assert!(
                    !shows(&shell, line),
                    "{size:?}: the page explains `{line}`, which the hint of a held drag says where it applies: {said:?}"
                );
            }
        }
    }
}

/// Two projects, one open, and the other dropped on the window: the question about them is on screen.
fn asked_which_project(dir: &std::path::Path) -> (Shell, std::path::PathBuf) {
    let (open, other) = (
        a_project(dir, "harbor_ok", Template::Files),
        a_project(dir, "harbor", Template::Files),
    );
    let mut shell = Shell::new(ThemeChoice::Dark);
    shell.state.load_project_from(open);
    shell.state.front_door.switching = Some(other.clone());
    shell.settled_sized(SMALLEST);
    (shell, other)
}

#[test]
fn the_question_of_a_second_project_says_where_it_is_and_what_each_button_does() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let (shell, other) = asked_which_project(dir.path());
    let said = names(&shell);
    assert!(
        said.iter()
            .any(|name| name.ends_with("harbor.openrage-proj")),
        "the question does not say where {} is: {said:?}",
        other.display()
    );
    for text in [
        "harbor_ok stays here and harbor opens in a second window",
        "harbor_ok closes in this window and harbor opens in its place",
        "asks first if there is unsaved work",
    ] {
        assert!(shows(&shell, text), "the question lacks `{text}`: {said:?}");
    }
}
