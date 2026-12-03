//! A row moved into another archive belongs to it at once, a move onto an
//! archive on disk lands inside it, one `Ctrl+S` saves every archive, a deleted
//! archive leaves nothing to save, nothing reads an archive across its save or
//! defragments it while an extraction reads it, and an archive row not yet
//! expanded extracts whole.

use std::path::Path;

use or_io::container::rpf::BodyForm;

use super::every_add_lands_where_the_tree_shows_it::opened;
use super::nested_archives_survive_a_save::{archive, body, errors, nested, on_disk, save};
use super::opening_a_ydd::node_at;
use super::two_readers_of_one_archive_across_a_save::{install, save_alone};
use crate::state::document::DocumentId;
use crate::state::AppState;

/// `files` written into a new folder `mods`, opened with Open Folder.
pub(in crate::state) fn folder_of(
    root: &Path,
    files: &[(&str, Vec<u8>)],
) -> (AppState, DocumentId) {
    let folder = root.join("mods");
    std::fs::create_dir_all(&folder).expect("the folder");
    for (name, bytes) in files {
        std::fs::write(folder.join(name), bytes).expect("an archive");
    }
    let mut state = AppState::new();
    let doc = opened(&mut state, &folder);
    (state, doc)
}

/// ⚠ `b.rpf` is saved alone first, so its save reopens `n.rpf` from the file
/// it wrote, without `f.txt`, while `c.rpf` still reads `f.txt` at the entry
/// `n.rpf` listed it at.
#[test]
fn a_file_moved_out_of_a_moved_nested_archive_saves_whole_whichever_archive_is_saved_first() {
    let n = archive(&[("f.txt", b"the moved file"), ("g.txt", b"stays in n")]);
    let dir = tempfile::tempdir().expect("a scratch directory");
    let (mut state, tree) = install(
        dir.path(),
        &[
            ("a.rpf", archive(&[("n.rpf", &n), ("stays.txt", b"stays")])),
            ("b.rpf", archive(&[("data/kept.txt", b"kept")])),
            ("c.rpf", archive(&[("data/other.txt", b"other")])),
        ],
    );
    let f = node_at(&mut state, tree, "a.rpf/n.rpf/f.txt");
    let row = node_at(&mut state, tree, "a.rpf/n.rpf");
    let kept = node_at(&mut state, tree, "b.rpf/data/kept.txt");
    let into_b = node_at(&mut state, tree, "b.rpf/data");
    let into_c = node_at(&mut state, tree, "c.rpf/data");
    state.rpf_move_node(tree, row, into_b).expect("n.rpf moves");
    state.rpf_move_node(tree, f, into_c).expect("f.txt moves");

    save_alone(&mut state, tree, kept);
    save(&mut state, tree);
    assert!(errors(&state).is_empty(), "{:?}", errors(&state));
    let c = on_disk(&state, &dir.path().join("c.rpf"));
    assert_eq!(body(&c, "f.txt", BodyForm::Decoded), b"the moved file");
    let b = on_disk(&state, &dir.path().join("b.rpf"));
    let moved = nested(&b, "n.rpf");
    assert_eq!(body(&moved, "g.txt", BodyForm::Decoded), b"stays in n");
    assert!(moved.nodes.iter().all(|node| node.name() != "f.txt"));
}
