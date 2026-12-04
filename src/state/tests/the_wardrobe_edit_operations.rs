//! What the Wardrobe does with a garment beyond adding and removing it: a model or a texture replaced, a garment copied to
//! the other ped, moved in its slot, its textures added, moved, tinted and taken out, and a list of garments removed,
//! re-assigned or exported together. Each is one step of the one Undo, which takes it back whole.
//!
//! ⚠ Built with `AppState::from_prefs` and a project in a scratch folder, as the Wardrobe's other cases are: no install, no
//! keys, and a worker for each edit that a case waits on.

use std::path::{Path, PathBuf};

use or_wardrobe::Wardrobe;

use crate::state::tests::support::files_view::drop_files;
use crate::state::tests::support::wardrobe::{garments, opened, until, C};
use crate::state::AppState;

fn idle(state: &mut AppState, what: &str) {
    until(state, what, |s| s.workbench.wardrobe.is_idle());
}

fn pack_folder(project: &Path) -> PathBuf {
    project.parent().unwrap().join("clothing")
}

/// The pack as the disk holds it.
fn on_disk(project: &Path) -> Wardrobe {
    Wardrobe::read(&pack_folder(project)).expect("a pack on disk")
}

/// A state with `count` jackets dropped on it, each with the textures `a` and `b`, in the order of their numbers.
fn with_jackets(dir: &Path, count: usize) -> (AppState, PathBuf) {
    let (mut state, file) = opened(dir);
    let mut names: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..count {
        names.push((
            format!("{C}^jbib_{i:03}_u.ydd"),
            format!("jacket {i}").into_bytes(),
        ));
        for letter in ["a", "b"] {
            names.push((
                format!("{C}^jbib_diff_{i:03}_{letter}_uni.ytd"),
                format!("jacket {i} texture {letter}").into_bytes(),
            ));
        }
    }
    let files: Vec<(&str, &[u8])> = names
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    state.add_clothes(drop_files(dir, &files));
    until(&mut state, "the drop", |s| garments(s) == count);
    idle(&mut state, "the drop");
    (state, file)
}

#[test]
fn a_bulk_removal_of_three_garments_is_one_step_of_undo_that_brings_them_all_back() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, file) = with_jackets(dir.path(), 5);
    let before = on_disk(&file);
    let ids: Vec<String> = [0, 2, 4]
        .iter()
        .map(|i| before.garments[*i].id.clone())
        .collect();
    let steps = state.workbench.wardrobe.undo.len();

    state.remove_garments(ids);
    until(&mut state, "the removal", |s| garments(s) == 2);
    idle(&mut state, "the removal");

    assert_eq!(
        state.workbench.wardrobe.undo.len(),
        steps + 1,
        "three garments, one step"
    );
    assert_eq!(state.workbench.wardrobe.undo_words(), "Undo removal");
    assert!(state
        .workbench
        .wardrobe
        .undo_label()
        .is_some_and(|l| l.contains("3 garments")));

    state.undo_last_change();
    until(&mut state, "the undo", |s| garments(s) == 5);
    idle(&mut state, "the undo");
    assert_eq!(on_disk(&file), before, "all three, in their places");
    assert_eq!(state.workbench.wardrobe.undo.len(), steps);
}
