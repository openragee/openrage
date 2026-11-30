//! A mount stops at a pack of the DLC list when asked to, and takes the map as story or as
//! multiplayer by the groups a pack's setup names its change sets under.
//!
//! Every install here is a scratch directory of unencrypted archives built by this file, so the
//! suite needs no keys and no game.

use std::path::Path;
use std::sync::Arc;

use or_io::container::rpf::crypto::{NoOpCryptoProvider, RpfCryptoProvider};
use or_io::container::rpf::RpfBuilder;
use or_title::dlc::{ContentChangeSet, ContentChangeSetGroup, MapChangeSet};
use or_title::vfs::{build_mounted_game, build_mounted_game_with, DlcCutoff};
use or_title::{
    ContentXml, DataFileEntry, DlcList, ExtraTitleUpdateData, GtaInstall, ListedPackState, MapMode,
    MountOptions, MountedGame, SetupData, TitleUpdateMount, VfsBuildError,
};

/// A file every pack holds, each with its own bytes.
const SHARED: &str = "shared.ydr";
/// A file only the last listed pack holds.
const ONLY_GAMMA: &str = "only_gamma.ydr";
/// A file only the title update's patch of the last listed pack holds.
const ONLY_GAMMA_PATCH: &str = "only_gamma_patch.ydr";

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

fn device(name: &str) -> String {
    format!("dlc_{name}")
}

/// A pack's `dlc.rpf` on disk, under the folder its name gives it: its two documents and `files`.
fn write_pack(root: &Path, setup: &SetupData, content: &ContentXml, files: &[(&str, &[u8])]) {
    let (setup_xml, content_xml) = (setup.to_xml(), content.to_xml());
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("setup2.xml", setup_xml.as_bytes()),
        ("content.xml", content_xml.as_bytes()),
    ];
    entries.extend_from_slice(files);
    let folder = root.join("x64/dlcpacks").join(&setup.name_hash);
    write(&folder.join("dlc.rpf"), &archive(&entries));
}

fn setup(name: &str, order: i32) -> SetupData {
    SetupData {
        name_hash: name.into(),
        device_name: device(name),
        dat_file: "content.xml".into(),
        order,
        ..Default::default()
    }
}

/// An install whose list holds `entries` in that order, with no pack on disk yet.
fn install_listing(name: &str, entries: &[&str]) -> (tempfile::TempDir, GtaInstall) {
    let scratch = tempfile::Builder::new()
        .prefix(&format!("or-title-level-{name}-"))
        .tempdir()
        .expect("scratch");
    let root = scratch.path().to_path_buf();
    let list = DlcList {
        paths: entries
            .iter()
            .map(|entry| entry.to_string().into())
            .collect(),
    };
    write(
        &root.join("common.rpf"),
        &archive(&[("data/dlclist.xml", list.to_xml().as_bytes())]),
    );
    (scratch, GtaInstall { root })
}

/// An install whose list names `alpha`, `beta` and `gamma` in that order, each mounting at the order given.
fn install(name: &str, orders: [i32; 3]) -> (tempfile::TempDir, GtaInstall) {
    let entries = ["alpha", "beta", "gamma"].map(|pack| format!("dlcpacks:/{pack}/"));
    let (scratch, install) = install_listing(name, &entries.each_ref().map(String::as_str));
    let root = &install.root;
    let [alpha, beta, gamma] = orders;
    let empty = ContentXml::default();
    write_pack(root, &setup("alpha", alpha), &empty, &[(SHARED, b"alpha")]);
    write_pack(root, &setup("beta", beta), &empty, &[(SHARED, b"beta")]);
    write_pack(
        root,
        &setup("gamma", gamma),
        &empty,
        &[(SHARED, b"gamma"), (ONLY_GAMMA, b"gamma")],
    );
    (scratch, install)
}

/// A title update whose table gives the device of each pack of `patches` the path beside it, holding `files`.
fn write_title_update_of(root: &Path, patches: &[(&str, &str)], files: &[(&str, &[u8])]) {
    let table = ExtraTitleUpdateData {
        mounts: patches
            .iter()
            .map(|(pack, path)| TitleUpdateMount {
                device_name: device(pack),
                path: path.to_string(),
            })
            .collect(),
    };
    let table = table.to_xml();
    let mut entries: Vec<(&str, &[u8])> =
        vec![("common/data/ExtraTitleUpdateData.meta", table.as_bytes())];
    entries.extend_from_slice(files);
    write(&root.join("update/update.rpf"), &archive(&entries));
}

