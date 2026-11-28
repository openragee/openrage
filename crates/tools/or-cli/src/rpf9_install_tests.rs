//! `rpf9 tree-install`, `rpf9 pack` and `rpf9 extract --kind`/`--dry-run` on synthetic archives, and
//! the install tree over a real build where one is given.

use super::super::{extract_entries, find, Pick, Scope};
use super::*;
use fixture::Body;
use or_io::gta6::hash::name_hash64;

#[allow(clippy::duplicate_mod)]
#[path = "rpf9_fixture.rs"]
mod fixture;

fn resolver_of(names: &[&str]) -> NameResolver {
    let mut resolver = NameResolver::new();
    for name in names {
        resolver.insert(name_hash64(name.as_bytes()), *name);
    }
    resolver
}

const NAMES: [&str; 6] = [
    "common/shared.dat",
    "only/root.dat",
    "child.rpf",
    "inner/a.pso",
    "top.ydr",
    "doc.pso",
];

fn child() -> Vec<u8> {
    fixture::archive(&[("inner/a.pso", Body::Zlib(fixture::pso("zq_alpha")))])
}

/// An archive at the root named to sort after `pack/` by path, and a pack archive naming one of
/// its paths again and holding a nested archive.
fn install() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temp dir");
    let root = fixture::archive(&[
        ("common/shared.dat", Body::Raw(vec![1; 16])),
        ("only/root.dat", Body::Raw(vec![2; 8])),
    ]);
    std::fs::write(dir.path().join("z.rpf"), root).expect("write the root archive");
    let pack = fixture::archive(&[
        ("common/shared.dat", Body::Raw(vec![3; 32])),
        ("child.rpf", Body::Nested(child())),
    ]);
    let folder = dir.path().join("pack").join("p1");
    std::fs::create_dir_all(&folder).expect("make the pack folder");
    std::fs::write(folder.join("a.rpf"), pack).expect("write the pack archive");
    dir
}

/// The paths of `tree`, each with the archive that gives it, its real size and its shadowed count.
fn given(tree: &Tree) -> Vec<(&str, &Path, Option<u64>, usize)> {
    (tree.paths.iter())
        .map(|(path, g)| {
            let archive = tree.archives[g.archive].as_path();
            (path.as_str(), archive, g.size, g.shadowed)
        })
        .collect()
}

#[test]
fn a_pack_folder_of_no_setup_keeps_its_paths_under_its_folder_and_shadows_no_base_path() {
    let dir = install();
    let root = dir.path();
    let tree = do_tree_install(root, &fixture::keys(), &resolver_of(&NAMES)).expect("the tree");
    let (at_root, pack) = (
        root.join("z.rpf"),
        root.join("pack").join("p1").join("a.rpf"),
    );
    assert_eq!(tree.archives, vec![at_root.clone(), pack.clone()]);
    assert_eq!(tree.devices, vec![None, Some("pack/p1".to_string())]);
    assert_eq!(tree.refused, 0);

    let pso = fixture::pso("zq_alpha").len() as u64;
    assert_eq!(
        given(&tree),
        vec![
            ("common/shared.dat", at_root.as_path(), Some(16), 0),
            ("only/root.dat", at_root.as_path(), Some(8), 0),
            (
                "pack/p1:/child.rpf/inner/a.pso",
                pack.as_path(),
                Some(pso),
                0
            ),
            ("pack/p1:/common/shared.dat", pack.as_path(), Some(32), 0),
        ]
    );

    let lines = tree_lines(root, &tree);
    let shared = (lines.iter())
        .find(|l| l.starts_with("pack/p1:/common/shared.dat\t"))
        .expect("the pack's copy is listed");
    let from = Path::new("pack").join("p1").join("a.rpf");
    assert_eq!(
        shared,
        &format!("pack/p1:/common/shared.dat\t{}\tfile\t32", from.display())
    );
}

/// A setup stating `device` as its device name, `name` as its name hash and `order`.
fn device_setup_xml(device: &str, name: &str, order: i32) -> String {
    format!(
        "<SSetupData><deviceName>{device}</deviceName><nameHash>{name}</nameHash>\
         <type>EXTRACONTENT_COMPAT_PACK</type><order value=\"{order}\"/></SSetupData>"
    )
}

