//! Every change a screen makes to a pack can be taken back: a revision keeps the pack as it was and
//! as the change left it, so Undo restores exactly that, and refuses once something else has changed
//! the pack since, rather than put back a pack that never existed.

mod common;

use common::{ydd, ytd};
use std::path::{Path, PathBuf};

use or_wardrobe::edit::{add_clothes, apply, remedy, revise, undo_revision, Edit};
use or_wardrobe::{allocate, check, facts, Depth, Wardrobe};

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

/// A pack of `n` jackets, each a model and a texture, in `dir`'s `clothing` folder.
fn a_pack_of_jackets(dir: &Path, n: u32) -> PathBuf {
    let module = module(dir);
    let drop = dir.join("drop");
    for i in 0..n {
        put(
            &drop,
            &format!("{C}^jbib_{i:03}_u.ydd"),
            &ydd(&format!("jacket {i}")),
        );
        put(
            &drop,
            &format!("{C}^jbib_diff_{i:03}_a_uni.ytd"),
            &ytd(&format!("texture {i}")),
        );
    }
    add_clothes(&module, &[drop]).unwrap();
    module
}

#[test]
fn undo_after_the_fix_of_a_duplicate_restores_the_garment_the_fix_removed() {
    let dir = tempfile::tempdir().unwrap();
    let module = module(dir.path());
    let drop = dir.path().join("drop");
    for i in 0..2 {
        put(
            &drop,
            &format!("{C}^jbib_{i:03}_u.ydd"),
            &ydd("one jacket twice"),
        );
        put(
            &drop,
            &format!("{C}^jbib_diff_{i:03}_a_uni.ytd"),
            &ytd("the texture of both"),
        );
    }
    add_clothes(&module, &[drop]).unwrap();
    let before = Wardrobe::read(&module).unwrap();
    assert_eq!(before.garments.len(), 2);

    let found = check(
        &before,
        &allocate(&before),
        &facts::inspect(&module, &before, Depth::Digest),
    );
    let duplicate = found
        .iter()
        .find(|f| f.code == "duplicate-content")
        .expect("two garments of one model");
    let fix = remedy(&before, duplicate).expect("a duplicate has a remedy");
    let ((), revision) = revise(&module, |w| fix.apply(w)).unwrap();
    assert_eq!(
        Wardrobe::read(&module).unwrap().garments.len(),
        1,
        "the fix removed one"
    );

    undo_revision(&module, &revision.expect("a change")).unwrap();
    assert_eq!(
        Wardrobe::read(&module).unwrap(),
        before,
        "the garment is back, where it was, with all it stated"
    );
}

#[test]
fn undo_is_refused_once_the_pack_changed_after_the_edit_and_the_pack_is_left_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let module = a_pack_of_jackets(dir.path(), 2);
    let ids: Vec<String> = Wardrobe::read(&module)
        .unwrap()
        .garments
        .iter()
        .map(|g| g.id.clone())
        .collect();

    let ((), first) = revise(&module, |w| apply(w, &ids[0], Edit::Position(Some(9)))).unwrap();
    revise(&module, |w| apply(w, &ids[1], Edit::Position(Some(8)))).unwrap();
    let now = Wardrobe::read(&module).unwrap();

    let why = undo_revision(&module, &first.unwrap())
        .unwrap_err()
        .to_string();
    assert!(why.contains("changed after"), "{why}");
    assert_eq!(Wardrobe::read(&module).unwrap(), now);
}
