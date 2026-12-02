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

/// Which app files reach this VFS, and which still walk archives around it.
///
/// The RPF reader is shared; what is duplicated is the traversal.
///
/// `state/clip_regions.rs` calls `build_vfs_for_install_with` to fetch a
/// single table. `state/name_index.rs` mounts the game and walks every entry
/// for its names, and `state/reference_names.rs` mounts it to read every
/// `.ytyp` for its interiors. `state/dependencies.rs` mounts it to read what
/// a row's Uses and Placed by answer from, as `openrage-cli depends` does, and
/// asks the mount where each file it names sits in the install's tree.
/// `state/vfs_session.rs` mounts the *open document* over the
/// `Arc<RpfArchive>` the explorer already holds, so no second open
/// happens, and resolves the hierarchy's glob into nested archives the tree
/// has never expanded. `state/expander.rs` lists an archive through
/// [`ArchiveDevice::entries`] off the UI thread, and `state/rpf_session.rs`
/// fills the explorer's tree from that listing: each node takes its entry
/// index and, for a nested archive, the opened handle. The session reads an
/// entry's bytes and opens a nested archive the listing could not through
/// [`ArchiveDevice::read_entry`] and [`ArchiveDevice::open_nested`], and
/// `state/extract_job.rs` extracts through the same device; an override
/// slot is the session's own. `state/compare/mod.rs` reads the game's own copy
/// of a file in the mods overlay through an `ArchiveDevice` over the
/// install's archive, and `state/compare/archive.rs` lists the entries of two
/// archives, a nested one among them, and reads each both hold through the
/// same device. `photo.rs` matches names in an install's archives for the garments it draws, `state/workbench/dressed.rs` and `state/workbench/dressed/read.rs` mount the game to dress a ped, `state/workbench/game_collections.rs` mounts it with every DLC to list the collections a pack may replace, and `state/workbench/imports.rs` tells an archive segment of a path from a folder.
#[test]
fn the_app_still_walks_archives_without_this_vfs() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("the workspace root is three above or-title")
        .join("src");

    let mut naming = Vec::new();
    let files = or_test_support::rust_files(&root);
    assert!(
        files.len() > 50,
        "the walk found {} file(s) under src/, which is not the app",
        files.len()
    );

    for file in &files {
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        if text.contains("or_title::vfs")
            || text.contains("Vfs::")
            || text.contains("build_vfs_for_install")
            || text.contains("MountedGame")
        {
            naming.push(
                file.strip_prefix(&root)
                    .unwrap_or(file)
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
    naming.sort();

    eprintln!("\n=== app files that reach the VFS: {naming:?} ===");
    assert_eq!(
        naming,
        vec![
            "photo.rs",
            "state/clip_regions.rs",
            "state/compare/archive.rs",
            "state/compare/mod.rs",
            "state/dependencies.rs",
            "state/expander.rs",
            "state/extract_job.rs",
            "state/name_index.rs",
            "state/reference_names.rs",
            "state/retail.rs",
            "state/rpf_session.rs",
            "state/the_panel_counts_the_apps_cpu_state.rs",
            "state/vfs_session.rs",
            "state/workbench/dressed.rs",
            "state/workbench/dressed/read.rs",
            "state/workbench/game_collections.rs",
            "state/workbench/imports.rs",
        ],
        "the set of app files using the VFS has changed.\n\n\
         If it **grew**, R19's residue is shrinking and this row should record \
         the new set. If it **shrank to nothing**, the app has stopped using \
         the VFS entirely and the risk R19 names has got worse rather than \
         better."
    );
}