#[test]
fn a_pack_path_is_keyed_by_its_device_and_never_shadows_the_base_path_of_the_same_name() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let root = dir.path();
    let base = fixture::archive(&[("data/a.xml", Body::Raw(vec![1; 16]))]);
    std::fs::write(root.join("base.rpf"), base).expect("write the base archive");
    let folder = root.join("pack").join("p");
    std::fs::create_dir_all(&folder).expect("make the pack folder");
    let setup = device_setup_xml("dlc_p", "p", 1).into_bytes();
    let setup_len = setup.len() as u64;
    let pack = fixture::archive(&[
        ("data/a.xml", Body::Raw(vec![2; 32])),
        ("setup.xml", Body::Chunked(vec![(setup, true)])),
    ]);
    std::fs::write(folder.join("p.rpf"), pack).expect("write the pack archive");

    let names = resolver_of(&["data/a.xml", "setup.xml"]);
    let tree = do_tree_install(root, &fixture::keys(), &names).expect("the tree");
    assert_eq!(tree.devices, vec![None, Some("dlc_p".to_string())]);
    let (at_root, pack) = (root.join("base.rpf"), folder.join("p.rpf"));
    assert_eq!(
        given(&tree),
        vec![
            ("data/a.xml", at_root.as_path(), Some(16), 0),
            ("dlc_p:/data/a.xml", pack.as_path(), Some(32), 0),
            ("dlc_p:/setup.xml", pack.as_path(), Some(setup_len), 0),
        ]
    );
}

#[test]
fn two_archives_of_one_pack_folder_share_its_device_and_the_later_gives_the_path() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let root = dir.path();
    let folder = root.join("pack").join("p");
    std::fs::create_dir_all(&folder).expect("make the pack folder");
    let first = fixture::archive(&[
        ("x", Body::Raw(vec![1; 16])),
        (
            "setup.xml",
            Body::Chunked(vec![(device_setup_xml("dlc_p", "p", 1).into_bytes(), true)]),
        ),
    ]);
    std::fs::write(folder.join("a.rpf"), first).expect("write the first archive");
    let second = fixture::archive(&[("x", Body::Raw(vec![2; 48]))]);
    std::fs::write(folder.join("b.rpf"), second).expect("write the second archive");

    let names = resolver_of(&["x", "setup.xml"]);
    let tree = do_tree_install(root, &fixture::keys(), &names).expect("the tree");
    let device = Some("dlc_p".to_string());
    assert_eq!(tree.devices, vec![device.clone(), device]);
    let x = &tree.paths["dlc_p:/x"];
    assert_eq!(
        (&tree.archives[x.archive], x.size, x.shadowed),
        (&folder.join("b.rpf"), Some(48), 1)
    );
    assert_eq!(
        (tree.paths.keys()).filter(|p| p.ends_with("x")).count(),
        1,
        "one path at the one device: {:?}",
        tree.paths.keys().collect::<Vec<_>>()
    );
}

#[test]
fn the_pack_lists_a_root_archive_holds_order_packs_that_tie() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let root = dir.path();
    let a = write_pack(root, "a", 1, 1);
    let b = write_pack(root, "b", 1, 2);
    let names = resolver_of(&["common/shared.dat", "setup.xml", "data/dlclist.xml"]);
    let tree = do_tree_install(root, &fixture::keys(), &names).expect("the tree");
    assert_eq!(
        tree.archives,
        vec![a.clone(), b.clone()],
        "no list: by path"
    );
    assert!(tree.listed.is_empty());

    let list = "<SMandatoryPacksData><Paths><Item>pack:/B/</Item><Item>pack:/none/</Item>\
                <Item>pack:/a/</Item></Paths></SMandatoryPacksData>";
    let base = fixture::archive(&[(
        "data/dlclist.xml",
        Body::Chunked(vec![(list.as_bytes().to_vec(), true)]),
    )]);
    std::fs::write(root.join("common.rpf"), base).expect("write the root archive");
    let tree = do_tree_install(root, &fixture::keys(), &names).expect("the tree");
    let folder = |f: &str| root.join("pack").join(f);
    assert_eq!(tree.listed, vec![folder("b"), folder("a")]);
    assert_eq!(tree.archives, vec![root.join("common.rpf"), b, a]);
}