/// A title update that patches `beta` and `gamma`, each from the folder its table names.
fn write_title_update(root: &Path) {
    write_title_update_of(
        root,
        &[
            ("beta", "update:/dlc_patch/beta/"),
            ("gamma", "update:/dlc_patch/gamma/"),
        ],
        &[
            ("dlc_patch/beta/shared.ydr", b"beta patch"),
            ("dlc_patch/gamma/shared.ydr", b"gamma patch"),
            ("dlc_patch/gamma/only_gamma_patch.ydr", b"gamma patch"),
        ],
    );
}

fn crypto() -> Arc<dyn RpfCryptoProvider> {
    Arc::new(NoOpCryptoProvider::new())
}

fn mount(install: &GtaInstall, cutoff: DlcCutoff) -> MountedGame {
    build_mounted_game(install, crypto(), cutoff).expect("the synthetic install mounts")
}

fn level(pack: &str) -> DlcCutoff {
    DlcCutoff::Level(pack.into())
}

/// The bytes a file name resolves to: the last copy the walk meets, as `Gta5` indexes an install.
fn resolve(game: &MountedGame, leaf: &str) -> Option<Vec<u8>> {
    let mut logical = None;
    game.for_each_entry(|facts| {
        if facts.leaf.eq_ignore_ascii_case(leaf) {
            logical = Some(facts.logical.clone());
        }
    });
    game.vfs.open(&logical?)
}

fn mounted(game: &MountedGame) -> Vec<&str> {
    game.packs.iter().map(|p| p.name_hash.as_str()).collect()
}

fn listed(game: &MountedGame) -> Vec<(&str, ListedPackState)> {
    (game.listed.iter())
        .map(|pack| (pack.name.as_str(), pack.state))
        .collect()
}

#[test]
fn a_level_set_to_the_second_of_three_packs_hides_the_third_and_keeps_the_seconds_copy() {
    let (_scratch, install) = install("second", [10, 20, 30]);
    let game = mount(&install, level("beta"));

    assert_eq!(mounted(&game), ["alpha", "beta"]);
    assert_eq!(
        resolve(&game, ONLY_GAMMA),
        None,
        "a file only the third pack holds does not resolve by name"
    );
    assert_eq!(
        game.vfs.open(&format!("{}:/{ONLY_GAMMA}", device("gamma"))),
        None,
        "nor by the third pack's device, which is not mounted"
    );
    assert_eq!(
        resolve(&game, SHARED).as_deref(),
        Some(&b"beta"[..]),
        "a file the second pack overrides resolves to the second pack's copy"
    );
}

#[test]
fn a_level_naming_a_pack_the_list_lacks_is_refused_with_its_name() {
    let (_scratch, install) = install("lacks", [10, 20, 30]);
    let refused = build_mounted_game(&install, crypto(), level("delta"));
    let Err(error) = refused else {
        panic!("a level the list lacks mounted")
    };
    assert!(
        matches!(&error, VfsBuildError::LevelNotListed { level, listed } if level == "delta" && *listed == 3),
        "{error:?}"
    );
    assert!(error.to_string().contains("`delta`"), "{error}");
}

fn walked(game: &MountedGame) -> Vec<String> {
    let mut out = Vec::new();
    game.for_each_entry(|facts| out.push(facts.logical.to_ascii_lowercase()));
    out
}

#[test]
fn the_title_updates_patch_of_a_pack_past_the_level_is_not_applied() {
    let (_scratch, install) = install("patch", [10, 20, 30]);
    write_title_update(&install.root);
    let gamma_patch = "update:/dlc_patch/gamma/";

    let all = mount(&install, DlcCutoff::All);
    assert_eq!(
        (all.vfs
            .open(&format!("{}:/{ONLY_GAMMA_PATCH}", device("gamma"))))
        .as_deref(),
        Some(&b"gamma patch"[..]),
        "with no level the patch lies over its pack: {:?}",
        all.diagnostics.messages()
    );
    assert!(walked(&all).iter().any(|l| l.starts_with(gamma_patch)));

    let game = mount(&install, level("beta"));
    assert_eq!(
        (game.vfs.open(&format!("{}:/{SHARED}", device("beta")))).as_deref(),
        Some(&b"beta patch"[..]),
        "the patch of a pack the level keeps still lies over it"
    );
    assert_eq!(
        game.vfs.open(&format!("{}:/{SHARED}", device("gamma"))),
        None
    );
    assert_eq!(
        resolve(&game, ONLY_GAMMA_PATCH),
        None,
        "a file only the left-out pack's patch holds does not resolve by name"
    );
    let walked = walked(&game);
    assert!(
        !walked.iter().any(|l| l.starts_with(gamma_patch)),
        "the walk skips the folder the table gives the left-out pack: {walked:?}"
    );
    assert!(
        walked
            .iter()
            .any(|l| l.starts_with("update:/dlc_patch/beta/")),
        "and no other folder"
    );
}

