use or_project::gta6_mod::ModFile;

use super::*;
use crate::state::prefs::Game;

/// Every file under `root` with its bytes, by its path under `root`, sorted.
fn files_under(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("the folder lists") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let bytes = std::fs::read(&path).expect("the file reads");
            let under = path
                .strip_prefix(root)
                .expect("under the root")
                .to_path_buf();
            out.push((under, bytes));
        }
    }
    out.sort();
    out
}

/// A package `name` in `dir` whose one file replaces the row `row` of `source.rpf`.
fn package(dir: &Path, name: &str, row: &str) -> PathBuf {
    let folder = dir.join(name);
    std::fs::create_dir_all(folder.join("bodies")).expect("the package folder is made");
    let body = "bodies/0000_row.bin";
    std::fs::write(folder.join(body), name.as_bytes()).expect("the body is written");
    let package = ModPackage {
        name: name.to_owned(),
        version: "1".to_owned(),
        author: "a test".to_owned(),
        about: String::new(),
        files: vec![ModFile {
            archive: "source.rpf".to_owned(),
            row: vec![row.to_owned()],
            body: body.to_owned(),
        }],
    };
    package.write(&folder).expect("the package is written");
    folder
}

/// An app whose active game is a GTA VI install at `install`.
fn app_on(install: &Path) -> AppState {
    let mut state = AppState::new();
    state.documents.clear();
    state
        .prefs
        .game_paths
        .set(Game::GtaVI, Some(install.to_path_buf()));
    state.prefs.active_game = Some(Game::GtaVI);
    state
}

#[test]
fn the_question_is_asked_before_anything_is_installed_and_a_no_changes_nothing() {
    let config = tempfile::tempdir().expect("a scratch configuration");
    crate::state::prefs::keep_prefs_in(config.path());
    let install = tempfile::tempdir().expect("a scratch install");
    std::fs::write(
        install.path().join("source.rpf"),
        b"an archive of the game folder",
    )
    .expect("the archive stand-in is written");
    let before = files_under(install.path());
    let packages = tempfile::tempdir().expect("a scratch folder of packages");
    let first = package(packages.path(), "First", "data/a.bin");
    let second = package(packages.path(), "Second", "data/a.bin");

    let mut state = app_on(install.path());
    assert!(state.add_gta6_package(first.clone()));
    assert!(state.add_gta6_package(second.clone()));
    assert!(
        !state.add_gta6_package(first.clone()),
        "a folder is listed once"
    );
    let mods = state.panels.peek::<Gta6Mods>().expect("the list is held");
    assert_eq!(mods.folders, [first.clone(), second.clone()]);
    assert_eq!(mods.conflicts.len(), 1, "both change one row");

    state.ask_apply_gta6_packages(false);
    let asked = state
        .gta6_apply_question()
        .expect("the question waits")
        .clone();
    assert_eq!(asked.folders, [first.clone(), second.clone()]);
    assert_eq!(asked.replaced, ["source.rpf"]);
    assert_eq!(asked.conflicts, 1);
    let said = asked.said().join(" ");
    for named in [
        "source.rpf",
        "First, Second",
        ".openrage/originals",
        "no run of the game",
    ] {
        assert!(said.contains(named), "`{named}` is not said: {said}");
    }
    assert!(
        state.mod_package_job().is_none(),
        "nothing runs before the answer"
    );
    assert_eq!(
        files_under(install.path()),
        before,
        "asking touches nothing"
    );

    state.answer_gta6_apply(false);
    assert!(
        state.gta6_apply_question().is_none(),
        "the answer closes it"
    );
    assert!(state.mod_package_job().is_none(), "a no starts nothing");
    assert_eq!(files_under(install.path()), before, "a no changes nothing");

    // The order is kept for the install, and a new app reads it back as it was left.
    state.move_gta6_package(1, true);
    let mut again = app_on(install.path());
    again.refresh_gta6_packages();
    let mods = again.panels.peek::<Gta6Mods>().expect("the list is held");
    assert_eq!(mods.folders, [second, first]);
    assert_eq!(files_under(install.path()), before);
}

#[test]
fn taking_every_package_out_asks_first_and_names_no_archive_replaced() {
    let config = tempfile::tempdir().expect("a scratch configuration");
    crate::state::prefs::keep_prefs_in(config.path());
    let install = tempfile::tempdir().expect("a scratch install");
    std::fs::write(
        install.path().join("source.rpf"),
        b"an archive of the game folder",
    )
    .expect("the archive stand-in is written");
    let before = files_under(install.path());

    let mut state = app_on(install.path());
    state.ask_apply_gta6_packages(true);
    let asked = state
        .gta6_apply_question()
        .expect("the question waits")
        .clone();
    assert!(asked.folders.is_empty() && asked.replaced.is_empty());
    let said = asked.said().join(" ");
    assert!(said.contains("taken out"), "{said}");
    assert!(
        !said.contains("patched copy") && !said.contains("does not fit"),
        "a take-out names no install sentence: {said}"
    );
    state.answer_gta6_apply(false);
    assert!(state.mod_package_job().is_none());
    assert_eq!(files_under(install.path()), before);
}
