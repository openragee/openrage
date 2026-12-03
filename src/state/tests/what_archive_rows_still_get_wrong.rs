//! An archive row with unsaved edits shows it, a rename on disk leaves nothing
//! to save, a delete waits for the extraction reading it, an extraction writes
//! the whole of what it names, and a folder is never imported into itself.

use std::path::Path;

use or_io::container::rpf::BodyForm;

use super::every_add_lands_where_the_tree_shows_it::opened;
use super::nested_archives_survive_a_save::{archive, errors};
use super::nothing_extracts_into_an_install::{files_under, run_to_completion};
use super::opening_a_ydd::node_at;
use super::two_readers_of_one_archive_across_a_save::install;
use crate::platform::recycle_bin;
use crate::state::extract_job::{ExtractStart, TypeFilter};
use crate::state::os_drop::DropTarget;
use crate::state::prefs::EditMode;
use crate::state::AppState;

/// Every folder under `dir`, ending in `/`, and every file.
fn everything_under(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        for entry in std::fs::read_dir(&next).into_iter().flatten().flatten() {
            let path = entry.path();
            let rel = path.strip_prefix(dir).unwrap_or(&path);
            let rel = rel.to_string_lossy().replace('\\', "/");
            if path.is_dir() {
                out.push(format!("{rel}/"));
                stack.push(path);
            } else {
                out.push(rel);
            }
        }
    }
    out.sort();
    out
}

/// ⚠ In an install, so a drop the refusal misses stops at the edit gate's
/// question instead of copying the folder into itself until its path is too
/// long.
#[test]
fn a_folder_dropped_onto_itself_or_a_folder_inside_it_is_refused_with_nothing_written() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    std::fs::write(dir.path().join("gta5.exe"), b"an install marker").expect("marker");
    let dropped = dir.path().join("a");
    std::fs::create_dir_all(dropped.join("b")).expect("the folders");
    std::fs::write(dropped.join("f.txt"), b"f").expect("a file");
    let (mut state, tree) = install(dir.path(), &[]);
    state.prefs.edit_mode = EditMode::Everything;
    state.prompts.retail_edit_session_allow = false;
    let before = everything_under(dir.path());

    for onto in ["a/b", "a"] {
        let folder = node_at(&mut state, tree, onto);
        let said = errors(&state).len();
        state.handle_os_drop(
            vec![dropped.clone()],
            DropTarget::Folder { doc: tree, folder },
        );
        assert!(
            state.prompts.retail_edit.is_none(),
            "the drop onto {onto} asked to write rather than refusing"
        );
        let refusals = errors(&state).split_off(said);
        assert!(
            refusals.iter().any(|e| e.contains("into itself")),
            "the drop onto {onto}: {refusals:?}"
        );
        assert_eq!(
            everything_under(dir.path()),
            before,
            "the drop onto {onto} wrote"
        );
    }
}

/// ⚠ The extraction counts as reading until the per-frame tick takes its
/// report, so a fast one still holds its archive here.
#[test]
fn deleting_an_archive_during_its_extraction_is_refused() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).expect("the bin");
    recycle_bin::fake::use_bin(&bin);
    let sub = dir.path().join("mods").join("sub");
    std::fs::create_dir_all(&sub).expect("the folders");
    let x = archive(&[("a.txt", b"a"), ("data/b.txt", b"b")]);
    std::fs::write(sub.join("x.rpf"), x).expect("x.rpf");
    let mut state = AppState::new();
    let doc = opened(&mut state, &dir.path().join("mods"));
    let row = node_at(&mut state, doc, "sub/x.rpf");
    let folder = node_at(&mut state, doc, "sub");
    let out = dir.path().join("out");

    let started = state.extract_rpf_node(doc, row, out.clone(), BodyForm::Decoded, TypeFilter::All);
    assert_eq!(started, ExtractStart::Planning);
    for gone in [row, folder] {
        state.rpf_delete_node(doc, gone).expect("the delete asks");
        state.answer_delete(true);
    }
    let said = errors(&state);
    run_to_completion(&mut state);
    assert!(
        sub.join("x.rpf").is_file(),
        "x.rpf went to the bin during its extraction: {said:?}"
    );
    let named = said.iter().filter(|e| e.contains("extraction of x.rpf"));
    assert_eq!(named.count(), 2, "{said:?}");
    assert_eq!(files_under(&out), ["a.txt", "data/b.txt"]);

    state.rpf_delete_node(doc, row).expect("the delete asks");
    state.answer_delete(true);
    assert!(
        bin.join("x.rpf").is_file(),
        "refused once the extraction was done: {:?}",
        errors(&state)
    );
}