/// ⚠ The older cutoff, by a pack's name hash, reports the packs past it as left out too, so it keeps the same folders from the walk.
#[test]
fn a_pack_past_a_name_hash_is_left_out_of_the_walk_as_one_past_a_level_is() {
    let by_hash = || DlcCutoff::NameHash(setup("beta", 0).name_hash);

    let (_scratch, patched) = install("hash-patch", [10, 20, 30]);
    write_title_update(&patched.root);
    let game = mount(&patched, by_hash());
    assert_eq!(mounted(&game), ["alpha", "beta"]);
    assert_eq!(
        listed(&game).last(),
        Some(&("gamma", ListedPackState::LeftOut))
    );
    assert_eq!(
        (game.vfs.open(&format!("{}:/{SHARED}", device("beta")))).as_deref(),
        Some(&b"beta patch"[..]),
        "the patch of a pack that is kept still lies over it"
    );
    assert_eq!(
        resolve(&game, ONLY_GAMMA_PATCH),
        None,
        "a file only the left-out pack's patch holds does not resolve by name"
    );
    let walk = walked(&game);
    assert!(
        !walk
            .iter()
            .any(|l| l.starts_with("update:/dlc_patch/gamma/")),
        "the walk skips the folder the table gives the left-out pack: {walk:?}"
    );
    assert!(walk
        .iter()
        .any(|l| l.starts_with("update:/dlc_patch/beta/")));

    // The left-out pack held by the title update's archive is not walked through it either.
    let (_scratch, nested) = install("hash-nested", [10, 20, 30]);
    let install = nested;
    let on_disk = install.root.join("x64/dlcpacks/gamma/dlc.rpf");
    let gamma = std::fs::read(&on_disk).expect("gamma's archive");
    std::fs::remove_file(&on_disk).expect("gamma leaves the disk");
    write(
        &install.root.join("update/update.rpf"),
        &archive(&[("dlcpacks/gamma/dlc.rpf", &gamma)]),
    );
    let game = mount(&install, by_hash());
    assert_eq!(mounted(&game), ["alpha", "beta"]);
    assert_eq!(resolve(&game, ONLY_GAMMA), None);
    let walk = walked(&game);
    assert!(
        !walk
            .iter()
            .any(|l| l.starts_with("update:/dlcpacks/gamma/")),
        "{walk:?}"
    );
}

/// A change set that enables `file`, at the top level or inside a map's slice.
fn change_set(name: &str, file: &str, map_scoped: bool) -> ContentChangeSet {
    let enable = vec![file.to_string().into()];
    let mut set = ContentChangeSet {
        name: name.into(),
        ..Default::default()
    };
    if map_scoped {
        set.map_change_set_data = vec![MapChangeSet {
            associated_map: "gta5".into(),
            files_to_enable: enable,
            ..Default::default()
        }];
    } else {
        set.files_to_enable = enable;
    }
    set
}

fn group(name: &str, change_sets: &[&str]) -> ContentChangeSetGroup {
    ContentChangeSetGroup {
        name_hash: name.into(),
        content_change_sets: change_sets.iter().map(|c| c.to_string().into()).collect(),
    }
}

const ALWAYS: &str = "dlc_delta:/always.rpf";
const MULTIPLAYER_ONLY: &str = "dlc_delta:/mp.rpf";
const STORY_ONLY: &str = "dlc_delta:/sp.rpf";
const ON_DEMAND: &str = "dlc_delta:/on_demand.rpf";
const IN_NO_GROUP: &str = "dlc_delta:/in_no_group.rpf";

/// An install of one pack whose setup states a startup group, a map group for each mode and a
/// group of another name, and whose content holds one change set more than the groups name.
fn install_with_modes() -> (tempfile::TempDir, GtaInstall) {
    let scratch = tempfile::Builder::new()
        .prefix("or-title-mode-")
        .tempdir()
        .expect("scratch");
    let root = scratch.path().to_path_buf();
    let list = DlcList {
        paths: vec!["dlcpacks:/delta/".to_string().into()],
    };
    write(
        &root.join("common.rpf"),
        &archive(&[("data/dlclist.xml", list.to_xml().as_bytes())]),
    );
    let setup = SetupData {
        content_change_set_groups: vec![
            group("GROUP_STARTUP", &["DELTA_AUTOGEN"]),
            group("GROUP_MAP", &["DELTA_MAP"]),
            group("GROUP_MAP_SP", &["DELTA_MAP_SP"]),
            group("GROUP_ON_DEMAND", &["DELTA_ON_DEMAND"]),
        ],
        ..setup("delta", 10)
    };
    let files = [ALWAYS, MULTIPLAYER_ONLY, STORY_ONLY, ON_DEMAND, IN_NO_GROUP];
    let content = ContentXml {
        data_files: (files.iter())
            .map(|file| DataFileEntry {
                filename: file.to_string(),
                file_type: "RPF_FILE".into(),
                disabled: true,
                ..Default::default()
            })
            .collect(),
        content_change_sets: vec![
            change_set("DELTA_AUTOGEN", ALWAYS, false),
            change_set("DELTA_MAP", MULTIPLAYER_ONLY, true),
            change_set("DELTA_MAP_SP", STORY_ONLY, true),
            change_set("DELTA_ON_DEMAND", ON_DEMAND, false),
            change_set("DELTA_IN_NO_GROUP", IN_NO_GROUP, false),
        ],
        ..Default::default()
    };
    write_pack(&root, &setup, &content, &[]);
    (scratch, GtaInstall { root })
}

