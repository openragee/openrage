use super::skeleton::{skeleton_into, BuiltBone, BONES};
use super::*;

const STRAP: [BuiltBone; 2] = [
    BuiltBone {
        name: "GM_Strap_Root",
        parent: -1,
        rotation: [0.0, 0.0, 0.0, 1.0],
        translation: [0.1, 0.2, 0.3],
    },
    BuiltBone {
        name: "GM_Strap_End",
        parent: 0,
        rotation: [0.0, 0.70710677, 0.0, 0.70710677],
        translation: [0.0, 0.0, 0.4],
    },
];

/// The built drawable whose root lists a skeleton of each of `rigs` at 0xA0, counted at 0x9C.
fn with_extra(rigs: &[&[BuiltBone]]) -> (Image, Vec<u8>, usize, Vec<usize>) {
    let (mut img, phys, parts) = drawable([1.0, 1.0, 0.0]);
    let mut skeletons = Vec::new();
    let mut records = Vec::new();
    for bones in rigs {
        let (skel, recs) = skeleton_into(&mut img, bones);
        skeletons.push(skel);
        records.push(recs);
    }
    let list = img.pointers(&skeletons);
    img.ptr(parts.root + 0xA0, list);
    img.u32(parts.root + 0x9C, rigs.len() as u32);
    (img, phys, parts.root, records)
}

#[test]
fn a_drawable_reads_each_skeleton_its_root_lists_at_0xa0() {
    let (mut img, phys, _, records) = with_extra(&[&STRAP[..], &BONES[..1]]);
    let external_parent = crate::gta6::hash::name_hash32(b"SKEL_L_Clavicle");
    img.u32(records[0] + 0x2C, external_parent);
    let d = read_drawable(&img.bytes, Some(&phys)).expect("the drawable reads");
    let names: Vec<Vec<&str>> = (d.extra_skeletons.iter())
        .map(|s| s.bones.iter().map(|b| b.name.as_str()).collect())
        .collect();
    assert_eq!(
        names,
        [vec!["GM_Strap_Root", "GM_Strap_End"], vec!["SKEL_ROOT"]]
    );
    assert_eq!(d.extra_skeletons[0].bones[0].parent_hash, external_parent);
    assert_eq!(d.extra_skeletons[0].bones[1].parent, Some(0));
    assert_eq!(d.extra_skeletons[0].bones[1].parent_hash, 0);
    assert_eq!(d.extra_skeletons[0].bones[1].translation, [0.0, 0.0, 0.4]);

    let (img, phys, _) = drawable([1.0, 1.0, 0.0]);
    let d = read_drawable(&img.bytes, Some(&phys)).expect("the drawable reads");
    assert!(d.extra_skeletons.is_empty());
}
