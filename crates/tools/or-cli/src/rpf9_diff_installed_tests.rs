//! `rpf9 diff --installed` over installs laid out in temp folders, on archives synthesised here under
//! a synthetic key, so no game byte is involved.

use super::*;
use fixture::Body;
use or_project::gta6_mod::{install as install_mods, uninstall_all, ModFile};

#[allow(dead_code, clippy::duplicate_mod)]
#[path = "rpf9_fixture.rs"]
mod fixture;

const NAMES: [&str; 4] = [
    "data/body.bin",
    "data/other.bin",
    "maps/inner.rpf",
    "data/deep.bin",
];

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

/// An install holding `x64/a.rpf` (rows `data/body.bin`, `data/other.bin` and `maps/inner.rpf`
/// holding `data/deep.bin`) and `b.rpf` (`data/body.bin`).
fn an_install() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("a temp install");
    let inner = fixture::archive(&[("data/deep.bin", roomy())]);
    let a = fixture::archive(&[
        ("data/body.bin", roomy()),
        ("data/other.bin", roomy()),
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
/// nesting levels split by `>`.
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
    (
        dir.clone(),
        ModPackage::read(&dir).expect("the package reads back"),
    )
}

fn resolver() -> NameResolver {
    let mut resolver = NameResolver::new();
    for name in NAMES {
        resolver.insert(name_hash64(name.as_bytes()), name);
    }
    resolver
}

/// Each row found as `(archive, row with levels split by >, package)`.
fn listed(found: &Changes) -> Vec<(String, String, Option<String>)> {
    (found.rows.iter())
        .map(|c| (c.archive.clone(), c.row.join(">"), c.package.clone()))
        .collect()
}

fn row(archive: &str, row: &str, package: Option<&str>) -> (String, String, Option<String>) {
    (
        archive.to_owned(),
        row.to_owned(),
        package.map(str::to_owned),
    )
}

fn compared(install: &Path, packages: &[ModPackage], only: Option<&str>) -> Changes {
    let keys = fixture::keys();
    changes(install, &keys, &resolver(), packages, only, &mut |_, _| {
        true
    })
    .expect("the install compares")
}

/// The install of two packages, `one` over two rows of `x64/a.rpf` and `two` over the row of `b.rpf`.
fn two_installed() -> (tempfile::TempDir, tempfile::TempDir, Vec<ModPackage>) {
    let root = an_install();
    let folders = tempfile::tempdir().expect("a folder of packages");
    let one = package(
        folders.path(),
        "one",
        &[
            ("x64/a.rpf", "data/body.bin", body_of(1)),
            ("x64/a.rpf", "maps/inner.rpf>data/deep.bin", body_of(2)),
        ],
    );
    let two = package(
        folders.path(),
        "two",
        &[("b.rpf", "data/body.bin", body_of(3))],
    );
    let packages = vec![one, two];
    install_mods(root.path(), &fixture::keys(), &packages, &mut |_, _| true)
        .expect("both packages install");
    let packages = packages.into_iter().map(|(_, p)| p).collect();
    (root, folders, packages)
}

#[test]
fn an_install_of_two_packages_lists_exactly_their_rows_under_their_names() {
    let (root, _folders, packages) = two_installed();
    let found = compared(root.path(), &packages, None);
    assert_eq!(found.order, ["one", "two"]);
    assert!(found.refused.is_empty(), "{:?}", found.refused);
    assert_eq!(
        listed(&found),
        [
            row("b.rpf", "data/body.bin", Some("two")),
            row("x64/a.rpf", "data/body.bin", Some("one")),
            row("x64/a.rpf", "maps/inner.rpf>data/deep.bin", Some("one")),
        ]
    );
    let deep = &found.rows[2];
    assert_eq!(deep.tree_path, "maps/inner.rpf/data/deep.bin");
    assert_eq!(
        deep.hashes,
        [
            name_hash64(b"maps/inner.rpf"),
            name_hash64(b"data/deep.bin")
        ]
    );
    for change in &found.rows {
        let (differ, of) = change.differ.expect("both bodies are read");
        assert_eq!(of, body_of(0).len() as u64);
        assert!(
            differ > 0 && differ <= 4096,
            "{change:?}: only the noise is replaced"
        );
    }

    let text = render(root.path(), &found, None, true);
    for line in [
        "installed in this order, the last winning a row two change: one, two",
        "x64/a.rpf: 2 row(s) differ from its kept original: 2 by one",
        "b.rpf: 1 row(s) differ from its kept original: 1 by two",
        "  maps/inner.rpf/data/deep.bin  ",
        "Nothing is written",
    ] {
        assert!(text.contains(line), "{line:?} missing from\n{text}");
    }
}

#[test]
fn a_row_no_package_given_names_is_left_unnamed_and_one_archive_is_compared_alone() {
    let (root, _folders, packages) = two_installed();
    let nameless = compared(root.path(), &[], None);
    assert_eq!(nameless.rows.len(), 3);
    assert!(nameless.rows.iter().all(|c| c.package.is_none()));
    let text = render(root.path(), &nameless, None, true);
    assert!(text.contains("by one of one, two"), "{text}");

    let only_one = compared(root.path(), &packages[..1], None);
    let names: Vec<Option<&str>> = (only_one.rows.iter())
        .map(|c| c.package.as_deref())
        .collect();
    assert_eq!(names, [None, Some("one"), Some("one")]);

    for name in ["A.RPF", "x64/a.rpf"] {
        let alone = compared(root.path(), &packages, Some(name));
        assert_eq!(alone.archives, ["x64/a.rpf"], "{name}");
        assert_eq!(alone.rows.len(), 2, "{name}");
    }
    let none = compared(root.path(), &packages, Some("c.rpf"));
    assert!(none.rows.is_empty() && none.archives.is_empty());
    assert!(render(root.path(), &none, Some("c.rpf"), false).contains("is named c.rpf"));
}

#[test]
fn an_untouched_install_lists_nothing() {
    let root = an_install();
    let found = compared(root.path(), &[], None);
    assert_eq!(found, Changes::default());
    let text = render(root.path(), &found, None, true);
    assert!(text.contains("no mod is installed"), "{text}");
    let args = vec!["--installed".to_owned(), root.path().display().to_string()];
    assert_eq!(
        run(&args),
        ExitCode::SUCCESS,
        "no key is needed to say nothing is installed"
    );

    let (root, _folders, _) = two_installed();
    uninstall_all(root.path()).expect("every original goes back");
    assert_eq!(compared(root.path(), &[], None), Changes::default());
}

#[test]
fn a_tree_path_is_the_rows_recovered_parts_or_its_hash() {
    let entry = |name: Option<&str>, name64: u64| Gta6Entry {
        index: 3,
        name64,
        name32: None,
        name: name.map(str::to_owned),
        start: None,
        stored: None,
        real: None,
        class: None,
        cipher: None,
    };
    assert_eq!(
        tree_parts(&entry(Some("maps/inner"), 7), true),
        ["maps", "inner.rpf"]
    );
    assert_eq!(
        tree_parts(&entry(Some("a\\b.RPF"), 7), true),
        ["a", "b.RPF"]
    );
    assert_eq!(
        tree_parts(&entry(None, 0xAB), false),
        ["hash_00000000000000ab"]
    );
    assert_eq!(
        tree_parts(&entry(Some("../x"), 0xAB), false),
        ["hash_00000000000000ab"]
    );
    assert_eq!(tree_parts(&entry(None, 0), false), ["entry_3"]);
    assert_eq!(differing(b"abcd", b"abXdZ"), 2);
    assert_eq!(part_hash("data/body.bin"), name_hash64(b"data/body.bin"));
    assert_eq!(part_hash(&format!("hash_{:016x}", 0x12u64)), 0x12);
}
