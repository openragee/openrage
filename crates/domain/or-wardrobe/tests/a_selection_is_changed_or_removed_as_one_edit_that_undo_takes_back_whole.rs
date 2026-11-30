//! An edit over a list of garments is made to all of them or to none, and `revise` keeps it as one revision, so one Undo
//! takes back the removal of three garments, or the change of their ped or slot.

mod common;

use common::{garment, JBIB};
use or_wardrobe::edit::{apply_all, revise, undo_revision, Edit};
use or_wardrobe::{redo, Ped, Wardrobe};

/// Five male jackets, labelled g0 to g4, in a pack on disk.
fn pack(folder: &std::path::Path) -> Vec<String> {
    let mut w = Wardrobe::new("demo");
    for i in 0..5 {
        let mut g = garment(Ped::Male, JBIB, None, &format!("m{i}.ydd"), &[]);
        g.label = Some(format!("g{i}"));
        w.garments.push(g);
    }
    w.write(folder).unwrap();
    w.garments.iter().map(|g| g.id.clone()).collect()
}

fn labels(folder: &std::path::Path) -> Vec<String> {
    Wardrobe::read(folder)
        .unwrap()
        .garments
        .iter()
        .map(|g| g.label.clone().unwrap())
        .collect()
}

#[test]
fn three_garments_removed_together_come_back_together_with_one_undo() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    let ids = pack(at);
    let before = Wardrobe::read(at).unwrap();

    let ((), change) = revise(at, |w| {
        apply_all(
            w,
            &[ids[0].clone(), ids[2].clone(), ids[4].clone()],
            Edit::Remove,
        )
    })
    .unwrap();

    assert_eq!(labels(at), ["g1", "g3"]);
    let change = change.expect("the pack changed, so there is something to take back");

    let redo_over = undo_revision(at, &change).unwrap();
    assert_eq!(
        Wardrobe::read(at).unwrap(),
        before,
        "all three, in their places"
    );
    redo(at, &redo_over).unwrap();
    assert_eq!(labels(at), ["g1", "g3"]);
}