#[test]
fn the_root_archives_mount_before_the_packs() {
    let root = Path::new("build");
    let order = mount_order(
        root,
        vec![
            root.join("pack").join("b").join("b.rpf"),
            root.join("z.rpf"),
            root.join("pack").join("a").join("a.rpf"),
            root.join("a.rpf"),
        ],
        &Registry::default(),
        &[],
    );
    assert_eq!(
        order,
        vec![
            root.join("a.rpf"),
            root.join("z.rpf"),
            root.join("pack").join("a").join("a.rpf"),
            root.join("pack").join("b").join("b.rpf"),
        ]
    );
}

fn setup_xml(name: &str, order: i32) -> String {
    format!(
        "<SSetupData><nameHash>{name}</nameHash><type>EXTRACONTENT_COMPAT_PACK</type>\
         <order value=\"{order}\"/></SSetupData>"
    )
}

/// A pack archive at `pack/<folder>/<folder>.rpf` whose setup states `order`, naming `shared`.
fn write_pack(root: &Path, folder: &str, order: i32, shared: u8) -> PathBuf {
    let archive = fixture::archive(&[
        ("common/shared.dat", Body::Raw(vec![shared; 16])),
        (
            "setup.xml",
            Body::Chunked(vec![(setup_xml(folder, order).into_bytes(), true)]),
        ),
    ]);
    let dir = root.join("pack").join(folder);
    std::fs::create_dir_all(&dir).expect("make the pack folder");
    let path = dir.join(format!("{folder}.rpf"));
    std::fs::write(&path, archive).expect("write the pack archive");
    path
}

#[test]
fn the_pack_whose_setup_states_order_1_mounts_before_order_2_whatever_their_paths() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let root = dir.path();
    let later = write_pack(root, "a", 2, 1);
    let first = write_pack(root, "b", 1, 2);
    let names = resolver_of(&["common/shared.dat", "setup.xml"]);
    let registry = pack_registry(root, &build_archives(root), &fixture::keys());
    assert_eq!(registry.packs.len(), 2, "both setups are read");

    let tree = do_tree_install(root, &fixture::keys(), &names).expect("the tree");
    assert_eq!(tree.archives, vec![first.clone(), later.clone()]);
    // Neither setup states a device name, so each pack is keyed by its folder and neither shadows.
    for (key, archive) in [("pack/a", &later), ("pack/b", &first)] {
        let shared = &tree.paths[&format!("{key}:/common/shared.dat")];
        assert_eq!(
            (&tree.archives[shared.archive], shared.shadowed),
            (archive, 0)
        );
    }
}

fn registry_of(packs: &[(PathBuf, &str, i32)]) -> Registry {
    Registry::of(
        (packs.iter())
            .map(|(archive, name, order)| {
                let setup = Document::parse(setup_xml(name, *order).as_bytes()).expect("a setup");
                (archive.clone(), vec![setup])
            })
            .collect(),
    )
}

#[test]
fn packs_whose_setups_tie_mount_by_path_and_a_folder_of_no_setup_mounts_last() {
    let root = Path::new("build");
    let pack = |folder: &str, file: &str| root.join("pack").join(folder).join(file);
    // The registry puts "b" first by its setup's name hash; the tie of order 1 keeps the path order.
    let registry = registry_of(&[
        (pack("b", "b.rpf"), "a_first", 1),
        (pack("a", "a.rpf"), "z_last", 1),
        (pack("c", "c.rpf"), "c", 0),
    ]);
    assert_eq!(
        (registry.packs.iter())
            .map(|p| p.setup.name_hash.as_str())
            .collect::<Vec<_>>(),
        ["c", "a_first", "z_last"]
    );
    let order = mount_order(
        root,
        vec![
            pack("0", "none.rpf"),
            pack("b", "b.rpf"),
            pack("a", "a2.rpf"),
            pack("a", "a.rpf"),
            pack("c", "c.rpf"),
            root.join("z.rpf"),
        ],
        &registry,
        &[],
    );
    assert_eq!(
        order,
        vec![
            root.join("z.rpf"),
            pack("c", "c.rpf"),
            pack("a", "a.rpf"),
            pack("a", "a2.rpf"),
            pack("b", "b.rpf"),
            pack("0", "none.rpf"),
        ]
    );
}