/// The data files of the one pack that the mount left enabled, and the pack's two lists of change sets.
fn in_mode(install: &GtaInstall, mode: Option<MapMode>) -> (Vec<String>, Vec<String>, Vec<String>) {
    let options = MountOptions {
        mode,
        ..MountOptions::default()
    };
    let game = build_mounted_game_with(install, crypto(), DlcCutoff::All, options)
        .expect("the synthetic install mounts");
    let [pack] = game.packs.as_slice() else {
        panic!("one pack mounts: {:?}", game.diagnostics.messages())
    };
    let enabled = (pack.data_files.iter())
        .filter(|file| !file.disabled)
        .map(|file| file.filename.clone())
        .collect();
    (
        enabled,
        pack.change_sets_left_out.clone(),
        pack.change_sets_unstated.clone(),
    )
}

#[test]
fn a_change_set_stated_for_multiplayer_applies_there_and_not_in_story_and_the_reverse() {
    let (_scratch, install) = install_with_modes();

    let (enabled, left_out, unstated) = in_mode(&install, Some(MapMode::Multiplayer));
    assert_eq!(enabled, [ALWAYS, MULTIPLAYER_ONLY, ON_DEMAND, IN_NO_GROUP]);
    assert_eq!(left_out, ["DELTA_MAP_SP"]);
    assert_eq!(unstated, ["DELTA_ON_DEMAND", "DELTA_IN_NO_GROUP"]);

    let (enabled, left_out, unstated) = in_mode(&install, Some(MapMode::Story));
    assert_eq!(enabled, [ALWAYS, STORY_ONLY, ON_DEMAND, IN_NO_GROUP]);
    assert_eq!(left_out, ["DELTA_MAP"]);
    assert_eq!(
        unstated,
        ["DELTA_ON_DEMAND", "DELTA_IN_NO_GROUP"],
        "a change set no group states a mode for applies in both and is named"
    );
}

#[test]
fn the_groups_of_a_pack_are_those_of_the_title_updates_copy_of_its_setup_and_a_copy_that_does_not_parse_is_named(
) {
    let (_scratch, install) = install_with_modes();
    let patches = [("delta", "update:/dlc_patch/delta/")];
    // The title update's copy of the setup states one group: the change set the pack's own names under none, for the story's map.
    let patched = SetupData {
        content_change_set_groups: vec![group("GROUP_MAP_SP", &["DELTA_IN_NO_GROUP"])],
        ..setup("delta", 10)
    };
    let patched = patched.to_xml();
    let copy = "dlc_patch/delta/setup2.xml";
    write_title_update_of(&install.root, &patches, &[(copy, patched.as_bytes())]);
    let (_, left_out, unstated) = in_mode(&install, Some(MapMode::Multiplayer));
    assert_eq!(left_out, ["DELTA_IN_NO_GROUP"]);
    assert_eq!(
        unstated,
        [
            "DELTA_AUTOGEN",
            "DELTA_MAP",
            "DELTA_MAP_SP",
            "DELTA_ON_DEMAND"
        ]
    );

    // A copy that does not parse leaves the pack's own groups standing, and the mount names it.
    write_title_update_of(
        &install.root,
        &patches,
        &[(copy, b"<SSetupData><deviceName>")],
    );
    let options = MountOptions {
        mode: Some(MapMode::Multiplayer),
        ..MountOptions::default()
    };
    let game = build_mounted_game_with(&install, crypto(), DlcCutoff::All, options)
        .expect("the synthetic install mounts");
    let said: Vec<_> = (game.diagnostics.messages().iter())
        .filter(|d| d.key == or_title::vfs::keys::SETUP2_PARSE_FAILED)
        .filter_map(|d| d.location.clone())
        .collect();
    assert_eq!(said, [format!("update:/{copy}")]);
    let [pack] = game.packs.as_slice() else {
        panic!("one pack mounts: {:?}", game.diagnostics.messages())
    };
    assert_eq!(pack.change_sets_left_out, ["DELTA_MAP_SP"]);
}
