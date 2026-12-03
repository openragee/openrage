//! Importing from the app: Import game files, Import into project and Add images as a textures source
//! turn files into sources of the open project, report what became of each, and take it back.
//!
//! ⚠ Built with `AppState::from_prefs` and a project in a scratch folder: no install, no keys, and a
//! worker for each import, scan and cook that a case waits on.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use or_io::codec::texture::GrcTextureFormat;
use or_io::decl::File;
use or_io::gta5::gen8::GrcTexture;
use or_io::gta5::PgDictionary;
use or_project::{Container, Output, Project};
use or_source::asset::{folder_name, AssetManifest, How};
use or_source::game_import::Verdict;
use or_source::textures;
use or_title::Game;

use super::every_add_lands_where_the_tree_shows_it::opened as open_folder;
use super::nested_archives_survive_a_save::archive;
use super::opening_a_ydd::{finish_load, node_at};
use crate::state::workbench::{AssetRow, AssetState};
use crate::state::Workspace;
use crate::state::{AppState, Prefs};

pub(in crate::state) fn write(path: &Path, body: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

/// A Legacy texture dictionary of one block-compressed texture, whose pixels `shade` decides.
pub(in crate::state) fn ytd(name: &str, shade: u8) -> Vec<u8> {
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
pub(in crate::state) fn project(dir: &Path) -> (AppState, PathBuf) {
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

/// Polls until the import that was started has ended and left its report.
pub(in crate::state) fn imported(state: &mut AppState) {
    until(state, "the import", |s| {
        !s.workbench.imports.is_running() && s.workbench.imports.report().is_some()
    });
}

pub(in crate::state) fn row<'a>(state: &'a AppState, name: &str) -> &'a AssetRow {
    state
        .workbench
        .rows()
        .iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("no asset named {name}: {:?}", state.workbench.rows()))
}

pub(in crate::state) fn sources_of(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder.join("sources"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

pub(in crate::state) fn manifest_of(folder: &Path) -> AssetManifest {
    let text = std::fs::read_to_string(folder.join("asset.json")).expect("an asset.json");
    AssetManifest::parse(&text).expect("a manifest")
}

#[test]
fn an_archive_entry_is_imported_with_its_archive_path_and_the_archive_is_not_touched() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, folder) = project(dir.path());
    let pack = archive(&[("a.ytd", &ytd("road", 3))]);
    let at = dir.path().join("mods/pack.rpf");
    write(&at, &pack);
    let doc = open_folder(&mut state, &dir.path().join("mods"));
    let entry = node_at(&mut state, doc, "pack.rpf/a.ytd");

    state.import_rows(doc, &[entry]);
    imported(&mut state);

    let made = folder
        .join("sources")
        .join(folder_name("a", textures::KIND));
    assert!(
        made.join("asset.json").is_file(),
        "{:?}",
        state.workbench.imports.report()
    );
    assert_eq!(
        std::fs::read(&at).unwrap(),
        pack,
        "the archive was written to"
    );
    let manifest = manifest_of(&made);
    assert_eq!(
        manifest.origin.virtual_path.as_deref(),
        Some("pack.rpf/a.ytd")
    );
    assert_eq!(manifest.origin.how, How::Imported);
    assert!(
        !manifest.origin.from_game && manifest.origin.game_build.is_none(),
        "an archive outside the game is not the game's: {:?}",
        manifest.origin
    );
}