fn setup(content_type: SetupContentType, order: i32, minor_order: i32) -> SetupData {
    SetupData {
        content_type,
        order,
        minor_order,
        is_level_pack: content_type == SetupContentType::LevelPack,
        ..SetupData::default()
    }
}

/// The folders of `packs`, each an archive `pack/<folder>/<folder>.rpf` holding its setup, in the
/// order they mount when the game's pack lists register the folders of `listed` in that order.
fn pack_order(packs: &[(&str, SetupData)], listed: &[&str]) -> Vec<String> {
    let root = Path::new("build");
    let archive = |folder: &str| root.join("pack").join(folder).join(format!("{folder}.rpf"));
    let registry = Registry::of(
        (packs.iter())
            .map(|(folder, setup)| (archive(folder), vec![Document::Setup(setup.clone())]))
            .collect(),
    );
    let listed: Vec<PathBuf> = (listed.iter()).map(|f| root.join("pack").join(f)).collect();
    let archives = (packs.iter()).map(|(folder, _)| archive(folder)).collect();
    (mount_order(root, archives, &registry, &listed).iter())
        .map(|p| p.parent().and_then(Path::file_name))
        .map(|name| name.map_or_else(String::new, |n| n.to_string_lossy().into_owned()))
        .collect()
}

#[test]
fn the_tie_compares_minor_order_whatever_the_type() {
    let compat = SetupContentType::CompatPack;
    assert_ne!(
        mount_key(&setup(compat, 1, 0)),
        mount_key(&setup(compat, 1, 1))
    );
    assert_eq!(
        mount_key(&setup(compat, 1, 1)),
        mount_key(&setup(compat, 1, 1))
    );
}

#[test]
fn packs_of_one_type_and_order_mount_by_minor_order_then_in_the_order_of_the_pack_lists() {
    let compat = SetupContentType::CompatPack;
    let packs = [
        ("a", setup(compat, 1, 1)),
        ("b", setup(compat, 1, 0)),
        ("c", setup(compat, 1, 0)),
    ];
    assert_eq!(pack_order(&packs, &["c", "b", "a"]), ["c", "b", "a"]);
}

#[test]
fn two_level_packs_mount_by_order_then_minor_order_ascending() {
    let level = SetupContentType::LevelPack;
    let packs = [
        ("a", setup(level, 2, 0)),
        ("b", setup(level, 1, 1)),
        ("c", setup(level, 1, 0)),
    ];
    assert_eq!(pack_order(&packs, &[]), ["c", "b", "a"]);
}

#[test]
fn the_type_decides_before_the_order() {
    let packs = [
        ("a", setup(SetupContentType::CompatPack, 0, 0)),
        ("b", setup(SetupContentType::LevelPack, 5, 0)),
        ("c", setup(SetupContentType::TitleUpdate, 9, 0)),
    ];
    assert_eq!(pack_order(&packs, &[]), ["c", "b", "a"]);
}

#[test]
fn packs_that_tie_fully_keep_the_order_of_the_pack_lists_and_an_unlisted_one_mounts_after() {
    let compat = SetupContentType::CompatPack;
    let packs = [
        ("a", setup(compat, 1, 0)),
        ("b", setup(compat, 1, 0)),
        ("c", setup(compat, 1, 0)),
        ("d", setup(compat, 1, 0)),
    ];
    assert_eq!(pack_order(&packs, &["c", "a", "b"]), ["c", "a", "b", "d"]);
    assert_eq!(pack_order(&packs, &[]), ["a", "b", "c", "d"]);
}

#[test]
fn of_two_packs_of_one_device_name_only_the_first_registered_mounts() {
    let named = |device: &str, order| SetupData {
        device_name: device.to_owned(),
        ..setup(SetupContentType::CompatPack, order, 0)
    };
    // The one dropped is the later registered, not the one that would mount later.
    let packs = [
        ("a", named("dlc", 2)),
        ("b", named("DLC", 1)),
        ("c", named("other", 3)),
    ];
    assert_eq!(pack_order(&packs, &[]), ["a", "c"]);
    assert_eq!(pack_order(&packs, &["b", "a"]), ["b", "c"]);
}

