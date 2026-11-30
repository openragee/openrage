//! Whether a game install will read its `mods` overlay is decided by file names beside the executable.
//!
//! ⚠ Each case builds a synthetic install directory of empty files and varies
//! one name, so a rule that read the wrong edition's list, or the wrong half
//! of the pair, fails one of them. Nothing is run or loaded.

use std::path::Path;

use or_title::game::overlay_loader::{check_overlay_loader, OverlayLoaderReport};
use or_title::Game;

fn install(files: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("scratch");
    for name in files {
        std::fs::write(dir.path().join(name), b"").expect("a stand-in file");
    }
    dir
}

fn report(game: Game, root: &Path) -> OverlayLoaderReport {
    check_overlay_loader(game.profile(), root).expect("the folder reads")
}

fn legacy(files: &[&str]) -> OverlayLoaderReport {
    report(Game::GtaVLegacy, install(files).path())
}

fn enhanced(files: &[&str]) -> OverlayLoaderReport {
    report(Game::GtaVEnhanced, install(files).path())
}

#[test]
fn a_legacy_install_with_no_loader_does_not_read_the_overlay() {
    let said = legacy(&["GTA5.exe", "common.rpf"]);
    assert!(
        !said.reads(),
        "an install holding no plugin and no ASI loader reads nothing from mods"
    );
    assert!(said.lacks_redirect());
    assert!(said.loader.is_none());
    assert!(said.redirects.is_empty());
}

#[test]
fn an_enhanced_plugin_without_its_own_loader_needs_the_loader_enhanced_loads() {
    let bare = enhanced(&["GTA5_Enhanced.exe", "RageOpenV.asi"]);
    assert!(!bare.reads() && bare.lacks_loader());

    let legacy_loader = enhanced(&["GTA5_Enhanced.exe", "RageOpenV.asi", "dinput8.dll"]);
    assert!(
        !legacy_loader.reads(),
        "dinput8.dll is the name Legacy loads, not Enhanced"
    );

    for loader in ["xinput1_4.dll", "dsound.dll"] {
        let said = enhanced(&["GTA5_Enhanced.exe", "RageOpenV.asi", loader]);
        assert!(said.reads(), "RageOpenV.asi with {loader}");
    }
}

#[test]
fn a_folder_that_cannot_be_read_is_an_error_and_not_a_verdict() {
    let gone = install(&[]).path().join("not-there");
    assert!(check_overlay_loader(Game::GtaVLegacy.profile(), &gone).is_err());
}
