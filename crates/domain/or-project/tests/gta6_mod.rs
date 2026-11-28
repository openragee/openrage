//! Mod packages installed into, reordered in and removed from installs laid out in temp directories,
//! on archives synthesised here under a synthetic key, so no game byte is involved; one install-gated
//! check only reads a build.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use or_io::container::rpf::gta6_patch::read_row_by_chunks;
use or_io::container::rpf::{decode_masked, is_masked, Gta6Mount, GtaViKeys};
use or_project::gta6_mod::{
    conflicts, install, installed, plan_install, uninstall_all, ModError, ModFile, ModPackage,
    MOD_MANIFEST,
};

// The archive the or-cli verbs are tested on, laid out by hand and enciphered under a synthetic key.
#[allow(dead_code)]
#[path = "../../../tools/or-cli/src/rpf9_fixture.rs"]
mod fixture;

use fixture::Body;

/// Bytes no DEFLATE level shrinks much.
fn noise(len: usize) -> Vec<u8> {
    let mut x = 0x9E37_79B9u32;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 24) as u8
        })
        .collect()
}

fn tail() -> Vec<u8> {
    b"kept".repeat(8)
}

/// A deflated chunk of noise, which a run of one byte deflates far under, then a stored chunk.
fn roomy() -> Body {
    Body::Chunked(vec![(noise(4096), true), (tail(), false)])
}

/// A body a [`roomy`] row takes: 4096 bytes of `fill`, then the stored chunk as it is.
fn body_of(fill: u8) -> Vec<u8> {
    let mut body = vec![fill; 4096];
    body.extend(tail());
    body
}

fn put(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// An install holding `x64/a.rpf` (rows `data/body.bin`, `data/other.bin`, `data/tight.bin`, which
/// takes no noise, and `maps/inner.rpf` holding `data/deep.bin`) and `b.rpf` (`data/body.bin`).
fn an_install() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("a temp install");
    let inner = fixture::archive(&[
        ("a.bin", Body::Raw(b"a".to_vec())),
        ("data/deep.bin", roomy()),
    ]);
    let a = fixture::archive(&[
        ("data/body.bin", roomy()),
        ("data/other.bin", roomy()),
        (
            "data/tight.bin",
            Body::Chunked(vec![(vec![0u8; 4096], true)]),
        ),
        ("maps/inner.rpf", Body::Nested(inner)),
    ]);
    put(&root.path().join("x64/a.rpf"), &a);
    put(
        &root.path().join("b.rpf"),
        &fixture::archive(&[("data/body.bin", roomy())]),
    );
    root
}

/// A package named `name` in a folder of `root`, each file `(archive, row, body)` with the row's
/// nesting levels split by `>`, written and read back.
fn package(root: &Path, name: &str, files: &[(&str, &str, Vec<u8>)]) -> (PathBuf, ModPackage) {
    let dir = root.join(name);
    let mut listed = Vec::new();
    for (i, (archive, row, body)) in files.iter().enumerate() {
        let at = format!("bodies/{i}.bin");
        put(&dir.join(&at), body);
        listed.push(ModFile {
            archive: archive.to_string(),
            row: row.split('>').map(str::to_owned).collect(),
            body: at,
        });
    }
    let made = ModPackage {
        name: name.to_owned(),
        version: "1.0".to_owned(),
        author: "a test".to_owned(),
        about: String::new(),
        files: listed,
    };
    made.write(&dir).expect("the manifest is written");
    let read = ModPackage::read(&dir).expect("the package reads back");
    assert_eq!(read, made);
    (dir, read)
}

/// Every file under `root` by its path from it, with its bytes.
fn snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for item in std::fs::read_dir(&folder).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                files.insert(name.replace('\\', "/"), std::fs::read(&path).unwrap());
            }
        }
    }
    files
}

/// Row `entry` of the archive at `path` read through its table, inside the nested archive at top
/// entry `nested` where one is given.
fn row(path: &Path, nested: Option<usize>, entry: u32) -> Vec<u8> {
    let keys = fixture::keys();
    let bytes = std::fs::read(path).unwrap();
    let mut file = Cursor::new(&bytes[..]);
    let mut mount = Gta6Mount::open_root(&mut file, &keys).expect("the table opens");
    if let Some(at) = nested {
        let entry = mount.archive.entries[at].clone();
        mount = mount
            .open_nested(&mut file, &entry, &keys)
            .expect("the nested table opens");
    }
    read_row_by_chunks(&mount, &mut file, &keys, entry).expect("the row reads")
}

fn go() -> impl FnMut(u64, u64) -> bool {
    |_: u64, _: u64| true
}