#[test]
fn a_pack_is_printed_whole_with_its_nested_rows_indented() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let path = dir.path().join("parent.rpf");
    let archive = fixture::archive(&[
        ("child.rpf", Body::Nested(child())),
        (
            "top.ydr",
            Body::Chunked(vec![(vec![7; 40], true), (vec![8; 24], false)]),
        ),
    ]);
    std::fs::write(&path, archive).expect("write the archive");
    let lines = pack_lines(&path, &fixture::keys(), &resolver_of(&NAMES)).expect("the pack");

    assert!(lines[0].starts_with("parent.rpf: 2 entries"), "{lines:?}");
    assert_eq!(
        lines.len(),
        5,
        "a count line, two rows, the nested count and its row: {lines:?}"
    );
    assert!(
        lines[1].starts_with("       0  child.rpf  archive  stored "),
        "{}",
        lines[1]
    );
    assert!(
        lines[1].ends_with("  clear  row24 class 0x00"),
        "{}",
        lines[1]
    );
    assert!(
        lines[2].starts_with("    child.rpf: 1 entries"),
        "{}",
        lines[2]
    );
    assert!(
        lines[3].starts_with("         0  inner/a.pso  file  "),
        "{}",
        lines[3]
    );
    assert!(
        lines[4].starts_with("       1  top.ydr  file  stored "),
        "{}",
        lines[4]
    );
    assert!(
        lines[4].ends_with("  real 64  clear  row24 class 0xff, chunk table mode 3 of 2 chunk(s)"),
        "{}",
        lines[4]
    );
}

fn parent() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("a temp dir");
    let path = dir.path().join("parent.rpf");
    let archive = fixture::archive(&[
        ("child.rpf", Body::Nested(child())),
        ("top.ydr", Body::Chunked(vec![(vec![7; 24], false)])),
        ("doc.pso", Body::Zlib(fixture::pso("zq_doc"))),
    ]);
    std::fs::write(&path, archive).expect("write the archive");
    (dir, path)
}

const EVERY: Pick<'static> = Pick {
    entry: None,
    filter: None,
    decrypt: false,
    strings: false,
};

#[test]
fn a_dry_run_counts_what_it_would_write_and_writes_nothing() {
    let (dir, path) = parent();
    let dest = dir.path().join("out");
    let scope = Scope {
        kind: None,
        dry_run: true,
    };
    let (keys, names) = (fixture::keys(), resolver_of(&NAMES));
    let n = extract_entries(&path, &dest, &[], &EVERY, &scope, &keys, &names).expect("dry run");
    assert_eq!(n, 3);
    assert!(!dest.exists(), "a dry run makes no folder");

    let written = extract_entries(&path, &dest, &[], &EVERY, &Scope::default(), &keys, &names)
        .expect("the extract");
    assert_eq!(written, n, "the dry run counts what the extract writes");
}

#[test]
fn a_kind_keeps_only_the_entries_of_that_kind() {
    let (dir, path) = parent();
    let (keys, names) = (fixture::keys(), resolver_of(&NAMES));
    let extract = |kind: &str, out: &str| {
        let scope = Scope {
            kind: Some(find::parse_kind(kind).expect("a kind")),
            dry_run: false,
        };
        let dest = dir.path().join(out);
        let n = extract_entries(&path, &dest, &[], &EVERY, &scope, &keys, &names);
        let mut files: Vec<String> = (std::fs::read_dir(&dest).into_iter().flatten().flatten())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        (n, files)
    };
    assert_eq!(
        extract("archive", "a"),
        (Ok(1), vec!["child.rpf".to_string()])
    );
    assert_eq!(
        extract("media", "m"),
        (Ok(2), vec!["doc.pso".to_string(), "top.ydr".to_string()])
    );
    let (none, files) = extract("drawable", "d");
    assert!(none.is_err() && files.is_empty(), "no row is a drawable");
}

