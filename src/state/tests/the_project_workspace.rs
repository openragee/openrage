//! What the Project workspace knows of an open project: its assets and their states, its problems, a saved
//! image recooked into the shadow folder, and a build written and read back.
//!
//! ⚠ Built with `AppState::from_prefs` and a project in a scratch folder: no install, no keys, and a
//! worker for each scan, cook and build that a case waits on.

use crate::state::tests::support::projects::{opened, row, until, write};
use crate::state::workbench::{AssetState, Kept, Question};

#[test]
fn the_assets_of_a_project_are_its_files_and_its_sources_each_with_its_state() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _) = opened(dir.path());
    until(&mut state, "the scan", |s| s.workbench.is_scanned());

    let names: Vec<&str> = state
        .workbench
        .rows()
        .iter()
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(
        names,
        ["client.lua", "logo", "missing_hat.ydd", "vehicles.meta"],
        "a row for each file the project holds and each source folder in it"
    );
    let state_of = |name| state.workbench.state_of(row(&state, name));
    assert_eq!(state_of("client.lua"), AssetState::Ready);
    assert_eq!(state_of("missing_hat.ydd"), AssetState::Missing);
    assert_eq!(state_of("logo"), AssetState::NotCooked);

    let logo = row(&state, "logo");
    assert_eq!(logo.kept, Kept::Source);
    assert_eq!(
        logo.id.as_deref(),
        Some("7c1e2b0a-5d1f-4e7a-9b3c-2a6f0d8e4c11")
    );
    assert_eq!(logo.content, "files");
    assert_eq!(logo.textures, ["logo.png"]);
    // ⚠ Nothing chooses the layout a source compiles to, so Properties does not offer it as a fact.
    assert!(
        logo.facts
            .iter()
            .all(|(name, _)| *name != "Target" && *name != "Platform"),
        "{:?}",
        logo.facts
    );
    assert_eq!(row(&state, "client.lua").kept, Kept::File);
    assert_eq!(row(&state, "client.lua").bytes, Some(14));
}

#[test]
fn the_cleaning_question_names_what_it_would_remove_and_removes_nothing_until_it_is_answered() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, file) = opened(dir.path());
    let builds = file.parent().unwrap().join("build");
    // A resource OpenRage built that no output declares, and a folder it did not build.
    write(&builds.join("old_name/fxmanifest.lua"), b"x");
    write(&builds.join(".old_name.openrage-build"), b"marker");
    write(&builds.join("theirs/fxmanifest.lua"), b"y");

    state.ask_to_clean();

    assert_eq!(
        state.workbench.asking,
        Some(Question::Clean {
            resources: vec!["old_name".to_string()],
            files: 1,
            bytes: 1,
        })
    );
    assert!(builds.join("old_name/fxmanifest.lua").is_file());
    assert!(builds.join("theirs/fxmanifest.lua").is_file());
}
