//! `dlc-list` asked for a level of DLC and a mode, over an install of unencrypted archives built here.

use std::path::Path;
use std::sync::Arc;

use or_io::container::rpf::crypto::{NoOpCryptoProvider, RpfCryptoProvider};
use or_io::container::rpf::RpfBuilder;
use or_title::dlc::{ContentChangeSet, ContentChangeSetGroup};
use or_title::{ContentXml, DataFileEntry, DlcList, SetupData};

use super::*;

fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = RpfBuilder::default();
    for (path, body) in entries {
        builder
            .insert_with(path, *body, false)
            .expect("add an entry");
    }
    builder.to_bytes().expect("save")
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
    std::fs::write(path, bytes).expect("write");
}

fn write_pack(root: &Path, setup: &SetupData, content: &ContentXml) {
    write(
        &root
            .join("x64/dlcpacks")
            .join(&setup.name_hash)
            .join("dlc.rpf"),
        &archive(&[
            ("setup2.xml", setup.to_xml().as_bytes()),
            ("content.xml", content.to_xml().as_bytes()),
        ]),
    );
}

fn setup(name: &str, order: i32, groups: &[(&str, &str)]) -> SetupData {
    SetupData {
        name_hash: name.into(),
        device_name: format!("dlc_{name}"),
        dat_file: "content.xml".into(),
        order,
        content_change_set_groups: groups
            .iter()
            .map(|(group, change_set)| ContentChangeSetGroup {
                name_hash: group.to_string(),
                content_change_sets: vec![change_set.to_string().into()],
            })
            .collect(),
        ..Default::default()
    }
}

/// A content document of one disabled data file for each change set, which that change set enables.
fn content(change_sets: &[&str]) -> ContentXml {
    let file = |name: &str| format!("dlc_alpha:/{}.rpf", name.to_ascii_lowercase());
    ContentXml {
        data_files: (change_sets.iter())
            .map(|name| DataFileEntry {
                filename: file(name),
                file_type: "RPF_FILE".into(),
                disabled: true,
                ..Default::default()
            })
            .collect(),
        content_change_sets: (change_sets.iter())
            .map(|name| ContentChangeSet {
                name: name.to_string(),
                files_to_enable: vec![file(name).into()],
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

/// An install listing `alpha`, whose setup states a map group for each mode, then `beta`.
fn install() -> (tempfile::TempDir, GtaInstall) {
    let scratch = tempfile::Builder::new()
        .prefix("or-cli-dlc-list-")
        .tempdir()
        .expect("scratch");
    let root = scratch.path().to_path_buf();
    let list = DlcList {
        paths: ["alpha", "beta"]
            .iter()
            .map(|pack| format!("dlcpacks:/{pack}/").into())
            .collect(),
    };
    write(
        &root.join("common.rpf"),
        &archive(&[("data/dlclist.xml", list.to_xml().as_bytes())]),
    );
    write_pack(
        &root,
        &setup(
            "alpha",
            10,
            &[("GROUP_MAP", "ALPHA_MAP"), ("GROUP_MAP_SP", "ALPHA_SP")],
        ),
        &content(&["ALPHA_MAP", "ALPHA_SP", "ALPHA_LOOSE"]),
    );
    write_pack(&root, &setup("beta", 20, &[]), &ContentXml::default());
    (scratch, GtaInstall { root })
}

fn mounted(install: &GtaInstall, level: Option<&str>, mode: Option<&str>) -> MountedGame {
    let (cutoff, options) = dlc_list_mount(None, level, mode).expect("the flags read");
    let crypto: Arc<dyn RpfCryptoProvider> = Arc::new(NoOpCryptoProvider::new());
    build_mounted_game_with(install, crypto, cutoff, options).expect("the synthetic install mounts")
}

fn mode_of(word: Option<&str>) -> Option<MapMode> {
    word.map(|word| MapMode::from_label(word).expect("a mode"))
}

fn notes(install: &GtaInstall, level: Option<&str>, mode: Option<&str>) -> Vec<String> {
    dlc_list_notes(&mounted(install, level, mode), mode_of(mode))
}

#[test]
fn the_text_is_a_row_for_each_mounted_pack_their_count_and_then_the_notes() {
    let (_scratch, install) = install();
    let text = dlc_list_text(
        &mounted(&install, Some("alpha"), Some("story")),
        mode_of(Some("story")),
    );
    let [row, blank, count, below @ ..] = text.as_slice() else {
        panic!("a row, a blank line and a count: {text:?}")
    };
    assert!(row.starts_with("  0  alpha "), "{row}");
    let pack = Path::new("x64")
        .join("dlcpacks")
        .join("alpha")
        .join("dlc.rpf");
    assert!(row.ends_with(&*pack.to_string_lossy()), "{row}");
    assert_eq!((blank.as_str(), count.as_str()), ("", "1 pack(s)"));
    assert_eq!(below, notes(&install, Some("alpha"), Some("story")));
    assert!(!below.is_empty());

    let whole = dlc_list_text(&mounted(&install, None, None), None);
    assert_eq!(
        whole.len(),
        4,
        "two rows, a blank line and a count: {whole:?}"
    );
    assert_eq!(whole[3], "2 pack(s)");
}

/// ⚠ A pack the list names and the install lacks is skipped, which is not left out.
#[test]
fn a_listed_pack_that_did_not_mount_is_not_named_as_left_out() {
    let (_scratch, install) = install();
    std::fs::remove_file(install.root.join("x64/dlcpacks/alpha/dlc.rpf")).expect("alpha leaves");
    let game = mounted(&install, Some("alpha"), None);
    assert_eq!(packs_left_out(&game), ["beta"]);
    assert_eq!(packs_left_out(&mounted(&install, None, None)), [""; 0]);
}
