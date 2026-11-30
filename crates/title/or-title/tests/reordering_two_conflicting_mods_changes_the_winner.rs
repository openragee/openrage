//! Two mods that write the same archive entry stack in a load order, and the later one wins.
//!
//! What is asserted is that a reorder changes which mod the stack resolves a
//! shared path to, and that a saved order rebuilds the same stack from a fresh
//! scan, so the order is a fact about the install and not about one scan.

use std::path::Path;
use std::sync::Arc;

use or_io::container::rpf::crypto::{NoOpCryptoProvider, RpfCryptoProvider};
use or_title::mods::{
    arrange, nudge, order_of, resolve, scan_install, ClaimKind, InstalledMod, ModPlace, ModStatus,
};

fn crypto() -> Arc<dyn RpfCryptoProvider> {
    Arc::new(NoOpCryptoProvider::new())
}

fn write(root: &Path, relative: &str, bytes: &[u8]) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
    std::fs::write(path, bytes).expect("write");
}

fn names(mods: &[InstalledMod], place: ModPlace) -> Vec<&str> {
    mods.iter()
        .filter(|m| m.place == place)
        .map(|m| m.name.as_str())
        .collect()
}

const SHARED: &str = "x64a.rpf/levels/gta5/props.ydr";

/// Two mods that each carry `SHARED` as a folder-form archive entry, and one entry of their own.
fn two_mods_on_one_entry(root: &Path) {
    write(root, &format!("mods/BigProps/{SHARED}"), b"big");
    write(
        root,
        "mods/BigProps/x64a.rpf/levels/gta5/only_big.ydr",
        b"b",
    );
    write(root, &format!("mods/SmallProps/{SHARED}"), b"small");
    write(
        root,
        "mods/SmallProps/x64a.rpf/levels/gta5/only_small.ydr",
        b"s",
    );
}

#[test]
fn reordering_two_mods_that_write_the_same_archive_entry_flips_which_one_wins() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    two_mods_on_one_entry(root);

    let mut mods = scan_install(root, &crypto(), None);
    // ⚠ Nothing saved: a mod the order has not met stacks last, by name.
    arrange(&mut mods, &[]);
    assert_eq!(names(&mods, ModPlace::Overlay), ["BigProps", "SmallProps"]);

    let before = resolve(&mods);
    assert_eq!(before.conflicts.len(), 1, "only the shared entry conflicts");
    let conflict = &before.conflicts[0];
    assert_eq!(conflict.kind, ClaimKind::ArchiveEntry);
    assert_eq!(conflict.targets, [SHARED]);
    assert_eq!(conflict.mods, ["BigProps", "SmallProps"]);
    assert_eq!(conflict.winner, "SmallProps");

    assert!(nudge(&mut mods, "SmallProps", true), "it can move up");
    let after = resolve(&mods);
    assert_eq!(after.conflicts.len(), 1);
    assert_eq!(after.conflicts[0].mods, ["SmallProps", "BigProps"]);
    assert_eq!(after.conflicts[0].winner, "BigProps");

    // The saved order rebuilds the same stack from a scan that knows nothing else.
    let saved = order_of(&mods);
    let mut again = scan_install(root, &crypto(), None);
    arrange(&mut again, &saved);
    assert_eq!(resolve(&again).conflicts[0].winner, "BigProps");

    // Moving it back flips it again, and a mod at the end cannot move down.
    assert!(nudge(&mut again, "SmallProps", false));
    assert_eq!(resolve(&again).conflicts[0].winner, "SmallProps");
    assert!(!nudge(&mut again, "SmallProps", false));
}

#[test]
fn a_parked_mod_is_disabled_and_conflicts_with_nothing() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    write(root, &format!("mods/Live/{SHARED}"), b"live");
    write(root, &format!("mods_/Parked/{SHARED}"), b"parked");

    let mut mods = scan_install(root, &crypto(), None);
    arrange(&mut mods, &[]);

    let parked = mods.iter().find(|m| m.name == "Parked").expect("listed");
    assert_eq!(parked.place, ModPlace::Parked);
    assert_eq!(parked.place.status(), ModStatus::Disabled);
    let live = mods.iter().find(|m| m.name == "Live").expect("listed");
    assert_eq!(live.place.status(), ModStatus::Enabled);

    assert!(
        resolve(&mods).conflicts.is_empty(),
        "a mod the game is not given takes no part in the stack"
    );
}
