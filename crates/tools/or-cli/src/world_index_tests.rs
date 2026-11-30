//! `world index` and `world at` over an install built by hand.

use crate::world_fixture;

use super::*;

use world_fixture::{
    bound_bytes, cube, manifest_bytes, map_bytes, mount, types_bytes, write_archive, MapSpec,
};

/// Where the map whose parent the install lacks stands, far from the two others.
const LOST: [f32; 3] = [-3000.0, -3000.0, 0.0];

/// An install of three maps: one the parent of another and named a bound by a manifest, and one
/// whose parent the install lacks.
fn install() -> (tempfile::TempDir, PathBuf) {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let root = scratch.path().join("install");
    std::fs::create_dir(&root).expect("mkdir");
    let town = cube([100.0, 100.0, 0.0], 100.0);
    let shop = MapSpec {
        parent: "m_town",
        content_flags: 9,
        ..MapSpec::around(cube([120.0, 120.0, 0.0], 20.0))
    };
    let lost = MapSpec {
        parent: "m_gone",
        ..MapSpec::around(cube(LOST, 20.0))
    };
    let manifest = manifest_bytes(&[("m_town", &["m_town_0"])], &[]);
    write_archive(&root, "common.rpf", &[("data/_manifest.ymf", manifest)]);
    write_archive(
        &root,
        "x64a.rpf",
        &[
            (
                "levels/m_town.ymap",
                map_bytes("m_town", &MapSpec::around(town)),
            ),
            ("levels/m_shop.ymap", map_bytes("m_shop", &shop)),
            ("levels/m_lost.ymap", map_bytes("m_lost", &lost)),
            (
                "levels/m_town_0.ybn",
                bound_bytes(cube([110.0, 110.0, 0.0], 50.0)),
            ),
            (
                "levels/m_shop_0.ybn",
                bound_bytes(cube([900.0, 900.0, 0.0], 5.0)),
            ),
            (
                "types/props.ytyp",
                types_bytes("props", &[("prop_a", cube([-1.0; 3], 2.0), 80.0)]),
            ),
        ],
    );
    (scratch, root)
}

#[test]
fn the_index_verb_says_what_it_holds_and_what_it_read_again() {
    let (scratch, root) = install();
    let kept = scratch.path().join("world.index");

    let game = mount(&root);
    let (index, report) = indexed(&game, &root, &kept, false);
    let first = index_lines(&index, &report, &root, &kept);
    let said = |lines: &[String], words: &str| lines.iter().any(|line| line.contains(words));
    assert!(
        said(&first, "none was read, so every archive was"),
        "{first:#?}"
    );
    assert!(
        said(&first, "2 archive(s), 2 read, 7 file(s) opened"),
        "{first:#?}"
    );
    assert!(said(&first, "    read common.rpf"), "{first:#?}");
    assert!(said(&first, "    read x64a.rpf"), "{first:#?}");
    assert!(
        said(&first, "3 map(s), 0 that did not read as one; 1 name a parent the install holds, 1 one it lacks"),
        "{first:#?}"
    );
    assert!(
        said(
            &first,
            "1 type file(s), 0 that did not read as one; 1 archetype(s)"
        ),
        "{first:#?}"
    );
    assert!(
        said(&first, "bounds named for 1 map group(s) and 0 interior(s)"),
        "{first:#?}"
    );
    assert!(
        said(&first, "2 bound(s), 0 with no box read; 2 carried"),
        "{first:#?}"
    );

    let game = mount(&root);
    let (index, report) = indexed(&game, &root, &kept, false);
    let second = index_lines(&index, &report, &root, &kept);
    assert!(
        said(&second, "of the install as it stands, so nothing was read"),
        "{second:#?}"
    );
    assert!(
        said(&second, "2 archive(s), 0 read, 0 file(s) opened"),
        "{second:#?}"
    );
    assert!(!said(&second, "    read "), "{second:#?}");
    assert_eq!(
        second[3..],
        first[5..],
        "what the index holds is said the same from a kept one"
    );

    let json = index_json(&index, &report, &root, &kept);
    assert_eq!(json["kept"], "current");
    assert_eq!(json["maps"], 3);
    assert_eq!(json["read"], json!([]));

    // `--fresh` reads every archive whatever is kept, and keeps what it read.
    let whole = std::fs::read(&kept).expect("kept");
    std::fs::write(&kept, b"not what was kept").expect("written");
    let (_, report) = indexed(&mount(&root), &root, &kept, true);
    assert_eq!(report.read, ["common.rpf", "x64a.rpf"]);
    assert!(
        matches!(report.kept, KeptState::Absent),
        "{:?}",
        report.kept
    );
    assert_eq!(std::fs::read(&kept).expect("kept anew"), whole);
    let (_, report) = indexed(&mount(&root), &root, &kept, false);
    assert!(
        matches!(report.kept, KeptState::Current),
        "{:?}",
        report.kept
    );
}

