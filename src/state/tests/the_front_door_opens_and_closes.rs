//! Opening and closing a project at the front door: what Close project asks, which tab a reopened project returns to, what makes the
//! title say the project changed, the job that reads a project, a project that is made on a worker, and the screen a project opens on.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::state::jobs::JobKind;
use crate::state::project::{save_project, ProjectFile};
use crate::state::{AppState, CloseAnswer, Prefs};

fn a_project(dir: &Path, name: &str) -> PathBuf {
    let file = dir.join(name).join(format!("{name}.openrage-proj"));
    save_project(&file, &ProjectFile::default()).expect("a project on disk");
    file
}

#[test]
fn close_project_asks_when_the_project_changed_and_closes_at_once_when_it_did_not() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let file = a_project(dir.path(), "police");
    let mut state = AppState::from_prefs(Prefs::default());
    state.load_project_from(file.clone());

    state.close_project();
    assert_eq!(
        state.project_path, None,
        "an unchanged project closes at once"
    );

    state.load_project_from(file.clone());
    state.project_carried.changed = true;
    state.close_project();
    assert!(
        state.prompts.close.is_some(),
        "a project with a change nothing wrote down was closed without a question"
    );
    assert_eq!(
        state.project_path.as_deref(),
        Some(file.as_path()),
        "it stays open until the question is answered"
    );

    state.answer_close(CloseAnswer::Cancel);
    assert_eq!(state.project_path.as_deref(), Some(file.as_path()));
    assert!(state.prompts.close.is_none());

    state.close_project();
    state.answer_close(CloseAnswer::DontSave);
    assert_eq!(state.project_path, None);
    assert!(
        state.front_door.raised(state.active_workspace),
        "closing raises the start page"
    );
}

#[test]
fn reading_a_project_is_a_job_in_the_status_bar_until_its_files_are_read() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let file = a_project(dir.path(), "police");
    let mut state = AppState::from_prefs(Prefs::default());
    assert!(!state
        .running_jobs()
        .iter()
        .any(|job| job.kind == JobKind::ProjectRead));

    state.load_project_from(file);
    let job = (state.running_jobs().into_iter())
        .find(|job| job.kind == JobKind::ProjectRead)
        .expect("the project's files are being read and the status bar says so");
    assert!(job.doing.contains("police"), "{}", job.doing);

    let until = Instant::now() + Duration::from_secs(30);
    while !state.workbench.is_scanned() {
        assert!(Instant::now() < until, "the scan never ended");
        state.poll_workbench();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        !state
            .running_jobs()
            .iter()
            .any(|job| job.kind == JobKind::ProjectRead),
        "the job stayed on the status bar after the project was read"
    );
}
