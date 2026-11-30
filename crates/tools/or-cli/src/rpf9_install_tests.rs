//! `rpf9 tree-install`, `rpf9 pack` and `rpf9 extract --kind`/`--dry-run` on synthetic archives, and
//! the install tree over a real build where one is given.

use super::*;
use fixture::Body;
use or_io::gta6::hash::name_hash64;

#[allow(dead_code, clippy::duplicate_mod)]
#[path = "rpf9_fixture.rs"]
mod fixture;

fn resolver_of(names: &[&str]) -> NameResolver {
    let mut resolver = NameResolver::new();
    for name in names {
        resolver.insert(name_hash64(name.as_bytes()), *name);
    }
    resolver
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
fn the_type_decides_before_the_order() {
    let packs = [
        ("a", setup(SetupContentType::CompatPack, 0, 0)),
        ("b", setup(SetupContentType::LevelPack, 5, 0)),
        ("c", setup(SetupContentType::TitleUpdate, 9, 0)),
    ];
    assert_eq!(pack_order(&packs, &[]), ["c", "b", "a"]);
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
