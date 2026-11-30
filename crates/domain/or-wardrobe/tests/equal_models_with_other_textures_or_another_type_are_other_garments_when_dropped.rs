//! A garment the pack holds is not added again, and what makes it the same garment is its type (the ped and the slot),
//! its model bytes and, where the drop brings textures, its texture bytes. Two garments with equal models and different
//! textures are not duplicates.

mod common;

use std::path::{Path, PathBuf};

use or_wardrobe::edit::add_clothes;
use or_wardrobe::Wardrobe;

const C: &str = "mp_m_freemode_01_mp_m_x";

fn module(dir: &Path) -> PathBuf {
    let module = dir.join("clothing");
    std::fs::create_dir_all(&module).unwrap();
    Wardrobe::new("x").write(&module).unwrap();
    module
}

fn put(root: &Path, rel: &str, bytes: &[u8]) -> PathBuf {
    let at = root.join(rel);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(&at, bytes).unwrap();
    at
}

/// A folder holding one jacket of `model` bytes with the texture `texture`, as `prefix` states its ped and place.
/// The valid file the words stand for: the same words are the same bytes.
fn tagged(words: &[u8], model: bool) -> Vec<u8> {
    let words = String::from_utf8_lossy(words);
    match model {
        true => common::ydd(&words),
        false => common::ytd(&words),
    }
}

fn drop_of(
    dir: &Path,
    name: &str,
    prefix: &str,
    place: &str,
    model: &[u8],
    texture: &[u8],
) -> PathBuf {
    let drop = dir.join("downloads").join(name);
    put(
        &drop,
        &format!("{prefix}^jbib_{place}_u.ydd"),
        &tagged(model, true),
    );
    put(
        &drop,
        &format!("{prefix}^jbib_diff_{place}_a_uni.ytd"),
        &tagged(texture, false),
    );
    drop
}

#[test]
fn equal_models_with_different_textures_are_added_and_equal_textures_are_the_garment_held() {
    let dir = tempfile::tempdir().unwrap();
    let module = module(dir.path());
    let first = drop_of(dir.path(), "first", C, "000", b"one jacket", b"red");
    assert_eq!(add_clothes(&module, &[first]).unwrap().garments.len(), 1);

    // The same model with another texture is another garment: a colour that ships as a drawable of its own.
    let blue = drop_of(dir.path(), "blue", C, "001", b"one jacket", b"blue");
    let added = add_clothes(&module, &[blue]).unwrap();
    assert_eq!(added.garments.len(), 1, "{added:?}");
    assert!(added.already_held.is_empty(), "{added:?}");

    // The same model with the texture of the first is the first, whatever its place and file names say.
    let again = drop_of(dir.path(), "again", C, "007", b"one jacket", b"red");
    let added = add_clothes(&module, &[again]).unwrap();
    assert!(added.garments.is_empty(), "{added:?}");
    assert_eq!(added.already_held.len(), 1, "{added:?}");
    assert_eq!(Wardrobe::read(&module).unwrap().garments.len(), 2);
}
