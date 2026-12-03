//! Drops and bulk import: a folder dropped on the window opens or imports by where it lands, an import
//! of a folder reports its bounds and what it left out, and a drop of clothes asks before it imports them.
//!
//! ⚠ Built with `AppState::from_prefs` over scratch folders: no install, no keys, and a worker for each
//! import a case waits on. The job's own mechanics (progress, Cancel, a stopped report) are tested
//! beside the job, in `workbench/imports.rs`.

use or_source::game_import::Verdict;

use super::importing_game_files_from_the_app::{imported, project, sources_of, write, ytd};
use crate::state::jobs::JobKind;

#[test]
fn an_import_cancelled_the_moment_it_starts_loses_no_file_whatever_it_had_reached() {
    const FILES: usize = 40;
    let dir = tempfile::tempdir().unwrap();
    let (mut state, folder) = project(dir.path());
    let dropped = dir.path().join("downloads/props");
    for n in 0..FILES {
        write(
            &dropped.join(format!("prop_{n:02}.ytd")),
            &ytd(&format!("prop_{n:02}"), n as u8 + 1),
        );
    }

    state.import_game_files(vec![dropped]);
    state.cancel_job(JobKind::ProjectImport);
    assert!(
        (state.running_jobs().iter()).any(|job| job.kind == JobKind::ProjectImport && job.stopping),
        "the list says it is stopping"
    );
    imported(&mut state);

    let shown = state.workbench.imports.report().expect("a report");
    let made = shown
        .report
        .files
        .iter()
        .filter(|f| matches!(f.verdict, Verdict::Made { .. }))
        .count();
    assert_eq!(
        shown.report.files.len() + shown.report.left_out.len(),
        FILES,
        "every file is made or listed: {:?}",
        shown.report.notes
    );
    assert_eq!(
        shown.report.cancelled,
        !shown.report.left_out.is_empty(),
        "it says it stopped exactly when it left files"
    );
    assert_eq!(sources_of(&folder).len(), made, "what was made stays");
    assert_eq!(shown.report.created.len(), made);
}
