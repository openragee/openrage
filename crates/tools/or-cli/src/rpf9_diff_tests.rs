//! Hermetic checks of `rpf9-diff` on archives laid out by hand and enciphered under a synthetic
//! white-box key, so no game byte is involved; the last test is install-gated.

use std::io::Cursor;

use super::*;
use fixture::{archive, keys, Body};
use or_io::container::rpf::{Rpf9ArchiveWriter, GTA6_SNAPSHOT_ENV};
use or_io::gta6::hash::name_hash64;

#[allow(dead_code, clippy::duplicate_mod)]
#[path = "rpf9_fixture.rs"]
mod fixture;

const NAMES: [&str; 11] = [
    "keep.bin",
    "gone.bin",
    "new.txt",
    "old.txt",
    "moved.txt",
    "edit.txt",
    "child.rpf",
    "inner.bin",
    "level.bin",
    "grand.rpf",
    "leaf.txt",
];

fn resolver() -> NameResolver {
    let mut resolver = NameResolver::new();
    for name in NAMES {
        resolver.insert(name_hash64(name.as_bytes()), name);
    }
    resolver
}

fn raw(b: &[u8]) -> Body {
    Body::Raw(b.to_vec())
}

fn diff_with(a: &[u8], b: &[u8], keys: &GtaViKeys, resolver: &NameResolver) -> Vec<Change> {
    let (mut ca, mut cb) = (Cursor::new(a), Cursor::new(b));
    diff_archives(&mut ca, &mut cb, keys, resolver).expect("the archives compare")
}

fn diff(a: &[u8], b: &[u8]) -> Vec<Change> {
    diff_with(a, b, &keys(), &resolver())
}

/// A and B differ by one entry of each kind; B lists its entries in another order.
fn pair() -> (Vec<u8>, Vec<u8>) {
    let a = archive(&[
        ("keep.bin", raw(b"kept as it was")),
        ("gone.bin", raw(b"gone")),
        ("old.txt", raw(b"renamed body")),
        ("edit.txt", raw(b"line one\nline two\n")),
        (
            "child.rpf",
            Body::Nested(archive(&[
                ("inner.bin", raw(b"x")),
                ("level.bin", raw(b"same inside")),
            ])),
        ),
    ]);
    let b = archive(&[
        (
            "child.rpf",
            Body::Nested(archive(&[
                ("inner.bin", raw(b"y")),
                ("level.bin", raw(b"same inside")),
            ])),
        ),
        ("new.txt", raw(b"fresh")),
        ("edit.txt", raw(b"line one\nline 2\n")),
        ("moved.txt", raw(b"renamed body")),
        ("keep.bin", raw(b"kept as it was")),
    ]);
    (a, b)
}

#[test]
fn each_change_kind_is_found_by_name_not_position() {
    let (a, b) = pair();
    let changes = diff(&a, &b);
    let lines = |added: &[&str], removed: &[&str]| {
        Some(Summary::Lines {
            added: added.iter().map(|s| s.to_string()).collect(),
            removed: removed.iter().map(|s| s.to_string()).collect(),
        })
    };
    let summary = |c: &Change| match c {
        Change::Changed { summary, .. } => summary.clone(),
        _ => None,
    };
    let paths: Vec<(&str, String)> = changes
        .iter()
        .map(|c| match c {
            Change::Added { path, .. } => ("added", path.clone()),
            Change::Removed { path, .. } => ("removed", path.clone()),
            Change::Renamed { from, to, .. } => ("renamed", format!("{from} -> {to}")),
            Change::Changed { path, .. } => ("changed", path.clone()),
        })
        .collect();
    assert_eq!(
        paths,
        vec![
            ("changed", "edit.txt".to_string()),
            ("changed", "child.rpf".to_string()),
            ("changed", "child.rpf/inner.bin".to_string()),
            ("removed", "gone.bin".to_string()),
            ("renamed", "old.txt -> moved.txt".to_string()),
            ("added", "new.txt".to_string()),
        ]
    );
    assert_eq!(summary(&changes[0]), lines(&["line 2"], &["line two"]));
    assert_eq!(summary(&changes[1]), Some(Summary::Nested { changes: 1 }));
    assert_eq!(summary(&changes[2]), lines(&["y"], &["x"]));
    assert_eq!(
        changes[5],
        Change::Added {
            path: "new.txt".into(),
            size: Size {
                stored: Some(16),
                real: Some(5),
            },
        }
    );
}

// --- install-gated: a build archive against the container writer's copies ------------------------