#[test]
fn one_package_installs_as_a_patched_copy_and_its_original_is_kept() {
    let root = an_install();
    let packs = tempfile::tempdir().unwrap();
    let a = root.path().join("x64/a.rpf");
    let before = std::fs::read(&a).unwrap();
    let one = package(
        packs.path(),
        "one",
        &[
            ("x64/a.rpf", "data/body.bin", body_of(1)),
            ("x64/a.rpf", "maps/inner.rpf>data/deep.bin", body_of(2)),
        ],
    );
    let keys = fixture::keys();

    let planned =
        plan_install(root.path(), &keys, std::slice::from_ref(&one), &mut go()).expect("it plans");
    assert_eq!(planned.patched, ["x64/a.rpf"]);
    assert_eq!(std::fs::read(&a).unwrap(), before, "a plan writes nothing");
    assert!(!root.path().join(".openrage").exists());

    let report = install(root.path(), &keys, &[one], &mut go()).expect("it installs");
    assert_eq!(report.patched, ["x64/a.rpf"]);
    assert_eq!(report.rows, 2);
    assert!(report.conflicts.is_empty());
    assert_eq!(row(&a, None, 0), body_of(1));
    assert_eq!(row(&a, Some(3), 1), body_of(2));
    assert_eq!(std::fs::metadata(&a).unwrap().len(), before.len() as u64);
    let kept = root.path().join(".openrage/originals/x64/a.rpf");
    assert!(std::fs::read(kept).unwrap() == before);
    let left: Vec<String> = snapshot(root.path())
        .into_keys()
        .filter(|name| name.contains(".openrage-"))
        .collect();
    assert!(left.is_empty(), "{left:?}");

    let now = installed(root.path()).expect("the state reads");
    assert_eq!(now.order, ["one"]);
    assert_eq!(now.archives, ["x64/a.rpf"]);
}

#[test]
fn two_packages_installed_in_each_order_change_the_winner() {
    let root = an_install();
    let packs = tempfile::tempdir().unwrap();
    let a = root.path().join("x64/a.rpf");
    let original = std::fs::read(&a).unwrap();
    let one = package(
        packs.path(),
        "one",
        &[("x64/a.rpf", "data/body.bin", body_of(1))],
    );
    let two = package(
        packs.path(),
        "two",
        &[
            ("x64/a.rpf", "data/body.bin", body_of(2)),
            ("x64/a.rpf", "data/other.bin", body_of(3)),
        ],
    );
    let keys = fixture::keys();

    let report =
        install(root.path(), &keys, &[one.clone(), two.clone()], &mut go()).expect("it installs");
    assert_eq!(row(&a, None, 0), body_of(2), "the last package wins");
    assert_eq!(report.conflicts.len(), 1);
    assert_eq!(report.conflicts[0].packages, ["one", "two"]);

    let report = install(root.path(), &keys, &[two.clone(), one.clone()], &mut go())
        .expect("it installs again");
    assert_eq!(report.patched, ["x64/a.rpf"]);
    assert_eq!(row(&a, None, 0), body_of(1), "reordered, the other wins");
    assert_eq!(row(&a, None, 1), body_of(3));
    assert_eq!(installed(root.path()).unwrap().order, ["two", "one"]);
    let kept = root.path().join(".openrage/originals/x64/a.rpf");
    assert!(
        std::fs::read(kept).unwrap() == original,
        "planned from the kept original"
    );

    let report = install(root.path(), &keys, &[two, one], &mut go()).expect("once more");
    assert!(report.patched.is_empty());
    assert_eq!(report.unchanged, ["x64/a.rpf"]);
}

#[test]
fn a_row_two_packages_change_is_reported_as_a_conflict_by_name_or_hash() {
    let packs = tempfile::tempdir().unwrap();
    let hashed = format!(
        "hash_{:016x}",
        or_io::gta6::hash::name_hash64(b"data/body.bin")
    );
    let (_, one) = package(
        packs.path(),
        "one",
        &[("x64/a.rpf", "data/body.bin", body_of(1))],
    );
    let (_, two) = package(
        packs.path(),
        "two",
        &[("x64/a.rpf", "data/other.bin", body_of(2))],
    );
    let (_, three) = package(
        packs.path(),
        "three",
        &[("x64/a.rpf", hashed.as_str(), body_of(3))],
    );
    let found = conflicts(&[one.clone(), two.clone(), three]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].row, ["data/body.bin"]);
    assert_eq!(found[0].packages, ["one", "three"]);
    assert!(conflicts(&[one, two]).is_empty());
}

