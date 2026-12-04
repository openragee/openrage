//! A project and an install staged for an import, and the wait for its jobs.

use crate::state::tests::support::archives::archive;
use crate::state::workbench::AssetRow;
use crate::state::{AppState, Prefs};
use or_io::codec::texture::GrcTextureFormat;
use or_io::decl::File;
use or_io::gta5::gen8::GrcTexture;
use or_io::gta5::PgDictionary;
use or_project::{Container, Output, Project};
use or_title::Game;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(crate) fn write(path: &Path, body: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

/// A Legacy texture dictionary of one block-compressed texture, whose pixels `shade` decides.
pub(crate) fn ytd(name: &str, shade: u8) -> Vec<u8> {
    let format = GrcTextureFormat::DXT1;
    let texture = GrcTexture {
        name: name.into(),
        width: 16,
        height: 16,
        depth: 1,
        mip_count: 1,
        mip_stride: u16::try_from(format.gen8_mip_stride(16)).unwrap(),
        format: format.to_raw_format(),
        backing_store: vec![shade; format.total_size(16, 16, 1) as usize],
        ..Default::default()
    };
    PgDictionary {
        codes: vec![or_io::string_hash(name.as_bytes())],
        entries: vec![Some(Box::new(texture))],
        ..Default::default()
    }
    .to_bytes()
    .unwrap()
}

/// An empty project in `dir/police_pack`, opened in a state, and the folder it is in.
pub(crate) fn project(dir: &Path) -> (AppState, PathBuf) {
    let folder = dir.join("police_pack");
    std::fs::create_dir_all(&folder).unwrap();
    let mut container = Container::default();
    container
        .outputs
        .push(Output::fivem_resource("fivem", "police_pack", &["files"]));
    let file = folder.join("police_pack.openrage-proj");
    Project::create(&file, &container, &[]).expect("a new project");
    let mut state = AppState::from_prefs(Prefs::default());
    state.documents.clear();
    state.active_document = None;
    state.load_project_from(file);
    until(&mut state, "the first scan", |s| s.workbench.is_scanned());
    (state, folder)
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

/// Polls until the import that was started has ended and left its report.
pub(crate) fn imported(state: &mut AppState) {
    until(state, "the import", |s| {
        !s.workbench.imports.is_running() && s.workbench.imports.report().is_some()
    });
}

pub(crate) fn row<'a>(state: &'a AppState, name: &str) -> &'a AssetRow {
    state
        .workbench
        .rows()
        .iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("no asset named {name}: {:?}", state.workbench.rows()))
}

pub(crate) fn sources_of(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder.join("sources"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A project, and an install mounted as Legacy at `dir/GTAV` that holds `x64/pack.rpf` of `a.ytd`.
pub(crate) fn project_and_install(dir: &Path) -> (AppState, PathBuf, PathBuf) {
    let (mut state, folder) = project(dir);
    let install = dir.join("GTAV");
    write(
        &install.join("x64/pack.rpf"),
        &archive(&[("a.ytd", &ytd("road", 3))]),
    );
    state
        .prefs
        .game_paths
        .set(Game::GtaVLegacy, Some(install.clone()));
    state.prefs.active_game = Some(Game::GtaVLegacy);
    (state, folder, install)
}
