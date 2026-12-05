//! `world ground` over installs built by hand: what it says of a position, and what a level of
//! DLC and a mode leave out of the bounds it asks.

use crate::world_fixture;

use std::sync::Arc;

use or_io::container::rpf::crypto::{NoOpCryptoProvider, RpfCryptoProvider};
use or_io::gta5::data::materials_palette::{MaterialPaletteEntry, MaterialPaletteSource};
use or_io::gta5::PhBoundGeometry;
use or_title::dlc::{ContentChangeSet, ContentChangeSetGroup};
use or_title::{
    build_mounted_game_with, ContentXml, DataFileEntry, DlcList, GtaInstall, SetupData,
};

use super::*;

use world_fixture::{
    cube, level_square, manifest_bytes, map_bytes, mesh_bound, mesh_bound_bytes, mount,
    sphere_bytes, write_archive, MapSpec,
};

/// Material words whose low byte is a row of [`palette`], the first with a bit above it.
const FLOOR: u64 = 0x1_0000_0002;
const ROOF: u64 = 0x0003;
const HILL: u64 = 0x0004;
/// A type past the last row of the palette, which has no name.
const SHOP: u64 = 0x00c8;

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| a.to_string()).collect()
}

/// A table of five materials, named for the test alone.
fn palette() -> MaterialPalette {
    let entries = ["zero", "one", "two", "three", "four"].map(|name| MaterialPaletteEntry {
        name: name.into(),
        fx_group: "none".into(),
        rgb: [0; 3],
    });
    MaterialPalette::from_runtime(entries.to_vec(), MaterialPaletteSource::NotLoaded)
}

/// A floor a hundred metres square at 10, and a roof over part of it at 14.
fn town() -> PhBoundGeometry {
    mesh_bound(
        &[
            [100.0, 100.0, 10.0],
            [200.0, 100.0, 10.0],
            [200.0, 200.0, 10.0],
            [100.0, 200.0, 10.0],
            [120.0, 120.0, 14.0],
            [140.0, 120.0, 14.0],
            [140.0, 140.0, 14.0],
            [120.0, 140.0, 14.0],
        ],
        &[[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]],
        &[FLOOR, ROOF],
        &[0, 0, 1, 1],
    )
}

fn hill() -> PhBoundGeometry {
    level_square([150.0, 150.0, 12.0], 30.0, HILL)
}

/// A ramp ten metres square that rises a metre for each metre along X, apart from the town.
fn ramp() -> PhBoundGeometry {
    mesh_bound(
        &[
            [300.0, 100.0, 0.0],
            [310.0, 100.0, 10.0],
            [310.0, 110.0, 10.0],
            [300.0, 110.0, 0.0],
        ],
        &[[0, 1, 2], [0, 2, 3]],
        &[HILL],
        &[0, 0],
    )
}

fn stored_z(g: &PhBoundGeometry, vertex: usize) -> f32 {
    g.vertex_position(vertex).expect("a vertex")[2]
}