#[test]
fn a_body_that_does_not_fit_refuses_the_whole_install_and_moves_nothing() {
    let root = an_install();
    let packs = tempfile::tempdir().unwrap();
    let fits = package(
        packs.path(),
        "fits",
        &[("b.rpf", "data/body.bin", body_of(1))],
    );
    let big = package(
        packs.path(),
        "big",
        &[("x64/a.rpf", "data/tight.bin", noise(4096))],
    );
    let before = snapshot(root.path());
    let refused = install(root.path(), &fixture::keys(), &[fits, big], &mut go()).unwrap_err();
    match &refused {
        ModError::Unfit {
            package, row, over, ..
        } => {
            assert_eq!(package, "big");
            assert_eq!(row, "data/tight.bin");
            assert!(over.is_some_and(|n| n > 0), "{refused}");
        }
        other => panic!("not an unfit body: {other}"),
    }
    let said = refused.to_string();
    assert!(said.contains("does not fit in place by"), "{said}");
    assert!(said.contains("nothing was moved"), "{said}");
    assert_eq!(snapshot(root.path()), before);
}

#[test]
fn a_row_the_archive_lacks_is_refused_by_name_and_moves_nothing() {
    let root = an_install();
    let packs = tempfile::tempdir().unwrap();
    let added = package(
        packs.path(),
        "added",
        &[("x64/a.rpf", "data/new.bin", body_of(1))],
    );
    let before = snapshot(root.path());
    let refused = install(root.path(), &fixture::keys(), &[added], &mut go()).unwrap_err();
    assert!(matches!(refused, ModError::NoRow { .. }), "{refused}");
    assert!(refused.to_string().contains("data/new.bin"), "{refused}");
    assert_eq!(snapshot(root.path()), before);
}

#[test]
fn uninstalling_and_a_shorter_list_restore_byte_identical_originals() {
    let root = an_install();
    let packs = tempfile::tempdir().unwrap();
    let one = package(
        packs.path(),
        "one",
        &[("x64/a.rpf", "data/body.bin", body_of(1))],
    );
    let other = package(
        packs.path(),
        "other",
        &[("b.rpf", "data/body.bin", body_of(2))],
    );
    let keys = fixture::keys();
    let before = snapshot(root.path());

    install(root.path(), &keys, &[one.clone(), other.clone()], &mut go()).expect("both install");
    assert_eq!(row(&root.path().join("b.rpf"), None, 0), body_of(2));
    let report =
        install(root.path(), &keys, std::slice::from_ref(&one), &mut go()).expect("one is left");
    assert_eq!(report.restored, ["b.rpf"]);
    assert_eq!(report.unchanged, ["x64/a.rpf"]);
    assert!(std::fs::read(root.path().join("b.rpf")).unwrap() == before["b.rpf"]);
    assert_eq!(installed(root.path()).unwrap().archives, ["x64/a.rpf"]);

    uninstall_all(root.path()).expect("it uninstalls");
    assert!(
        snapshot(root.path()) == before,
        "every original is back, the state gone"
    );
    assert_eq!(installed(root.path()).unwrap().order, Vec::<String>::new());

    install(root.path(), &keys, &[one, other], &mut go()).expect("both install");
    install(root.path(), &keys, &[], &mut go()).expect("an empty list");
    assert!(snapshot(root.path()) == before, "an empty list is no mod");
}

#[test]
fn a_stopped_install_leaves_every_file_as_it_was() {
    let root = an_install();
    let packs = tempfile::tempdir().unwrap();
    let one = package(
        packs.path(),
        "one",
        &[
            ("x64/a.rpf", "data/body.bin", body_of(1)),
            ("b.rpf", "data/body.bin", body_of(2)),
        ],
    );
    let keys = fixture::keys();
    let before = snapshot(root.path());
    let mut stop = 0;
    loop {
        let mut asked = 0;
        let mut tick = |_: u64, _: u64| {
            asked += 1;
            asked <= stop
        };
        match install(root.path(), &keys, std::slice::from_ref(&one), &mut tick) {
            Err(ModError::Stopped) => assert!(snapshot(root.path()) == before, "stop {stop}"),
            Ok(_) => break,
            Err(e) => panic!("stop {stop}: {e}"),
        }
        stop += 1;
        assert!(stop < 10_000, "the install never ends");
    }
    assert!(stop > 0);
    assert_eq!(row(&root.path().join("b.rpf"), None, 0), body_of(2));
}

#[test]
fn an_archive_whose_table_changed_since_the_install_is_refused_by_name() {
    let root = an_install();
    let packs = tempfile::tempdir().unwrap();
    let one = package(
        packs.path(),
        "one",
        &[("x64/a.rpf", "data/body.bin", body_of(1))],
    );
    let keys = fixture::keys();
    install(root.path(), &keys, std::slice::from_ref(&one), &mut go()).expect("it installs");

    // As a game update would: another archive under the same name.
    let updated = fixture::archive(&[("data/body.bin", roomy()), ("data/added.bin", roomy())]);
    std::fs::write(root.path().join("x64/a.rpf"), updated).unwrap();
    let before = snapshot(root.path());
    for refused in [
        install(root.path(), &keys, &[one], &mut go()).map(|_| ()),
        uninstall_all(root.path()),
    ] {
        match refused {
            Err(ModError::Changed { archive, .. }) => assert_eq!(archive, "x64/a.rpf"),
            other => panic!("not refused as changed: {other:?}"),
        }
        assert!(snapshot(root.path()) == before);
    }
}

