//! What the Project workspace knows of an open project: its assets and their states, its problems, a saved
//! image recooked into the shadow folder, and a build written and read back.
//!
//! ⚠ Built with `AppState::from_prefs` and a project in a scratch folder: no install, no keys, and a
//! worker for each scan, cook and build that a case waits on.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use or_project::{Container, Output, Project};

use crate::state::workbench::{AssetRow, AssetState, Kept, Question};
use crate::state::{AppState, Prefs};

pub(in crate::state) fn write(path: &Path, body: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

pub(in crate::state) fn png(path: &Path, shade: u8) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([shade, 0, 0, 255]))
        .save(path)
        .unwrap();
}

/// A textures source `logo.textures.src` in `folder` holding one image, which compiles as a new texture.
fn source(folder: &Path) -> PathBuf {
    let dir = folder.join("logo.textures.src");
    write(
        &dir.join("asset.json"),
        br#"{
  "created_with": "openrage test",
  "format": "openrage-source",
  "id": "7c1e2b0a-5d1f-4e7a-9b3c-2a6f0d8e4c11",
  "kind": "textures",
  "name": "logo",
  "notes": "",
  "origin": { "from_game": false, "how": "authored" },
  "platform": "win64",
  "schema": 1,
  "target": "gen8"
}
"#,
    );
    write(&dir.join("textures.json"), b"{ \"textures\": [] }\n");
    png(&dir.join("textures/logo.png"), 40);
    dir
}

/// A project of two scripts, a missing file and a source folder, with one build, opened in a state.
pub(in crate::state) fn opened(dir: &Path) -> (AppState, PathBuf) {
    let folder = dir.join("police_pack");
    write(&folder.join("client.lua"), b"print('hello')");
    write(
        &folder.join("data/vehicles.meta"),
        b"<CVehicleModelInfo__InitDataList/>",
    );
    source(&folder);
    let mut container = Container::default();
    container
        .outputs
        .push(Output::fivem_resource("fivem", "police_pack", &["files"]));
    let file = folder.join("police_pack.openrage-proj");
    Project::create(
        &file,
        &container,
        &[
            folder.join("client.lua"),
            folder.join("data/vehicles.meta"),
            folder.join("missing_hat.ydd"),
        ],
    )
    .expect("a new project");
    let mut state = AppState::from_prefs(Prefs::default());
    state.documents.clear();
    state.active_document = None;
    state.load_project_from(file.clone());
    (state, file)
}

/// Polls the workbench until `done`, which a worker's answer makes true.
pub(in crate::state) fn until(state: &mut AppState, what: &str, done: impl Fn(&AppState) -> bool) {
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

pub(in crate::state) fn row<'a>(state: &'a AppState, name: &str) -> &'a AssetRow {
    state
        .workbench
        .rows()
        .iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("no asset named {name}: {:?}", state.workbench.rows()))
}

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
