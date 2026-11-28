//! The reference index read from a GTA VI build: what the loose texture packs and the smaller
//! archives the game mounts state and hold, every use found is listed under its holder's Used by,
//! and what is kept reads back whole.
//!
//! Install-gated and game-derived; it only reads the build, keeps its index in a scratch folder,
//! and skips without:
//!   `OPENRAGE_GTA6_KEYS`   the `gtavi_magic.dat` key snapshot (never committed)
//!   `OPENRAGE_GTA6_BUILD`  the build root holding `*.rpf` and `pack/*/*.rpf`

use std::path::{Path, PathBuf};

use or_depends::gta6_refs::kept::{self, Kept};
use or_depends::gta6_refs::read::read_files;
use or_depends::gta6_refs::{Expect, Index};
use or_io::container::rpf::{GtaViKeys, NameResolver, GTA6_SNAPSHOT_ENV};
use or_test_support::skip_install;

const BUILD_ENV: &str = "OPENRAGE_GTA6_BUILD";
/// The largest archive read, so the read stays short.
const MOST_ARCHIVE: u64 = 200 << 20;

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.exists())
}

/// The build's root and keys, or `None` after recording the skip.
fn build(what: &str) -> Option<(PathBuf, GtaViKeys)> {
    let (Some(snapshot), Some(root)) = (env_path(GTA6_SNAPSHOT_ENV), env_path(BUILD_ENV)) else {
        skip_install(
            what,
            format_args!("set {GTA6_SNAPSHOT_ENV} and {BUILD_ENV}"),
        );
        return None;
    };
    let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
    Some((root, keys))
}

/// Every loose texture pack under `folder`.
fn packs(folder: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            packs(&path, out);
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ttpf"))
        {
            out.push(path);
        }
    }
}

#[test]
fn the_smaller_archives_and_loose_packs_state_and_hold_names_each_found_both_ways() {
    let Some((root, keys)) = build("gta6 refs of the build") else {
        return;
    };
    let mut files: Vec<PathBuf> = or_title::install::gta6_files::mounted(&root)
        .into_iter()
        .filter(|path| std::fs::metadata(path).is_ok_and(|m| m.len() <= MOST_ARCHIVE))
        .collect();
    packs(&root, &mut files);
    let names = NameResolver::load_with_defaults(None);
    let (read, report) = read_files(
        &root,
        &files,
        &keys,
        &names,
        &Kept::default(),
        &|| false,
        &mut |_: &str| {},
    )
    .expect("the build reads");
    eprintln!(
        "{} files, {} refused, {} bodies not read, bodies read by kind {:?}",
        report.archives,
        report.refused.len(),
        report.unread,
        report.bodies
    );
    assert_eq!(report.archives, files.len());

    let index = Index::new(read.facts());
    let textures = (index.files().iter())
        .flat_map(|file| &file.provides)
        .filter(|(expect, _)| *expect == Expect::Texture)
        .count();
    assert!(
        textures > 0,
        "no texture pack or dictionary of the build holds a texture"
    );
    let drawables = ["drawable", "fragment", "drawable dictionary"]
        .iter()
        .filter_map(|kind| report.bodies.get(*kind))
        .sum::<usize>();
    let stating = (index.files().iter())
        .filter(|file| file.states.iter().any(|s| s.expect == Expect::Texture))
        .count();
    if drawables > 0 {
        assert!(
            stating > 0,
            "{drawables} models were read and none states a texture"
        );
    }
    for id in 0..index.files().len() {
        for used in index.uses(id) {
            for &holder in used.found.iter().filter(|&&h| h != id) {
                assert!(
                    index.used_by(holder).contains(&id),
                    "{} uses {} and is not under its Used by",
                    index.files()[id].place.path(),
                    index.files()[holder].place.path()
                );
            }
        }
    }

    let scratch = tempfile::tempdir().expect("a scratch folder");
    let path = scratch.path().join("refs.refs");
    kept::save(&path, &read).expect("the index is kept");
    assert_eq!(kept::load(&path).expect("it reads back"), read);
}
