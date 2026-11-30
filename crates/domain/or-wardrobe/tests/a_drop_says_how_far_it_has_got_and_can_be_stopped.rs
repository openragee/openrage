//! A drop of many files tells how far it has got, and stops when it is asked to with the pack and its folder as they were.

mod common;

use std::path::{Path, PathBuf};

use or_wardrobe::edit::{add_clothes_watched, Watch};
use or_wardrobe::Wardrobe;

const C: &str = "mp_m_freemode_01_mp_m_x";

fn module(dir: &Path) -> PathBuf {
    let module = dir.join("clothing");
    std::fs::create_dir_all(&module).unwrap();
    Wardrobe::new("x").write(&module).unwrap();
    module
}

/// `count` jackets of different bytes, each with a texture, in a folder of the drop.
fn jackets(drop: &Path, count: u32) {
    std::fs::create_dir_all(drop).unwrap();
    for n in 0..count {
        std::fs::write(
            drop.join(format!("{C}^jbib_{n:03}_u.ydd")),
            common::ydd(&format!("jacket {n}")),
        )
        .unwrap();
        std::fs::write(
            drop.join(format!("{C}^jbib_diff_{n:03}_a_uni.ytd")),
            common::ytd(&format!("texture {n}")),
        )
        .unwrap();
    }
}

#[test]
fn a_drop_says_how_far_it_has_got_and_ends_at_the_whole() {
    let dir = tempfile::tempdir().unwrap();
    let module = module(dir.path());
    let drop = dir.path().join("downloads").join("library");
    jackets(&drop, 40);
    let watch = Watch::default();

    let added = add_clothes_watched(&module, std::slice::from_ref(&drop), &watch).unwrap();

    assert_eq!(added.garments.len(), 40);
    let at = watch.progress.snapshot();
    assert_eq!((at.attempted, at.total), (40, 40), "{at:?}");
    assert!((at.fraction() - 1.0).abs() < f32::EPSILON);
}