#[test]
fn an_install_has_one_kept_index_of_its_own_under_the_configuration_folder() {
    let (a, b) = (Path::new("/games/one"), Path::new("/games/two"));
    let Some(of_a) = default_kept(a, None) else {
        // No configuration directory on this machine: `open` asks for `--kept`.
        return;
    };
    assert_eq!(default_kept(a, None), Some(of_a.clone()));
    assert_ne!(default_kept(b, None), Some(of_a.clone()));
    assert_eq!(of_a.extension().and_then(|e| e.to_str()), Some("index"));
    let folder = of_a.parent().expect("a folder");
    assert_eq!(
        folder.file_name().and_then(|n| n.to_str()),
        Some(KEPT_FOLDER)
    );
    assert_eq!(folder.parent(), or_title::config::config_dir().as_deref());
}

#[test]
fn the_at_verb_answers_a_position_with_its_maps_and_its_bounds() {
    let (scratch, root) = install();
    let kept = scratch.path().join("world.index");
    let game = mount(&root);
    let (index, _) = indexed(&game, &root, &kept, false);

    let inside = at_lines(&index, Vec3::new(130.0, 130.0, 10.0));
    assert_eq!(
        inside,
        [
            "At (130, 130, 10): 2 map(s) whose streaming extents hold it, 1 bound(s) whose box does",
            "  map    m_shop  platform:/levels/m_shop.ymap  parent m_town  flags 0x0  contentFlags 0x9",
            "  map    m_town  platform:/levels/m_town.ymap  flags 0x0  contentFlags 0x0",
            "  bound  m_town_0  platform:/levels/m_town_0.ybn",
            "           carried by m_town, by a manifest's map group",
        ]
    );
    let far = at_lines(&index, Vec3::new(902.0, 902.0, 2.0));
    assert_eq!(
        far,
        [
            "At (902, 902, 2): 0 map(s) whose streaming extents hold it, 1 bound(s) whose box does",
            "  bound  m_shop_0  platform:/levels/m_shop_0.ybn",
            "           carried by m_shop, by its filename, and it lies outside that map's streaming extents",
        ]
    );
    // A parent the install lacks is said by its number, having no name to say.
    let lost = at_lines(&index, Vec3::from(LOST) + Vec3::splat(10.0));
    let gone = or_io::string_hash(b"m_gone");
    assert_eq!(
        lost[1..],
        [format!(
            "  map    m_lost  platform:/levels/m_lost.ymap  parent {gone:#010X}  flags 0x0  contentFlags 0x0"
        )]
    );
    let nowhere = at_lines(&index, Vec3::new(-4000.0, 0.0, 0.0));
    assert_eq!(nowhere.len(), 1, "{nowhere:#?}");
    assert!(nowhere[0].contains("0 map(s)") && nowhere[0].contains("0 bound(s)"));

    let json = at_json(&index, Vec3::new(130.0, 130.0, 10.0));
    assert_eq!(json["maps"][0]["parent"], "m_town");
    assert_eq!(json["maps"][1]["parent"], serde_json::Value::Null);
    assert_eq!(json["bounds"][0]["carriedBy"][0]["name"], "m_town");
}