#[test]
fn a_package_is_refused_by_name_where_a_body_or_a_path_is_not_one() {
    let packs = tempfile::tempdir().unwrap();
    let (dir, mut made) = package(
        packs.path(),
        "one",
        &[("x64/a.rpf", "data/body.bin", body_of(1))],
    );
    let refused = |made: &ModPackage| {
        made.write(&dir).unwrap();
        match ModPackage::read(&dir) {
            Err(ModError::NotAPackage { why, .. }) => why,
            other => panic!("not refused: {other:?}"),
        }
    };
    made.files[0].body = "bodies/missing.bin".into();
    assert!(refused(&made).contains("missing.bin"));
    made.files[0].body = "bodies/0.bin".into();
    made.files[0].archive = "../a.rpf".into();
    assert!(refused(&made).contains("../a.rpf"));
    made.files[0].archive = "x64/a.rpf".into();
    made.files.push(made.files[0].clone());
    assert!(refused(&made).contains("listed twice"));

    std::fs::write(
        dir.join(MOD_MANIFEST),
        b"{\"name\": \"one\", \"files\": []}",
    )
    .unwrap();
    assert!(matches!(
        ModPackage::read(&dir),
        Err(ModError::NotAPackage { .. })
    ));
}

/// Over the smallest archive at a real build's root holding a clear chunk-tabled row, a package giving
/// that row its own body plans as a patched copy. Install-gated, and it only reads the build: a plan
/// writes nothing.
#[test]
fn a_gta6_build_row_given_its_own_body_plans_as_a_patched_copy() {
    const BUILD_ENV: &str = "OPENRAGE_GTA6_BUILD";
    let what = "gta6 mod plan over a build's row";
    let env = |var: &str| {
        std::env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.exists())
    };
    let snapshot_env = or_io::container::rpf::GTA6_SNAPSHOT_ENV;
    let (Some(snapshot), Some(build)) = (env(snapshot_env), env(BUILD_ENV)) else {
        or_test_support::skip_install(what, format_args!("set {snapshot_env} and {BUILD_ENV}"));
        return;
    };
    let bytes = std::fs::read(&snapshot).expect("the snapshot reads");
    let keys = if is_masked(&bytes) {
        let Some(exe) = env(or_io::container::rpf::GTA6_EXE_ENV) else {
            or_test_support::skip_install(what, "the snapshot is masked: set the executable too");
            return;
        };
        let plain = decode_masked(&bytes, &std::fs::read(exe).unwrap()).expect("it unmasks");
        GtaViKeys::parse(&plain).expect("the keys open")
    } else {
        GtaViKeys::parse(&bytes).expect("the keys open")
    };
    let mut archives: Vec<(u64, PathBuf)> = std::fs::read_dir(&build)
        .unwrap()
        .filter_map(|item| item.ok().map(|i| i.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("rpf")))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.len(), p)))
        .filter(|(len, _)| *len <= 64 << 20)
        .collect();
    archives.sort();
    let found = archives.into_iter().find_map(|(_, source)| {
        let mut file = std::fs::File::open(&source).ok()?;
        let mount = Gta6Mount::open_root(&mut file, &keys).ok()?;
        let name = source.file_name()?.to_string_lossy().into_owned();
        let row = mount.archive.entries.iter().find_map(|entry| {
            let small = entry.real.is_some_and(|n| n <= 4 << 20);
            let chunked = or_io::container::rpf::gta6_chunk_table::entry_chunks(
                &mount.archive,
                entry.index as usize,
            )
            .is_ok_and(|t| t.is_some());
            if !small || !chunked || entry.cipher.is_some() || entry.name64 == 0 {
                return None;
            }
            let body = read_row_by_chunks(&mount, &mut file, &keys, entry.index).ok()?;
            Some((entry.name64, body))
        });
        row.map(|(name64, body)| (name, name64, body))
    });
    let Some((archive, name64, body)) = found else {
        panic!("{what}: no root archive of at most 64 MiB holds a clear chunk-tabled row");
    };
    let packs = tempfile::tempdir().unwrap();
    let row = format!("hash_{name64:016x}");
    let own = package(
        packs.path(),
        "own",
        &[(archive.as_str(), row.as_str(), body)],
    );
    let report = plan_install(&build, &keys, &[own], &mut go()).expect("it plans");
    assert_eq!(report.patched, [archive]);
}