const BUILD_ENV: &str = "OPENRAGE_GTA6_BUILD";

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.exists())
}

/// Over a real build, every archive is in the tree, the root's mount before the packs, and every
/// path is given by one of them. Install-gated: it needs the key snapshot and the build.
#[test]
fn the_install_tree_of_the_build_merges_every_archive_in_mount_order() {
    let what = "rpf9 tree-install over a build";
    let (Some(snapshot), Some(build)) = (
        env_path(or_io::container::rpf::GTA6_SNAPSHOT_ENV),
        env_path(BUILD_ENV),
    ) else {
        or_test_support::skip_install(
            what,
            format_args!(
                "set {} and {BUILD_ENV}",
                or_io::container::rpf::GTA6_SNAPSHOT_ENV
            ),
        );
        return;
    };
    let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
    let registry = pack_registry(&build, &build_archives(&build), &keys);
    assert!(!registry.packs.is_empty(), "the packs' setups are read");
    // Measured on the build: every setup states order 1, so packs of one type and minorOrder tie,
    // and with the game's pack lists not found they mount by path, as the help says.
    assert!(registry.packs.iter().all(|pack| pack.setup.order == 1));
    assert!(super::super::USAGE.contains("in the order of the game's pack lists"));
    let pack_dir = build.join("pack");
    let folders: std::collections::BTreeSet<_> = (build_archives(&build).iter())
        .filter(|p| p.starts_with(&pack_dir))
        .filter_map(|p| p.parent().map(Path::to_path_buf))
        .collect();
    assert_eq!(folders.len(), 9, "the build's archive folders under pack/");
    // Every archive under pack/ whose table lists a setup gives a pack, so none moves for want of one.
    for path in build_archives(&build)
        .iter()
        .filter(|p| p.parent() != Some(build.as_path()))
    {
        let table = or_title::gta6_mount::table::Table::open(path, &keys);
        if table.is_ok_and(|t| t.find("setup2.xml").is_some()) {
            assert!(
                registry.packs.iter().any(|pack| pack.archive == *path),
                "{} lists a setup that gives no pack",
                path.display()
            );
        }
    }
    let tree = do_tree_install(&build, &keys, &NameResolver::new()).expect("the tree");
    assert_eq!(tree.archives.len(), build_archives(&build).len());
    let at_root = |p: &PathBuf| p.parent() == Some(build.as_path());
    let packs = tree
        .archives
        .iter()
        .position(|p| !at_root(p))
        .unwrap_or(tree.archives.len());
    assert!(tree.archives[..packs].iter().all(at_root));
    assert!(!tree.archives[packs..].iter().any(at_root));
    assert!(!tree.paths.is_empty());
    assert!(tree.paths.values().all(|g| g.archive < tree.archives.len()));

    // Each pack mounts under its own device: the root's archives at none, every pack folder at one
    // no other folder shares, ignoring case.
    assert_eq!(tree.devices.len(), tree.archives.len());
    let mut device_of_folder = std::collections::BTreeMap::new();
    for (archive, device) in tree.archives.iter().zip(&tree.devices) {
        assert_eq!(at_root(archive), device.is_none(), "{}", archive.display());
        if let Some(device) = device {
            let folder = archive.parent().expect("a pack archive is in a folder");
            let was = device_of_folder.insert(folder, device.to_ascii_lowercase());
            assert!(was.is_none_or(|was| was == device.to_ascii_lowercase()));
        }
    }
    let devices: std::collections::BTreeSet<_> = device_of_folder.values().collect();
    assert_eq!(
        devices.len(),
        device_of_folder.len(),
        "two folders share a device"
    );
    // No path is given by an archive of another device: a pack's copy never shadows a base path.
    let across = (tree.paths.iter())
        .filter(|(path, g)| match &tree.devices[g.archive] {
            None => path.contains(":/"),
            Some(device) => !path.starts_with(&format!("{device}:/")),
        })
        .count();
    assert_eq!(across, 0, "paths shadowed across devices");
    let base_given_by_a_pack = (tree.paths.iter())
        .filter(|(path, g)| !path.contains(":/") && !at_root(&tree.archives[g.archive]))
        .count();
    assert_eq!(base_given_by_a_pack, 0);
}
