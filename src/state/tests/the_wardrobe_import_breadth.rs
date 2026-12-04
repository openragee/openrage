//! What the Wardrobe takes in beyond a tidy pack of game-named files: pictures named as textures, names that say no ped or
//! slot (said for the selection in one step), and a drop of thousands of files that tells how far it has got and stops.
//!
//! ⚠ Built with `AppState::from_prefs` and a project in a scratch folder, as the Wardrobe's other cases are: no install, no
//! keys, and a worker for each edit that a case waits on.

use std::path::{Path, PathBuf};

use or_wardrobe::{Component, Ped, Slot, Wardrobe};

use crate::state::tests::support::files_view::drop_files;
use crate::state::tests::support::wardrobe::{garments, opened, until, write, C};
use crate::state::AppState;

fn idle(state: &mut AppState, what: &str) {
    until(state, what, |s| s.workbench.wardrobe.is_idle());
}

fn on_disk(project: &Path) -> Wardrobe {
    Wardrobe::read(&project.parent().unwrap().join("clothing")).expect("a pack on disk")
}

#[test]
fn three_garments_whose_names_say_nothing_are_given_their_ped_and_slot_in_one_step_and_one_undo_takes_it_back(
) {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, file) = opened(dir.path());
    state.add_clothes(drop_files(
        dir.path(),
        &[
            ("blue shirt.ydd", b"one"),
            ("red shirt.ydd", b"two"),
            ("old shirt.ydd", b"three"),
        ],
    ));
    until(&mut state, "the drop", |s| garments(s) == 3);
    idle(&mut state, "the drop");
    let before = on_disk(&file);
    assert!(
        before
            .garments
            .iter()
            .all(|g| g.ped.is_none() && g.slot.is_none()),
        "no name says what these are"
    );
    let ids: Vec<String> = before.garments.iter().map(|g| g.id.clone()).collect();
    let steps = state.workbench.wardrobe.undo.len();

    let tops = Slot::Component(Component::Jbib);
    state.resolve_garments(ids.clone(), Some(Ped::Male), Some(tops));
    until(&mut state, "the answer", |s| {
        s.workbench.wardrobe.undo.len() == steps + 1
    });
    idle(&mut state, "the answer");

    let after = on_disk(&file);
    assert!(
        after
            .garments
            .iter()
            .all(|g| g.ped == Some(Ped::Male) && g.slot == Some(tops)),
        "{:?}",
        after
            .garments
            .iter()
            .map(|g| (g.ped, g.slot))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        state.workbench.wardrobe.undo.len(),
        steps + 1,
        "the ped and the slot of all three are one step"
    );

    state.undo_last_change();
    until(&mut state, "the undo", |s| {
        s.workbench.wardrobe.undo.len() == steps
    });
    idle(&mut state, "the undo");
    assert_eq!(
        on_disk(&file),
        before,
        "all three are as the drop left them"
    );
}

/// `count` jackets, a model and a texture each, in a folder of the drop.
fn library(dir: &Path, count: usize) -> Vec<PathBuf> {
    let drop = dir.join("library");
    for n in 0..count {
        write(
            &drop.join(format!("{C}^jbib_{n:04}_u.ydd")),
            format!("jacket {n}").as_bytes(),
        );
        write(
            &drop.join(format!("{C}^jbib_diff_{n:04}_a_uni.ytd")),
            format!("texture {n}").as_bytes(),
        );
    }
    vec![drop]
}

#[test]
fn a_big_drop_says_how_far_it_has_got_and_stop_leaves_the_pack_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, file) = opened(dir.path());
    let before = on_disk(&file);
    state.add_clothes(library(dir.path(), 1_500));

    // The first poll starts the work; from then on the header has words for it and the work can be stopped.
    state.poll_workbench();
    let words = state
        .workbench
        .wardrobe
        .progress_words()
        .expect("the drop is at work");
    assert!(words.starts_with("Adding clothes"), "{words}");
    assert!(state.workbench.wardrobe.stoppable());
    state.workbench.wardrobe.stop();
    assert!(!state.workbench.wardrobe.stoppable(), "asked once");

    idle(&mut state, "the stop");
    assert_eq!(garments(&state), 0);
    assert_eq!(on_disk(&file), before, "the pack is as it was");
    assert!(
        state.toasts.iter().any(|t| t.message.contains("Stopped")),
        "{:?}",
        state.toasts.iter().map(|t| &t.message).collect::<Vec<_>>()
    );
    assert_eq!(
        state.workbench.wardrobe.undo.len(),
        0,
        "nothing to take back"
    );
}
