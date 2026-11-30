//! A pack keeps a rotating set of its own versions beside it, a `wardrobe.json` that does not read is replaced by the last
//! version that does (and the text that did not read is kept), and one garment or one texture goes back to what a version held
//! of it while every other garment stays as it is.

mod common;

use std::path::Path;

use common::{garment, JBIB, LOWR};
use or_wardrobe::backup::{last_good, restore_last_good};
use or_wardrobe::{Ped, Wardrobe, FILE};

/// A pack of two garments, the jacket with two textures, written into `dir`.
fn pack(dir: &Path) -> Wardrobe {
    let mut w = Wardrobe::new("pack");
    w.garments.push(garment(
        Ped::Male,
        JBIB,
        Some(0),
        "m0.ydd",
        &["t0.ytd", "t1.ytd"],
    ));
    w.garments
        .push(garment(Ped::Male, LOWR, Some(0), "m1.ydd", &["t2.ytd"]));
    w.write(dir).unwrap();
    w
}

#[test]
fn a_manifest_that_does_not_read_is_replaced_by_the_last_version_that_does_and_its_text_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = pack(dir.path());
    w.garments[0].label = Some("the good one".into());
    w.write(dir.path()).unwrap();

    std::fs::write(dir.path().join(FILE), b"{ \"garments\": [ not json").unwrap();
    assert!(
        Wardrobe::read(dir.path()).is_err(),
        "the pack no longer reads"
    );
    let (version, held) = last_good(dir.path()).expect("an earlier version reads");
    assert_eq!(held, w);

    let restored = restore_last_good(dir.path()).unwrap();
    assert_eq!(restored, version);
    assert_eq!(
        Wardrobe::read(dir.path()).unwrap(),
        w,
        "the last good pack is back"
    );

    let broken: Vec<_> = std::fs::read_dir(dir.path().join(".openrage").join("unreadable"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(broken.len(), 1);
    assert_eq!(
        std::fs::read(broken[0].path()).unwrap(),
        b"{ \"garments\": [ not json",
        "the text that did not read is kept so a typo can be mended by hand"
    );
}
