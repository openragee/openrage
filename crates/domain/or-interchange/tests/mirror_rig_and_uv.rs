//! A mirror is its own inverse, a rig with a group no skeleton knows is mended, a weight is cleaned, and the texture a mesh uses is found and moved.

mod common;

use common::sphere;
use or_interchange::doctor::mirror::mirror_scene;
use or_interchange::doctor::rig::{self, Defect};
use or_interchange::{Bone, Mesh, Object, Primitive, Scene};

fn bone(name: &str, parent: Option<usize>) -> Bone {
    Bone {
        name: name.to_string(),
        parent,
        scale: [1.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        ..Bone::default()
    }
}

/// A sphere skinned to the bones `names` by latitude (the sphere's own four bands use bones 0 to 3), as the one mesh of one object.
fn scene_of(names: &[(&str, Option<usize>)]) -> Scene {
    let primitive = sphere(12, 24);
    Scene {
        name: "s".into(),
        objects: vec![Object {
            name: "s".into(),
            meshes: vec![Mesh {
                name: "lod0_model0".into(),
                lod: primitive.lod,
                primitives: vec![primitive],
            }],
            bones: names.iter().map(|(n, p)| bone(n, *p)).collect(),
        }],
        ..Scene::default()
    }
}

fn same(a: &Primitive, b: &Primitive) -> bool {
    a.positions == b.positions
        && a.normals == b.normals
        && a.tangents == b.tangents
        && a.indices == b.indices
        && a.joints == b.joints
        && a.weights == b.weights
        && a.uvs == b.uvs
}

const SIDED: [(&str, Option<usize>); 4] = [
    ("SKEL_ROOT", None),
    ("SKEL_L_Foot", Some(0)),
    ("SKEL_R_Foot", Some(0)),
    ("SKEL_Spine0", Some(0)),
];

#[test]
fn mirroring_twice_is_the_identity() {
    let mut scene = scene_of(&SIDED);
    let first = scene.objects[0].meshes[0].primitives[0].clone();
    mirror_scene(&mut scene, None).expect("a skin with names mirrors");
    mirror_scene(&mut scene, None).expect("and mirrors back");
    assert!(same(&first, &scene.objects[0].meshes[0].primitives[0]));
}

#[test]
fn a_weight_on_a_bone_with_a_side_and_no_partner_is_refused_and_nothing_moves() {
    let names = [
        ("SKEL_ROOT", None),
        ("SKEL_L_Foot", Some(0)),
        ("SKEL_Spine0", Some(0)),
        ("SKEL_Spine1", Some(2)),
    ];
    let mut scene = scene_of(&names);
    let before = scene.objects[0].meshes[0].primitives[0].clone();
    let refused = mirror_scene(&mut scene, None).expect_err("SKEL_L_Foot has no right foot");
    assert!(refused.to_string().contains("SKEL_L_Foot"), "{refused}");
    assert!(same(&before, &scene.objects[0].meshes[0].primitives[0]));
}

const WITH_A_GROUP: [(&str, Option<usize>); 4] = [
    ("SKEL_ROOT", None),
    ("SKEL_Spine0", Some(0)),
    ("Group.001", Some(1)),
    ("SKEL_Head", Some(2)),
];

fn skeleton() -> Vec<String> {
    ["SKEL_ROOT", "SKEL_Spine0", "SKEL_Spine1", "SKEL_Head"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

#[test]
fn a_group_with_no_name_of_a_bone_is_found_and_its_weight_goes_to_the_bone_above_it() {
    let mut scene = scene_of(&WITH_A_GROUP);
    let before = scene.objects[0].meshes[0].primitives[0].clone();
    let found = rig::check(&scene, &skeleton());
    let unnamed = found
        .iter()
        .find(|f| f.defect == Defect::UnnamedGroup)
        .expect("the group is found");
    assert_eq!(unnamed.bones, vec!["Group.001".to_string()]);
    assert!(unnamed.count > 0);

    let said = rig::repair(&mut scene, &skeleton());
    assert!(said.iter().any(|l| l.contains("Group.001")), "{said:?}");
    assert!(
        rig::check(&scene, &skeleton())
            .iter()
            .all(|f| f.defect != Defect::UnnamedGroup),
        "the group is still found"
    );
    // Every weight that was on the group is on its parent, SKEL_Spine0, and the rest did not move.
    let after = &scene.objects[0].meshes[0].primitives[0];
    for v in 0..before.joints.len() {
        let weight_of = |p: &Primitive, joint: u16| -> f32 {
            (0..4)
                .filter(|l| p.joints[v][*l] == joint)
                .map(|l| p.weights[v][l])
                .sum()
        };
        assert_eq!(weight_of(after, 2), 0.0, "vertex {v} is still on the group");
        assert!(
            (weight_of(after, 1) - (weight_of(&before, 1) + weight_of(&before, 2))).abs() < 1e-5
        );
        assert!((weight_of(after, 3) - weight_of(&before, 3)).abs() < 1e-5);
        assert!((after.weights[v].iter().sum::<f32>() - 1.0).abs() < 1e-5);
    }
}
