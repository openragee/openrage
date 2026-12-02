//! The mods folder applied to a real build: a row's body changed at its length, applied as a
//! patched copy whose tables stay byte for byte, read back through the table.
//!
//! Install-gated and game-derived, so it needs the key snapshot and the build and skips cleanly
//! without them (a clean `just test-no-pack` passes):
//!   `OPENRAGE_GTA6_KEYS`   the key snapshot (never committed)
//!   `OPENRAGE_GTA6_BUILD`  the build root holding `*.rpf`
//!
//! A PlayStation 5 build's tables stay enciphered without a snapshot for that build, so over one
//! the same apply is refused by name; the check holds both builds to what their own bytes allow.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use or_io::container::rpf::{Gta6Mount, GtaViKeys, NameResolver};
use or_project::gta6_mods::{
    apply, list_mods, revert, write_manifest, ApplyTarget, ModManifest, Replacement, MANIFEST_FILE,
    MODS_FOLDER,
};
use or_test_support::skip_install;

const BUILD_ENV: &str = "OPENRAGE_GTA6_BUILD";
const KEYS_ENV: &str = "OPENRAGE_GTA6_KEYS";

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.exists())
}

/// `appdata0.rpf`, the smallest archive every build holds; its two rows are small and chunked.
fn archive_of(build: &Path) -> PathBuf {
    build.join("appdata0.rpf")
}

/// The platform letter the archive's header states at 0x19.
fn platform_letter(archive: &Path) -> u8 {
    let mut header = [0u8; 0x40];
    File::open(archive)
        .and_then(|mut file| file.read_exact(&mut header).map(|()| header[0x19]))
        .unwrap_or(0)
}

#[test]
fn a_mod_of_a_real_builds_row_applies_as_a_patched_copy_or_is_refused_on_playstation_5() {
    let (Some(keys_path), Some(build)) = (env_path(KEYS_ENV), env_path(BUILD_ENV)) else {
        skip_install("gta6 mods", "OPENRAGE_GTA6_KEYS and OPENRAGE_GTA6_BUILD");
        return;
    };
    let keys = match GtaViKeys::from_file(&keys_path) {
        Ok(keys) => keys,
        Err(e) => {
            skip_install("gta6 mods", format!("the snapshot does not parse: {e}"));
            return;
        }
    };
    let archive = archive_of(&build);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let mods = scratch.path().join(MODS_FOLDER);
    let module = mods.join("a row of the build");
    std::fs::create_dir_all(module.join("files")).expect("the mod folder");
    std::fs::write(
        module.join(MANIFEST_FILE),
        write_manifest(&ModManifest {
            name: "a row of the build".into(),
            replacements: vec![Replacement {
                archive: "appdata0.rpf".into(),
                row: "0".into(),
                file: "files/row.bin".into(),
            }],
            ..ModManifest::default()
        }),
    )
    .expect("the manifest");

    if platform_letter(&archive) == b'p' {
        // The PlayStation 5 build: its tables are enciphered, and no snapshot for it is held.
        std::fs::write(module.join("files/row.bin"), b"any body").expect("the body");
        let error = apply(
            &build,
            &list_mods(&mods).expect("the mods are listed"),
            &keys,
            &NameResolver::new(),
            &ApplyTarget::Folder(scratch.path().join("out")),
        )
        .expect_err("a PlayStation 5 archive does not open with another build's keys");
        let said = error.to_string();
        assert!(said.contains("PlayStation 5"), "{said}");
        assert!(said.contains("key snapshot"), "{said}");
        return;
    }

    // The Xbox build: read the row's decrypted inflated body, change it at its length, apply.
    let mut file = File::open(&archive).expect("the archive opens");
    let mount = Gta6Mount::open_root(&mut file, &keys).expect("the table opens");
    let entry = mount
        .archive
        .entries
        .first()
        .expect("the first row")
        .clone();
    let body = mount
        .read_entry_decrypted(&mut file, &entry, &keys)
        .expect("the row's body reads");
    assert!(body.len() > 200, "the row holds a body worth changing");
    let mut changed = body.clone();
    changed[100..140].fill(0xAB);
    std::fs::write(module.join("files/row.bin"), &changed).expect("the body");

    let out = scratch.path().join("out");
    let report = apply(
        &build,
        &list_mods(&mods).expect("the mods are listed"),
        &keys,
        &NameResolver::new(),
        &ApplyTarget::Folder(out.clone()),
    )
    .expect("applied");
    assert!(report.written, "{}", report.lines.join("\n"));

    // The copy reads back the changed row, keeps the other row, and is a patched copy of the source.
    let copy = out.join("appdata0.rpf");
    let mut opened = File::open(&copy).expect("the copy opens");
    let mount = Gta6Mount::open_root(&mut opened, &keys).expect("the copy's table opens");
    let first = mount
        .read_entry_decrypted(&mut opened, &mount.archive.entries[0], &keys)
        .expect("the changed row reads");
    assert_eq!(first, changed, "the mod's body is what reads back");
    if let Some(second) = mount.archive.entries.get(1) {
        let other = mount
            .read_entry_decrypted(&mut opened, second, &keys)
            .expect("the untouched row reads");
        let source_other = mount
            .read_entry_decrypted(&mut file, second, &keys)
            .expect("the source's row reads");
        assert_eq!(other, source_other, "the row no mod names is untouched");
    }
    let _ = revert(&build).expect("revert runs over the build");
}
