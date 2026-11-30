//! What a write still did not ask after R60h: an extraction's, an Export as…'s, an import's, a
//! New file's and a paste's write into a folder a job reads is refused naming the job, a
//! destination the disk spells otherwise than the job's path is the same place, a file written
//! under the install makes Uses read it again, and a read begun right after a save waits for the
//! one the save dropped.
//!
//! ⚠ A job reads until the per-frame tick takes what it ended with, so nothing here ticks the
//! jobs before it writes, and a fast job still holds its files.

use or_io::container::rpf::BodyForm;

use super::a_moved_or_deleted_archive_row_leaves_nothing_behind::folder_of;
use super::compare::Ended;
use super::converting_from_the_app::written_by_the_job;
use super::every_write_asks_the_jobs_reading_it::{all_there, building, made, BUILD};
use super::extract_job::TypeFilter;
use super::jobs::JobKind;
use super::nested_archives_survive_a_save::errors;
use super::no_save_replaces_a_file_a_job_reads::{ended, named, shipped};
use super::opening_a_ydd::node_at;

/// ⚠ A job reading one file of a folder holds back the files an extraction writes beside it.
#[test]
fn an_extraction_beside_a_file_a_job_reads_goes_ahead_and_over_it_is_refused() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (mut state, tree) = folder_of(scratch.path(), &[("a.rpf", shipped())]);
    let notes = node_at(&mut state, tree, "a.rpf/notes.txt");
    let (beside, over) = (scratch.path().join("beside"), scratch.path().join("over"));
    for folder in [&beside, &over] {
        std::fs::create_dir(folder).expect("a folder to extract into");
    }
    let reads = vec![beside.join("other.txt")];
    (state.compare).start("a pair".into(), reads, |_| Ended::Failed(String::new()));
    state.extract_rpf_node(
        tree,
        notes,
        beside.clone(),
        BodyForm::Decoded,
        TypeFilter::All,
    );
    written_by_the_job(&mut state);
    assert!(
        all_there(&[beside.join("notes.txt")]),
        "an extraction beside the file the comparison reads: {:?}",
        errors(&state)
    );

    ended(&mut state, JobKind::Compare);
    let reads = vec![over.join("notes.txt")];
    (state.compare).start("a pair".into(), reads, |_| Ended::Failed(String::new()));
    state.extract_rpf_node(
        tree,
        notes,
        over.clone(),
        BodyForm::Decoded,
        TypeFilter::All,
    );
    written_by_the_job(&mut state);
    assert!(
        !over.join("notes.txt").exists() && named(&state, "the comparison of a pair"),
        "an extraction over the file the comparison reads: {:?}",
        errors(&state)
    );
}

/// ⚠ A folder the disk takes for the one a job reads is that folder: `starts_with` compares
/// spellings, and a `..` or another case is another spelling. The build reads `mypack_src`, so
/// each spelling differs inside that name or before it, not below it.
#[test]
fn a_write_into_a_folder_a_job_reads_is_refused_however_the_disk_is_asked_for_it() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (mut state, props) = building(scratch.path());
    let aside = scratch.path().join("aside");
    std::fs::create_dir(&aside).expect("a folder beside the pack's");
    let below = props
        .strip_prefix(scratch.path().join("mypack_src"))
        .expect("the folder is inside the pack's");
    let shouted = scratch.path().join("MYPACK_SRC");
    // Whether the disk keeps the two cases apart is the disk's to say: a folder it does not
    // find is another folder, and a write into it is not the build's.
    let shouted_is_the_pack = shouted.is_dir();
    let spellings = [
        (
            "through a folder beside it",
            aside.join("..").join("mypack_src").join(below),
            true,
        ),
        ("in another case", shouted.join(below), shouted_is_the_pack),
    ];

    let mut failed = Vec::new();
    for (what, folder, refused) in spellings {
        state.convert.done = Some(made(&["prop.ydr"]));
        state.write_conversion(folder.join("prop.ydr"), None);
        written_by_the_job(&mut state);
        if named(&state, BUILD) != refused {
            failed.push(format!(
                "{what}: refused is {}, not {refused}: {:?}",
                !refused,
                errors(&state)
            ));
        }
        state.toasts.clear();
    }
    assert!(failed.is_empty(), "while the pack was built: {failed:?}");
}
