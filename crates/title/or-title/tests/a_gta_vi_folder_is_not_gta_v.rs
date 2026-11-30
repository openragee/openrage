// Every folder here is written by the test: an Xbox package's root holds a
// `MicrosoftGame.Config` and a `common.rpf`, and its executable may be absent;
// a PlayStation 5 package's holds `sce_sys/param.json` and an `eboot.bin`.

use std::path::{Path, PathBuf};

use or_title::gta5::{Gta5, InstallError};
use or_title::Game;

const CONFIG: &str = "MicrosoftGame.Config";

/// A folder removed when the first of the pair drops, so hold it as long as the second is used.
fn scratch(name: &str) -> (tempfile::TempDir, PathBuf) {
    let scratch = tempfile::Builder::new()
        .prefix(&format!("or-title-gta-vi-{name}-"))
        .tempdir()
        .expect("scratch");
    let dir = scratch.path().to_path_buf();
    (scratch, dir)
}

fn write(dir: &Path, name: &str, bytes: &[u8]) {
    if let Some(parent) = Path::new(name).parent() {
        std::fs::create_dir_all(dir.join(parent)).expect("parents");
    }
    std::fs::write(dir.join(name), bytes).expect("write");
}

/// A GDK title config as the package spells one: a BOM, then a `<Game>` whose children include `<TitleId>`.
fn config(title_id: &str) -> Vec<u8> {
    let mut bytes = b"\xEF\xBB\xBF".to_vec();
    bytes.extend_from_slice(
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
             <Game configVersion=\"1\">\n  \
             <MSAAppId>0000000000000000</MSAAppId>\n  \
             <TitleId>{title_id}</TitleId>\n  \
             <ExecutableList>\n    \
             <Executable Name=\"game.exe\" Id=\"Game\" TargetDeviceFamily=\"Scarlett\" />\n  \
             </ExecutableList>\n\
             </Game>\n"
        )
        .as_bytes(),
    );
    bytes
}

/// The package root without its executable: the config and a `common.rpf`.
fn gta_vi_package(dir: &Path) {
    write(dir, CONFIG, &config("7952987A"));
    write(dir, "common.rpf", b"");
}

/// A PlayStation 5 package's root: a parameter file stating `title_id`, the `eboot.bin` every package carries, and a `common.rpf`.
fn ps5_package(dir: &Path, title_id: &str) {
    let params = format!("{{\"titleId\": \"{title_id}\"}}");
    write(dir, "sce_sys/param.json", params.as_bytes());
    write(dir, "eboot.bin", b"");
    write(dir, "common.rpf", b"");
}

#[test]
fn a_gta_vi_package_is_not_opened_as_gta_v() {
    let packages: [fn(&Path); 2] = [gta_vi_package, |dir| ps5_package(dir, "PPSA38500")];
    for package in packages {
        let (_scratch, dir) = scratch("not-gta5");
        package(&dir);

        match Gta5::at(&dir) {
            Err(InstallError::NotGta5 { title, .. }) => assert_eq!(title, "GTA VI"),
            Err(other) => panic!("refused for the wrong reason: {other}"),
            Ok(_) => panic!("a GTA VI package was taken for a GTA V install"),
        }
    }
}

#[test]
fn a_gta_v_install_is_not_gta_vi() {
    let (_scratch, dir) = scratch("gta5");
    write(&dir, "GTA5.exe", b"");
    write(&dir, "common.rpf", b"");
    assert_eq!(Game::detect_from_root(&dir), Some(Game::GtaVLegacy));

    write(&dir, "GTA5_Enhanced.exe", b"");
    assert_eq!(Game::detect_from_root(&dir), Some(Game::GtaVEnhanced));
}
