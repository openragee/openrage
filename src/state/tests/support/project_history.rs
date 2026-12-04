//! A project with builds, and the script and waits its history is read through.

use crate::state::front_door::{NewProject, Template};
use crate::state::{AppState, Prefs};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(crate) fn write(path: &Path, body: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

pub(crate) fn until(state: &mut AppState, what: &str, done: impl Fn(&AppState) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        state.poll_workbench();
        if done(state) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The Files project `harbor` in `dir`, opened in a state, and its project file.
pub(crate) fn a_project(dir: &Path) -> (AppState, PathBuf) {
    let mut draft = NewProject::new(Template::Files, dir.to_path_buf());
    draft.set_name("harbor".into());
    let file = draft.create().expect("a project").file;
    (open(&file), file)
}

pub(crate) fn open(file: &Path) -> AppState {
    let mut state = AppState::from_prefs(Prefs::default());
    state.documents.clear();
    state.active_document = None;
    state.load_project_from(file.to_path_buf());
    until(&mut state, "the first scan", |s| s.workbench.is_scanned());
    state
}

pub(crate) fn script(folder: &Path, name: &str) -> PathBuf {
    let path = folder.join(name);
    write(&path, name.as_bytes());
    path
}

pub(crate) fn members(state: &AppState) -> Vec<String> {
    (state.project_carried.members.iter())
        .map(|m| m.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

pub(crate) fn builds(state: &AppState) -> Vec<String> {
    (state.project_carried.container.outputs.iter())
        .map(|o| o.id.clone())
        .collect()
}