/// A project, and an install mounted as Legacy at `dir/GTAV` that holds `x64/pack.rpf` of `a.ytd`.
pub(in crate::state) fn project_and_install(dir: &Path) -> (AppState, PathBuf, PathBuf) {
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

#[test]
fn undo_import_removes_exactly_the_folders_it_made_and_refuses_while_one_of_them_was_changed() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, folder) = project(dir.path());
    // A source that was there before, which no undo may touch.
    let mine = folder.join("sources/mine.textures.src");
    write(&mine.join("asset.json"), b"{}");
    let (a, b) = (
        dir.path().join("downloads/a.ytd"),
        dir.path().join("downloads/b.ytd"),
    );
    write(&a, &ytd("a", 3));
    write(&b, &ytd("b", 9));
    state.import_game_files(vec![a, b]);
    imported(&mut state);
    let (made_a, made_b) = (
        folder
            .join("sources")
            .join(folder_name("a", textures::KIND)),
        folder
            .join("sources")
            .join(folder_name("b", textures::KIND)),
    );
    assert!(made_a.is_dir() && made_b.is_dir());

    // Somebody edits one of them.
    let notes = made_b.join("notes.txt");
    write(&notes, b"mine");
    state.undo_import();
    let shown = state.workbench.imports.report().expect("a report");
    let Some(Err(why)) = &shown.undone else {
        panic!("an edited source was taken back: {:?}", shown.undone);
    };
    assert!(
        why.contains(folder_name("b", textures::KIND).as_str()),
        "{why}"
    );
    assert!(made_a.is_dir() && made_b.is_dir(), "nothing was removed");

    // As the import left them, they go, and only they.
    std::fs::remove_file(&notes).unwrap();
    state.undo_import();
    let shown = state.workbench.imports.report().expect("a report");
    assert!(matches!(shown.undone, Some(Ok(_))), "{:?}", shown.undone);
    assert!(!made_a.exists() && !made_b.exists());
    assert!(mine.is_dir(), "a source the import did not make stays");
    assert!(
        (state.workbench.history().iter()).any(|e| e.text.starts_with("Took back the import")),
        "{:?}",
        state.workbench.history()
    );
}

#[test]
fn a_corpus_texture_dictionary_and_drawable_import_cook_and_open_in_their_workspaces() {
    let manifest = env!("CARGO_MANIFEST_DIR");
    // ⚠ The smallest of each: the first by name is a 10 MB terrain dictionary whose import and cook take seconds of CPU, which a loaded machine stretches past the 30 s each wait allows.
    let smallest = |extension| {
        (or_test_support::Corpus::new(manifest, extension)
            .find()
            .into_iter())
        .min_by_key(|path| std::fs::metadata(path).map_or(u64::MAX, |m| m.len()))
    };
    let (ytd, ydr) = (smallest("ytd"), smallest("ydr"));
    let (Some(ytd), Some(ydr)) = (ytd, ydr) else {
        or_test_support::skip_corpus(
            "a_corpus_texture_dictionary_and_drawable_import_cook_and_open_in_their_workspaces",
            "no Legacy .ytd or .ydr fixture",
        );
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (mut state, folder) = project(dir.path());

    state.import_game_files(vec![ytd.clone(), ydr.clone()]);
    imported(&mut state);

    let report = state.workbench.imports.report().expect("a report");
    assert!(
        (report.report.files.iter()).all(|f| matches!(f.verdict, Verdict::Made { .. })),
        "{report:?}"
    );
    for (path, kind, workspace, extension) in [
        (&ytd, "Textures source", Workspace::Texture, "ytd"),
        (&ydr, "Drawable source", Workspace::Model, "ydr"),
    ] {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        until(&mut state, "the row", |s| {
            s.workbench.rows().iter().any(|r| r.name == name)
        });
        until(&mut state, "the cook", |s| {
            matches!(
                s.workbench.state_of(row(s, &name)),
                AssetState::Cooked | AssetState::Failed
            )
        });
        let asset = row(&state, &name).clone();
        assert_eq!(asset.kind, kind, "{asset:?}");
        assert_eq!(
            state.workbench.state_of(&asset),
            AssetState::Cooked,
            "{:?}",
            state.workbench.findings()
        );
        let output = asset.output.clone().expect("an output");
        assert_eq!(output.extension().and_then(|e| e.to_str()), Some(extension));
        assert!(output.is_file());
        state.open_asset(&asset.key, None);
        assert_eq!(state.active_workspace, workspace, "{name}");
        finish_load(&mut state).expect("the cooked file opens");
    }
    assert!(folder.join("sources").is_dir());
}
