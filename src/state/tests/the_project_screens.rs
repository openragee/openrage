//! What the project screens read from the workbench: a clothing content's garments among the assets, a failed
//! build among the problems, the Target of a loose file, and what Open does with a file no workspace takes.
//!
//! ⚠ Built with `AppState::from_prefs` and a project in a scratch folder: no install, no keys, and a worker
//! for each scan and build that a case waits on.

use std::path::{Path, PathBuf};

use or_project::{Container, Output, Project};

use crate::state::{AppState, Prefs};

fn write(path: &Path, body: &[u8]) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
    path.to_path_buf()
}

fn bare() -> AppState {
    let mut state = AppState::from_prefs(Prefs::default());
    state.documents.clear();
    state.active_document = None;
    state
}

/// A project of the files in `members`, with one FiveM resource that ships them.
fn files_project(dir: &Path, members: &[PathBuf]) -> (AppState, PathBuf) {
    let mut container = Container::default();
    container
        .outputs
        .push(Output::fivem_resource("fivem", "pack", &["files"]));
    let file = dir.join("pack").join("pack.openrage-proj");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    Project::create(&file, &container, members).expect("a new project");
    let mut state = bare();
    state.load_project_from(file.clone());
    (state, file)
}

#[test]
fn a_clean_removes_exactly_what_its_question_counted() {
    use crate::state::workbench::Question;

    let dir = tempfile::tempdir().unwrap();
    let script = write(&dir.path().join("pack/client.lua"), b"print('hello')");
    let (mut state, file) = files_project(dir.path(), &[script]);
    let builds = file.parent().unwrap().join("build");
    // The resource, the build it replaced and a build that died midway are what a clean takes.
    let ours: [(&str, &[u8]); 4] = [
        ("old_name/fxmanifest.lua", b"x"),
        ("old_name/data/a.meta", b"yy"),
        (".old_name.previous/a.bin", b"four"),
        (".old_name.new/b.bin", &[0; 8]),
    ];
    for (path, body) in ours {
        write(&builds.join(path), body);
    }
    write(&builds.join(".old_name.openrage-build"), b"marker");
    let theirs = write(
        &builds.join("theirs/fxmanifest.lua"),
        b"not ours, never counted",
    );

    state.ask_to_clean();

    let Some(Question::Clean { files, bytes, .. }) = state.workbench.asking.clone() else {
        panic!("Clean was not asked");
    };
    let expected_bytes: usize = ours.iter().map(|(_, body)| body.len()).sum();
    assert_eq!((files, bytes), (ours.len() as u64, expected_bytes as u64));

    state.clean_builds();

    for (path, _) in ours {
        assert!(!builds.join(path).exists(), "{path} is still there");
    }
    assert!(!builds.join(".old_name.openrage-build").exists());
    assert!(
        theirs.is_file(),
        "what OpenRage did not build is left alone"
    );
}
