//! A nested archive moved into another still reads once the archive it left is
//! renamed on disk, and a rename or a move on disk waits for the extraction
//! reading it.

use or_io::container::rpf::BodyForm;

use super::every_add_lands_where_the_tree_shows_it::opened;
use super::nested_archives_survive_a_save::archive;
use super::nothing_extracts_into_an_install::{files_under, run_to_completion};
use super::opening_a_ydd::node_at;
use crate::state::extract_job::TypeFilter;
use crate::state::extract_planning::Counting;
use crate::state::{AppState, DocumentId, RpfNodeId};

/// ⚠ The extraction counts as reading until the per-frame tick takes its
/// report, so nothing here ticks it before the changes it refuses.
#[test]
fn an_archive_renamed_or_moved_while_an_extraction_reads_it_is_refused() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let mods = dir.path().join("mods");
    let sub = mods.join("sub");
    std::fs::create_dir_all(sub.join("loose")).expect("the folders");
    std::fs::create_dir_all(mods.join("elsewhere")).expect("the folders");
    std::fs::write(sub.join("loose").join("one.txt"), b"one").expect("a file");
    std::fs::write(sub.join("x.rpf"), archive(&[("a.txt", b"a")])).expect("x.rpf");
    let mut state = AppState::new();
    let doc = opened(&mut state, &mods);
    let x = node_at(&mut state, doc, "sub/x.rpf");
    let row = node_at(&mut state, doc, "sub");
    let elsewhere = node_at(&mut state, doc, "elsewhere");
    let out = dir.path().join("out");

    state.extract_rpf_node(doc, row, out.clone(), BodyForm::Decoded, TypeFilter::All);
    let refused = [
        ("rename", state.rpf_rename_node(doc, x, "y.rpf")),
        ("move", state.rpf_move_node(doc, x, elsewhere)),
    ];
    run_to_completion(&mut state);
    for (what, done) in refused {
        let why = done
            .err()
            .unwrap_or_else(|| panic!("the {what} went ahead"));
        assert!(why.contains("extraction of sub"), "the {what}: {why}");
    }
    assert!(
        sub.join("x.rpf").is_file(),
        "x.rpf left sub during its extraction"
    );
    assert_eq!(files_under(&out), ["loose/one.txt", "x.rpf/a.txt"]);
}

/// `sub` holds two archives the tree lists and has not opened, and the loose `more`.
pub(in crate::state) fn sub_of_unopened_archives(
    dir: &std::path::Path,
    more: &[(&str, Vec<u8>)],
) -> (AppState, DocumentId, RpfNodeId) {
    let sub = dir.join("mods").join("sub");
    std::fs::create_dir_all(&sub).expect("the folders");
    for (name, bytes) in more {
        std::fs::write(sub.join(name), bytes).expect("a file");
    }
    std::fs::write(sub.join("x.rpf"), archive(&[("a.txt", b"a")])).expect("x.rpf");
    let y = archive(&[("data/b.txt", b"b")]);
    std::fs::write(sub.join("y.rpf"), y).expect("y.rpf");
    let mut state = AppState::new();
    let doc = opened(&mut state, &dir.join("mods"));
    node_at(&mut state, doc, "sub/y.rpf");
    let row = node_at(&mut state, doc, "sub");
    (state, doc, row)
}

/// The counts under `row` once the click on Count types has opened the rows under it, asked as the menu asks, every frame.
pub(in crate::state) fn counted(
    state: &mut AppState,
    doc: DocumentId,
    row: RpfNodeId,
) -> Vec<(String, usize)> {
    state.count_types_under(doc, row);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let (census, counting) = state.census_of(doc, row);
        if matches!(counting, Counting::Idle { .. }) {
            return census;
        }
        assert!(std::time::Instant::now() < until, "the rows never opened");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}
