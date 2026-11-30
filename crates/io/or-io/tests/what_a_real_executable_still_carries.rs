//! What key material a shipped game executable actually contains.
//!
//! Point `OPENRAGE_GAME_ROOT` at one or more install roots, `;`-separated.
//! Nothing here runs without one, and the skip is recorded rather than
//! silent: no fixture can stand in for an executable. The two checks that
//! compare against NG material measure the snapshot `OPENRAGE_KEY_SNAPSHOT`
//! names, else the bundled one.

use std::path::{Path, PathBuf};

use or_io::container::rpf::crypto::{
    extract_keys_with_snapshot, key_coverage, ExtractionMode, KeyOrigin, SnapshotSource,
};
use or_io::container::Gta5Keys;
use or_test_support::{game_roots, skip_install, GAME_ROOT_ENV};

/// The executables the tool tells a user to point at.
const GAME_EXECUTABLES: &[&str] = &["GTA5.exe", "GTA5_Enhanced.exe"];

struct Subject {
    path: PathBuf,
    keys: Gta5Keys,
}

fn subjects(what: &str) -> Vec<Subject> {
    let roots = game_roots();
    if roots.is_empty() {
        skip_install(
            what,
            format_args!("no install root; set {GAME_ROOT_ENV} to a ;-separated list"),
        );
        return Vec::new();
    }

    let mut out = Vec::new();
    for root in &roots {
        for name in GAME_EXECUTABLES {
            let path = root.join(name);
            if !path.is_file() {
                continue;
            }
            let keys = extract_keys_with_snapshot(
                &path,
                ExtractionMode::Full,
                &SnapshotSource::None,
                &|_| {},
            )
            .unwrap_or_else(|e| panic!("{} yielded no keys at all: {e}", path.display()));
            out.push(Subject { path, keys });
        }
    }

    if out.is_empty() {
        skip_install(
            what,
            format_args!(
                "none of {GAME_EXECUTABLES:?} under {}",
                roots
                    .iter()
                    .map(|r| r.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        );
    }
    out
}

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into()
}

/// The AES key and the hash LUT are the whole of what a fingerprint search
/// still recovers, and they are recovered from every shipped executable.
#[test]
fn the_aes_key_and_the_lut_come_from_the_executable() {
    for subject in subjects("AES + LUT from a shipped executable") {
        let provenance = subject.keys.provenance;
        assert_eq!(
            provenance.aes_key,
            KeyOrigin::Executable,
            "{}: AES key did not come from the executable",
            name(&subject.path)
        );
        assert_eq!(
            provenance.lut,
            KeyOrigin::Executable,
            "{}: hash LUT did not come from the executable",
            name(&subject.path)
        );
        assert!(subject.keys.has_aes());
    }
}

/// The extractor's coverage of its five key classes, per executable.
///
/// ⚠ It covers every `GTA5*.exe` under the roots rather than only the two a
/// user is told to pick, because the unpacked dumps beside some installs are
/// the only places an older build's material could still sit. What it must
/// hold for the two shipped executables is asserted; the rest is recorded.
#[test]
fn what_the_extractor_recovers_per_executable() {
    let what = "the extractor's coverage per executable";
    let roots = game_roots();
    if roots.is_empty() {
        skip_install(
            what,
            format_args!("no install root; set {GAME_ROOT_ENV} to a ;-separated list"),
        );
        return;
    }
    let mut shipped = 0usize;
    for root in &roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let file = name(p);
                file.starts_with("GTA5") && file.ends_with(".exe")
            })
            .collect();
        paths.sort();
        for path in paths {
            let coverage = key_coverage(&path).expect("scan the executable");
            println!("{}: {}", path.display(), coverage.report());
            if GAME_EXECUTABLES.contains(&name(&path).as_str()) {
                shipped += 1;
                assert_eq!(coverage.aes_key, (1, 1), "{}", path.display());
                assert_eq!(coverage.lut, (1, 1), "{}", path.display());
                assert_eq!(coverage.awc_key, (1, 1), "{}", path.display());
                assert_eq!(coverage.ng_keys.0, 0, "{}", path.display());
                assert_eq!(coverage.ng_decrypt_tables.0, 0, "{}", path.display());
            }
        }
    }
    assert!(shipped > 0, "no shipped game executable under {roots:?}");
}
