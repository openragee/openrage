//! A garment is copied to another ped whole: its model, cloth, alternates and textures are copied to files of their own,
//! its flags and tints are the same, and what names one texture of the first (a shop id) is not carried over.

mod common;

use std::path::Path;

use common::{garment, snapshot, JBIB};
use or_wardrobe::duplicate;
use or_wardrobe::edit::undo_revision;
use or_wardrobe::{redo, Ped, ShopEntry, Wardrobe};

fn read(folder: &Path, rel: &str) -> Vec<u8> {
    std::fs::read(folder.join(rel)).unwrap()
}

/// The files of the pack, not the private folder beside them.
fn files(folder: &Path) -> Vec<(String, Vec<u8>)> {
    snapshot(folder)
        .into_iter()
        .filter(|(rel, _)| !rel.starts_with(".openrage"))
        .collect()
}

/// A male jacket pinned at 3, with an alternate, a cloth, two tinted textures with flags, and a shop id on each.
fn jacket(folder: &Path) -> String {
    for (rel, body) in [
        ("models/jbib.ydd", &b"model"[..]),
        ("models/jbib_1.ydd", b"alternate"),
        ("cloth/jbib.yld", b"cloth"),
        ("textures/jbib_a.ytd", b"texture a"),
        ("textures/jbib_b.ytd", b"texture b"),
    ] {
        std::fs::create_dir_all(folder.join(rel).parent().unwrap()).unwrap();
        std::fs::write(folder.join(rel), body).unwrap();
    }
    let mut g = garment(
        Ped::Male,
        JBIB,
        Some(3),
        "models/jbib.ydd",
        &["textures/jbib_a.ytd", "textures/jbib_b.ytd"],
    );
    g.alternates = vec!["models/jbib_1.ydd".into()];
    g.cloth = Some("cloth/jbib.yld".into());
    g.variations[1].tint = Some("bla".into());
    g.variations[1].tex_id = Some(1);
    g.variations[0].shop_id = Some("MY_JACKET".into());
    g.variations[1].shop = Some(ShopEntry {
        id: "SHOP_ID_B".into(),
        from: "shop.meta".into(),
        entry: 4,
        cost: Some("500".into()),
        fields: Vec::new(),
    });
    g.meta.prop_mask = Some(17);
    g.label = Some("jacket".into());
    let id = g.id.clone();
    let mut w = Wardrobe::new("demo");
    w.garments.push(g);
    w.write(folder).unwrap();
    id
}

#[test]
fn a_jacket_is_copied_to_the_female_ped_with_its_files_and_flags_and_undo_takes_the_copy_out() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    let id = jacket(at);
    let before = Wardrobe::read(at).unwrap();
    let files_before = files(at);

    let done = duplicate::to(at, std::slice::from_ref(&id), Ped::Female).expect("a copy is made");

    let w = Wardrobe::read(at).unwrap();
    assert_eq!(w.garments.len(), 2);
    let (first, copy) = (&w.garments[0], &w.garments[1]);
    assert_eq!(done.made, [(id.clone(), copy.id.clone())]);
    assert_ne!(copy.id, first.id);
    assert_eq!(
        first, &before.garments[0],
        "the garment copied is as it was"
    );
    assert_eq!(copy.ped, Some(Ped::Female));
    assert_eq!(copy.slot, first.slot);
    assert_eq!(
        copy.position, None,
        "it takes the lowest place the female slot has free"
    );
    assert_eq!(copy.skin, first.skin);
    assert_eq!(copy.label, first.label);
    assert_eq!(copy.meta, first.meta, "the flags are copied");
    assert_eq!(copy.variations.len(), 2);
    assert_eq!(copy.variations[1].tint.as_deref(), Some("bla"));
    assert_eq!(copy.variations[1].tex_id, Some(1));

    // Every file is a file of its own with the bytes of the one it was copied from.
    let pairs = [
        (first.model.as_ref(), copy.model.as_ref()),
        (first.alternates.first(), copy.alternates.first()),
        (first.cloth.as_ref(), copy.cloth.as_ref()),
        (
            first.variations[0].texture.as_ref(),
            copy.variations[0].texture.as_ref(),
        ),
        (
            first.variations[1].texture.as_ref(),
            copy.variations[1].texture.as_ref(),
        ),
    ];
    for (was, now) in pairs {
        let (was, now) = (
            was.expect("the garment names it"),
            now.expect("and so does the copy"),
        );
        assert_ne!(was, now, "{was} is not shared");
        assert_eq!(read(at, was), read(at, now), "{now} holds what {was} holds");
    }

    // What named one texture of the first names none of the copy.
    assert!(copy
        .variations
        .iter()
        .all(|v| v.shop.is_none() && v.shop_id.is_none()));
    assert!(first.variations[0].shop_id.is_some() && first.variations[1].shop.is_some());

    let redo_over = undo_revision(at, &done.revision).expect("taken back");
    assert_eq!(Wardrobe::read(at).unwrap(), before);
    assert_eq!(
        files(at),
        files_before,
        "the copies are gone and nothing else moved"
    );

    redo(at, &redo_over).expect("and made again");
    assert_eq!(Wardrobe::read(at).unwrap(), w);
    assert_eq!(read(at, copy.model.as_ref().unwrap()), b"model");
}
