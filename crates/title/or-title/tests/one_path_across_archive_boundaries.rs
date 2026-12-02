//! `glob("**/*.ydr")` reaches into nested archives, from the library.
//!
//! The fixture is **built here** — a real RPF holding a real RPF holding a
//! real RPF — so the test needs no corpus and runs on a clean checkout.

use std::sync::Arc;

use or_io::container::rpf::{RpfArchive, RpfBuilder};
use or_title::vfs::{ArchiveDevice, Vfs};

/// An archive holding the given `(path, bytes)` pairs.
fn archive_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = RpfBuilder::default();
    for (path, bytes) in entries {
        builder
            .insert_with(path, *bytes, false)
            .unwrap_or_else(|e| panic!("add {path}: {e}"));
    }
    builder.to_bytes().expect("save")
}

/// `outer.rpf` → `mid.rpf` → `inner.rpf`, with a `.ydr` at every level.
fn four_levels() -> Vec<u8> {
    let inner = archive_of(&[
        ("deep.ydr", b"level-three"),
        ("deep.ytd", b"not-a-drawable"),
    ]);
    let mid = archive_of(&[("mid.ydr", b"level-two"), ("inner.rpf", &inner)]);
    archive_of(&[
        ("top.ydr", b"level-one"),
        ("data/nested/also.ydr", b"level-one-deeper"),
        ("mid.rpf", &mid),
    ])
}

fn mounted() -> Vfs {
    let archive = RpfArchive::from_bytes(four_levels()).expect("the built archive opens");
    let device = ArchiveDevice::new(Arc::new(archive));
    let mut vfs = Vfs::new();
    vfs.mount("game:", Arc::new(device));
    vfs
}

#[test]
fn glob_reaches_a_drawable_at_every_depth() {
    let vfs = mounted();
    let found = vfs.glob("**/*.ydr");

    let mut paths = found.matches.clone();
    paths.sort();
    eprintln!("\n=== glob(\"**/*.ydr\") across three archive boundaries ===");
    for path in &paths {
        eprintln!("  {path}");
    }

    assert!(
        found.is_complete(),
        "a mount could not be walked, so this list is not exhaustive: {:?}",
        found.unwalkable
    );

    for wanted in [
        "game:/top.ydr",
        "game:/data/nested/also.ydr",
        "game:/mid.rpf/mid.ydr",
        "game:/mid.rpf/inner.rpf/deep.ydr",
    ] {
        assert!(
            paths.iter().any(|p| p == wanted),
            "{wanted} is not in {paths:?}"
        );
    }
    assert!(
        !paths.iter().any(|p| p.ends_with(".ytd")),
        "the pattern matched something that is not a drawable: {paths:?}"
    );
}

/// Nested archives are opened in memory, never extracted to a temp file.
#[test]
fn a_nested_archive_costs_no_temp_file() {
    const CHILD_ENV: &str = "OR_TITLE_NESTED_TEMP_CHECK";
    if std::env::var_os(CHILD_ENV).is_none() {
        // ⚠ Spawn an isolated child process with a private temp directory so we never mutate
        // process-wide TMP/TEMP/TMPDIR while sibling tests run in the same binary.
        let private = tempfile::tempdir().expect("a private temp directory");
        let exe = std::env::current_exe().expect("test executable");
        let output = std::process::Command::new(exe)
            .args([
                "--exact",
                "a_nested_archive_costs_no_temp_file",
                "--nocapture",
            ])
            .env(CHILD_ENV, "1")
            .env("TMP", private.path())
            .env("TEMP", private.path())
            .env("TMPDIR", private.path())
            .output()
            .expect("spawn isolated temp-file check");
        assert!(
            output.status.success(),
            "isolated temp-file check failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    let before = temp_files();
    let vfs = mounted();
    let bytes = vfs
        .open("game:/mid.rpf/inner.rpf/deep.ydr")
        .expect("three boundaries deep");
    assert_eq!(bytes, b"level-three");
    let after = temp_files();

    assert_eq!(
        after, before,
        "opening through three nested archives changed the temp directory's \
         file count, so something extracted to disk on the way"
    );
}

fn temp_files() -> usize {
    std::fs::read_dir(std::env::temp_dir())
        .map(|d| d.flatten().count())
        .unwrap_or(0)
}