/// The build root holding `*.rpf`.
const BUILD_ENV: &str = "OPENRAGE_GTA6_BUILD";
/// A nested archive larger than this is not read whole, so the test stays in memory.
const NESTED_CAP: u64 = 16 << 20;
/// A leaf larger than this is not tried as the replaced entry.
const LEAF_CAP: u64 = 1 << 20;
/// Leaves tried per nested archive before it is passed over.
const TRIES: usize = 20;

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.exists())
}

/// The archive the writer writes from `src` after `edit`, in memory.
fn written(
    src: &[u8],
    keys: &GtaViKeys,
    edit: impl FnOnce(&mut Rpf9ArchiveWriter),
) -> Option<Vec<u8>> {
    let mut writer = Rpf9ArchiveWriter::new();
    edit(&mut writer);
    let mut cursor = Cursor::new(src);
    let plan = writer.plan(&mut cursor, keys).ok()?;
    let mut out = Vec::new();
    plan.write_to(&mut cursor, &mut out).ok()?;
    Some(out)
}

/// A small clear nested archive of the build read whole, one of its leaves as the diff names it, and
/// the archive with that leaf's body replaced by its own body with the last byte flipped.
fn small_archive_and_one_replaced(
    build: &Path,
    keys: &GtaViKeys,
    resolver: &NameResolver,
) -> Option<(Vec<u8>, String, Vec<u8>)> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(build)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("rpf"))
        .collect();
    paths.sort();
    for path in paths {
        let Ok(mut file) = File::open(&path) else {
            continue;
        };
        let Ok(top) = Gta6Mount::open_root(&mut file, keys) else {
            continue;
        };
        for entry in &top.archive.entries {
            let (Some(Gta6Class::NestedArchive), None, Some(start), Some(stored)) = (
                entry.kind(),
                entry.cipher,
                top.absolute_start(entry),
                entry.stored,
            ) else {
                continue;
            };
            if stored > NESTED_CAP {
                continue;
            }
            let mut bytes = vec![0u8; stored as usize];
            if read_exact_at(&mut file, start, &mut bytes).is_err() {
                continue;
            }
            let mut src = Cursor::new(&bytes[..]);
            let Ok(mut mount) = Gta6Mount::open_root(&mut src, keys) else {
                continue;
            };
            mount.archive.resolve_names(resolver);
            let leaves = mount.archive.entries.iter().filter(|e| {
                e.cipher.is_none()
                    && e.kind().is_some_and(|k| k != Gta6Class::NestedArchive)
                    && e.real.is_some_and(|r| r > 0 && r <= LEAF_CAP)
            });
            for leaf in leaves.take(TRIES) {
                let Ok(mut body) = mount.read_entry(&mut src, leaf) else {
                    continue;
                };
                let Some(last) = body.last_mut() else {
                    continue;
                };
                *last ^= 0x01;
                let edited = written(&bytes, keys, |w| {
                    w.replace(&[leaf.index], body);
                });
                if let Some(edited) = edited {
                    return Some((bytes.clone(), leaf.display_name(), edited));
                }
            }
        }
    }
    None
}

/// The writer's copy of a build archive differs in no entry, and the archive with one entry replaced
/// differs in exactly that entry. Install-gated: it needs the key snapshot and the build.
#[test]
fn a_build_archive_against_the_writers_copy_differs_only_where_an_entry_was_replaced() {
    let what = "rpf9-diff against the container writer over a build";
    let (Some(snapshot), Some(build)) = (env_path(GTA6_SNAPSHOT_ENV), env_path(BUILD_ENV)) else {
        or_test_support::skip_install(
            what,
            format_args!("set {GTA6_SNAPSHOT_ENV} and {BUILD_ENV}"),
        );
        return;
    };
    let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
    let resolver = NameResolver::new();
    let Some((archive, path, edited)) = small_archive_and_one_replaced(&build, &keys, &resolver)
    else {
        or_test_support::skip_install(
            what,
            format_args!("no small nested archive in the build takes a replaced leaf"),
        );
        return;
    };

    let copy = written(&archive, &keys, |_| {}).expect("the writer copies the archive");
    let none = diff_with(&archive, &copy, &keys, &resolver);
    assert!(none.is_empty(), "the copy differs: {none:?}");

    let changes = diff_with(&archive, &edited, &keys, &resolver);
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert!(
        matches!(&changes[0], Change::Changed { path: p, .. } if *p == path),
        "{changes:?} names {path}"
    );
}