/// Files of an archive, each by its path in it.
type Files = Vec<(&'static str, Vec<u8>)>;

/// The files of the town: its two maps, its floor, a hill over a corner of it, a file over
/// another corner that reads as no collider, and an interior's floor about its own origin,
/// which a third map, a mall apart from the town, places.
fn town_files() -> Files {
    let town_map = MapSpec::around(cube([100.0, 100.0, 0.0], 100.0));
    let hill_map = MapSpec::around(cube([150.0, 150.0, 0.0], 30.0));
    let mall_map = MapSpec {
        interiors: vec!["v_int_shop"],
        ..MapSpec::around(cube([600.0, 600.0, 0.0], 50.0))
    };
    vec![
        ("levels/m_town.ymap", map_bytes("m_town", &town_map)),
        ("levels/m_hill.ymap", map_bytes("m_hill", &hill_map)),
        ("levels/m_mall.ymap", map_bytes("m_mall", &mall_map)),
        ("levels/m_town_0.ybn", mesh_bound_bytes(town())),
        (
            "levels/m_town_2.ybn",
            sphere_bytes(cube([180.0, 180.0, 50.0], 15.0), f32::NAN),
        ),
        ("levels/m_hill_0.ybn", mesh_bound_bytes(hill())),
        ("levels/m_town_3.ybn", mesh_bound_bytes(ramp())),
        (
            "levels/v_int_shop_0.ybn",
            mesh_bound_bytes(level_square([-10.0, -10.0, 0.0], 20.0, SHOP)),
        ),
    ]
}

fn town_manifest() -> Vec<u8> {
    manifest_bytes(
        &[("m_town", &["m_town_0", "m_town_2", "m_town_3"])],
        &[("v_int_shop", &["v_int_shop_0"])],
    )
}

fn install() -> (tempfile::TempDir, PathBuf) {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let root = scratch.path().join("install");
    std::fs::create_dir(&root).expect("mkdir");
    let manifest = town_manifest();
    write_archive(&root, "common.rpf", &[("data/_manifest.ymf", manifest)]);
    write_archive(&root, "x64a.rpf", &town_files());
    (scratch, root)
}

/// What `world ground <args>` says of `game`: its lines and its JSON.
fn say(
    game: &MountedGame,
    root: &Path,
    kept: &Path,
    args: &[&str],
) -> (Vec<String>, serde_json::Value) {
    let args = strings(args);
    let asked = asked_of(&args).expect("a position");
    let (_, options) = mount_of(&args).expect("a mount");
    let (lines, json, not_kept) = said(game, root, kept, false, &asked, options.mode, &palette());
    assert!(not_kept.is_none(), "{not_kept:?}");
    (lines, json)
}

/// The path the index names a file of `x64a.rpf` by.
fn logical(leaf: &str) -> String {
    format!("platform:/levels/{leaf}")
}

const LOOKED: &str = "bounds file(s)";

#[test]
fn the_ground_is_said_with_its_height_its_material_and_the_file_it_is_in() {
    let (scratch, root) = install();
    let kept = scratch.path().join("world.index");
    let game = mount(&root);
    let (floor, roof) = (stored_z(&town(), 0), stored_z(&town(), 4));
    let top = stored_z(&hill(), 0);

    let (lines, json) = say(&game, &root, &kept, &["190", "110"]);
    let town_file = logical("m_town_0.ybn");
    assert_eq!(
        lines,
        [
            format!("Ground under (190, 110), the whole of its column: {floor:.3}"),
            format!("  at (190.000, 110.000, {floor:.3}), normal (0.000, 0.000, 1.000)"),
            format!("  material {FLOOR:#018x}, type 2 (two)"),
            format!("  from m_town_0  {town_file}"),
            format!(
                "  looked in 1 {LOOKED}; 0 did not read; 0 not loaded, which an interior places"
            ),
            format!("    asked     m_town_0  {town_file}"),
        ]
    );
    assert_eq!(json["at"], json!([190.0, 110.0]));
    assert_eq!(json["from"], json!(null));
    assert_eq!(json["rise"], json!(null));
    assert_eq!(json["slope"], json!(SLOPE));
    assert_eq!(json["ground"]["height"], json!(floor));
    assert_eq!(json["ground"]["position"], json!([190.0, 110.0, floor]));
    assert_eq!(
        json["ground"]["material"],
        json!({ "id": format!("{FLOOR:#018x}"), "type": 2, "name": "two" })
    );
    assert_eq!(
        json["ground"]["bound"],
        json!({ "name": "m_town_0", "logical": town_file })
    );
    assert_eq!(json["lookedIn"], json!([json["ground"]["bound"]]));
    assert_eq!(json["unread"], json!([]));
    assert_eq!(json["notLoaded"], json!([]));
    assert_eq!(json["notes"], json!([]));

    // Under the roof with no height, the roof; from between the two, the floor; and with a rise
    // that reaches the roof, the roof again.
    let height = |args: &[&str]| say(&game, &root, &kept, args).1["ground"]["height"].clone();
    assert_eq!(height(&["130", "130"]), json!(roof));
    assert_eq!(height(&["130", "130", "12"]), json!(floor));
    assert_eq!(height(&["130", "130", "12", "--rise", "3"]), json!(roof));
    let (lines, json) = say(&game, &root, &kept, &["--json", "130", "130", "12"]);
    assert_eq!(
        lines[0],
        format!("Ground under (130, 130, 12), from 1 m above it down: {floor:.3}")
    );
    assert_eq!(json["from"], json!(12.0));
    assert_eq!(json["rise"], json!(RISE));

    // Where the hill's file overlaps the town's, the higher surface and its file.
    let (lines, json) = say(&game, &root, &kept, &["160", "160"]);
    assert_eq!(json["ground"]["height"], json!(top));
    assert_eq!(json["ground"]["bound"]["name"], "m_hill_0");
    assert_eq!(json["ground"]["material"]["name"], "four");
    assert_eq!(json["lookedIn"].as_array().map(Vec::len), Some(2));
    assert!(lines.contains(&format!("  from m_hill_0  {}", logical("m_hill_0.ybn"))));
    assert!(lines.contains(&format!("    asked     m_town_0  {town_file}")));
    let under_the_hill = say(&game, &root, &kept, &["160", "160", "11", "--rise", "0.5"]).1;
    assert_eq!(under_the_hill["ground"]["bound"]["name"], "m_town_0");

    // The steepest ground asked for may be nearly level, and level ground is ground still.
    assert_eq!(height(&["190", "110", "--slope", "0.5"]), json!(floor));
    // A ramp at 45 degrees is ground as far as 60 and none as far as 30: half way up it, the
    // height between the two the file holds for its ends.
    let half_way = f64::from(stored_z(&ramp(), 0) + stored_z(&ramp(), 1)) * 0.5;
    let (lines, json) = say(&game, &root, &kept, &["305", "105"]);
    let on_the_ramp = json["ground"]["height"].as_f64().expect("the ramp");
    assert!((on_the_ramp - half_way).abs() < 1e-3, "{on_the_ramp}");
    assert!(
        lines[1].ends_with("normal (-0.707, 0.000, 0.707)"),
        "{}",
        lines[1]
    );
    assert_eq!(json["slope"], json!(60.0));
    let (lines, json) = say(&game, &root, &kept, &["305", "105", "--slope", "30"]);
    assert_eq!(json["ground"], json!(null));
    assert_eq!(json["slope"], json!(30.0));
    assert_eq!(
        lines[0],
        "No ground under (305, 105), the whole of its column"
    );
    assert_eq!(json["lookedIn"][0]["name"], "m_town_3");
}

/// The archive of `beta` that holds its map, which its one change set enables.
const BETA_LEVELS: &str = "dlc_beta:/levels.rpf";
const BETA_CHANGE_SET: &str = "BETA_MAP";

/// A pack's setup; with `map_group`, one whose map group of multiplayer alone names the pack's change set.
fn setup(name: &str, order: i32, map_group: bool) -> SetupData {
    let group = ContentChangeSetGroup {
        name_hash: "GROUP_MAP".into(),
        content_change_sets: vec![BETA_CHANGE_SET.to_string().into()],
    };
    SetupData {
        name_hash: name.into(),
        device_name: format!("dlc_{name}"),
        dat_file: "content.xml".into(),
        order,
        content_change_set_groups: map_group.then_some(group).into_iter().collect(),
        ..Default::default()
    }
}

/// The town, and two packs the DLC list names after it: `alpha`, which holds no map, and `beta`,
/// whose floor stands ten metres over the town's in an archive that a change set of multiplayer
/// alone enables.
fn install_with_packs() -> (tempfile::TempDir, PathBuf) {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let root = scratch.path().join("install");
    std::fs::create_dir(&root).expect("mkdir");
    let list = DlcList {
        paths: ["alpha", "beta"]
            .iter()
            .map(|pack| format!("dlcpacks:/{pack}/").into())
            .collect(),
    };
    write_archive(
        &root,
        "common.rpf",
        &[
            ("data/dlclist.xml", list.to_xml().into_bytes()),
            ("data/_manifest.ymf", town_manifest()),
        ],
    );
    write_archive(&root, "x64a.rpf", &town_files());
    let nothing = ContentXml::default();
    let levels = ContentXml {
        data_files: vec![DataFileEntry {
            filename: BETA_LEVELS.into(),
            file_type: "RPF_FILE".into(),
            disabled: true,
            ..Default::default()
        }],
        content_change_sets: vec![ContentChangeSet {
            name: BETA_CHANGE_SET.into(),
            files_to_enable: vec![BETA_LEVELS.to_string().into()],
            ..Default::default()
        }],
        ..Default::default()
    };
    let beta_map = MapSpec::around(cube([100.0, 100.0, 0.0], 100.0));
    let packs: [(&str, i32, ContentXml, Files); 2] = [
        ("alpha", 10, nothing, Vec::new()),
        (
            "beta",
            20,
            levels,
            vec![
                ("levels.rpf/m_beta.ymap", map_bytes("m_beta", &beta_map)),
                (
                    "levels.rpf/m_beta_0.ybn",
                    mesh_bound_bytes(level_square([100.0, 100.0, 20.0], 100.0, ROOF)),
                ),
            ],
        ),
    ];
    for (name, order, content, files) in packs {
        let folder = format!("x64/dlcpacks/{name}");
        std::fs::create_dir_all(root.join(&folder)).expect("mkdir");
        let setup = setup(name, order, name == "beta");
        let mut files = files;
        files.push(("setup2.xml", setup.to_xml().into_bytes()));
        files.push(("content.xml", content.to_xml().into_bytes()));
        write_archive(&root, &format!("{folder}/dlc.rpf"), &files);
    }
    (scratch, root)
}

/// The install at `root`, mounted as the flags of `args` say.
fn mounted_as(root: &Path, args: &[&str]) -> MountedGame {
    let (cutoff, options) = mount_of(&strings(args)).expect("the flags read");
    let install = GtaInstall {
        root: root.to_path_buf(),
    };
    let crypto: Arc<dyn RpfCryptoProvider> = Arc::new(NoOpCryptoProvider::new());
    build_mounted_game_with(&install, crypto, cutoff, options).expect("the install mounts")
}

#[test]
fn a_level_leaves_out_the_bounds_of_the_packs_after_it_and_the_story_those_multiplayer_alone_turns_on(
) {
    let (scratch, root) = install_with_packs();
    // One kept file for every level, so what one mount read is offered to the next.
    let kept = scratch.path().join("world.index");
    let floor = stored_z(&town(), 0);
    let raised = stored_z(&level_square([100.0, 100.0, 20.0], 100.0, ROOF), 0);
    assert!(raised > floor + 5.0);
    let ask = |args: &[&str]| say(&mounted_as(&root, args), &root, &kept, args);

    // With every pack, the ground of the column is the later pack's floor.
    let (lines, whole) = ask(&["190", "110"]);
    assert_eq!(whole["ground"]["height"], json!(raised));
    assert_eq!(whole["ground"]["bound"]["name"], "m_beta_0");
    assert_eq!(whole["lookedIn"].as_array().map(Vec::len), Some(2));
    assert_eq!(whole["notes"], json!([]));
    assert!(
        lines.iter().all(|line| !line.contains("note:")),
        "{lines:#?}"
    );

    // Stopped at the pack before it, the town's own floor, and the pack left out is named.
    let at_alpha = ["190", "110", "--level", "alpha"];
    let (lines, level) = ask(&at_alpha);
    assert_eq!(level["ground"]["height"], json!(floor));
    assert_eq!(level["ground"]["bound"]["name"], "m_town_0");
    assert_eq!(level["lookedIn"].as_array().map(Vec::len), Some(1));
    let note = "the level leaves out 1 of 2 listed pack(s) and their bounds: beta";
    assert_eq!(level["notes"], json!([note]));
    assert_eq!(lines.last(), Some(&format!("  note: {note}")));
    // The last pack of the list is every pack, and what was kept for a level serves it rightly.
    assert_eq!(ask(&["190", "110", "--level", "beta"]).1, whole);
    assert_eq!(ask(&at_alpha).1, level);

    // Story leaves out the change set that enables the later pack's archive, and multiplayer
    // takes it.
    let left_out = |mode: &str| -> Vec<String> {
        let game = mounted_as(&root, &["--mode", mode]);
        let packs = game.packs.iter();
        packs
            .flat_map(|pack| pack.change_sets_left_out.clone())
            .collect()
    };
    assert_eq!(left_out("story"), [BETA_CHANGE_SET]);
    assert_eq!(left_out("multiplayer"), Vec::<String>::new());
    // The archive that change set alone turns on gives the story no bounds file, so its ground
    // is the town's own, as with the pack left out; multiplayer's is the whole's. The verb says
    // what a mode leaves out.
    for (mode, expected) in [("story", &level), ("multiplayer", &whole)] {
        let (lines, in_mode) = ask(&["190", "110", "--mode", mode]);
        assert_eq!(in_mode["ground"], expected["ground"]);
        assert_eq!(in_mode["lookedIn"], expected["lookedIn"]);
        let note = in_mode["notes"][0].as_str().expect("a note");
        assert!(
            note.starts_with(&format!(
                "mounted as {mode}, which leaves out each bounds file of an archive no change \
                 set of the mode turns on"
            )),
            "{note}"
        );
        assert_eq!(lines.last(), Some(&format!("  note: {note}")));
        // What the mode did leave out is said: the change set stated for the other one.
        let stated = format!("; 1 change set(s) stated for the other mode: {BETA_CHANGE_SET}");
        assert_eq!(note.ends_with(&stated), mode == "story", "{note}");
        assert_eq!(note.contains("change set(s)"), mode == "story", "{note}");
    }
}
