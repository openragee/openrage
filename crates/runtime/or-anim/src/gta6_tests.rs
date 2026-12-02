use glam::{Mat4, Quat, Vec3};
use or_io::gta6::hash::name_hash32;
use or_io::gta6::headerless::{Bone, Model, Palette, Skeleton as Gta6Skeleton, Vertices};

use super::*;

fn hash(name: &str) -> u32 {
    name_hash32(name.as_bytes())
}

fn bone(name: &str, parent: Option<u16>, translation: [f32; 3]) -> Bone {
    turned(name, parent, Quat::IDENTITY, translation)
}

fn turned(name: &str, parent: Option<u16>, rotation: Quat, translation: [f32; 3]) -> Bone {
    Bone {
        name: name.to_string(),
        hash: hash(name),
        parent,
        parent_hash: 0,
        rotation: rotation.to_array(),
        translation,
        scale: [1.0; 3],
        inverse_bind: [[0.0; 3]; 4],
    }
}

/// The local bind matrix of a built bone.
fn local_of(b: &Bone) -> Mat4 {
    Mat4::from_rotation_translation(Quat::from_array(b.rotation), Vec3::from(b.translation))
}

/// `bones` with each one's inverse bind the inverse of its parent's world times its local.
fn with_inverse_binds(mut bones: Vec<Bone>) -> Gta6Skeleton {
    let mut world: Vec<Mat4> = Vec::new();
    for b in &mut bones {
        let w = b.parent.map_or(Mat4::IDENTITY, |p| world[usize::from(p)]) * local_of(b);
        let inverse = w.inverse();
        b.inverse_bind = std::array::from_fn(|c| inverse.col(c).truncate().to_array());
        world.push(w);
    }
    Gta6Skeleton { bones }
}

/// SKEL_ROOT, SKEL_Spine0 under it and SKEL_Head under that, each a step along x.
fn gta6_skeleton() -> Gta6Skeleton {
    with_inverse_binds(vec![
        bone("SKEL_ROOT", None, [0.0, 0.0, 1.0]),
        bone("SKEL_Spine0", Some(0), [0.5, 0.0, 0.0]),
        bone("SKEL_Head", Some(1), [0.25, 0.0, 0.0]),
    ])
}

fn close(a: Mat4, b: Mat4) -> bool {
    a.abs_diff_eq(b, 1e-5)
}

#[test]
fn a_gta6_skeleton_becomes_one_whose_bind_world_is_each_parents_world_times_the_local() {
    let source = gta6_skeleton();
    let skeleton = skeleton(&source);
    let local = |b: &Bone| Mat4::from_translation(Vec3::from(b.translation));
    let root = local(&source.bones[0]);
    let spine = root * local(&source.bones[1]);
    let head = spine * local(&source.bones[2]);
    assert_eq!(skeleton.bone_count(), 3);
    assert_eq!(skeleton.bones[2].name, "SKEL_Head");
    assert!(close(skeleton.bind_world[0], root));
    assert!(close(skeleton.bind_world[1], spine));
    assert!(close(skeleton.bind_world[2], head));
}

#[test]
fn a_window_s_root_motion_is_the_mover_s_change_since_its_start_in_the_start_s_frame() {
    let start = (Vec3::new(1.5, -2.25, 0.125), Quat::from_rotation_z(0.9));
    let step = (Vec3::new(0.3, 2.0, -0.05), Quat::from_rotation_z(-0.4));
    let now = Mat4::from_rotation_translation(start.1, start.0)
        * Mat4::from_rotation_translation(step.1, step.0);
    let (_, rotation, translation) = now.to_scale_rotation_translation();
    let moved = from_window_start(start, (translation, rotation));
    assert!(moved.translation.abs_diff_eq(step.0, 1e-5), "{moved:?}");
    assert!(moved.rotation.abs_diff_eq(step.1, 1e-5), "{moved:?}");
}

/// Three bones in a chain, each turned about another axis and stepped along all three.
fn chain() -> Gta6Skeleton {
    with_inverse_binds(vec![
        turned(
            "SKEL_ROOT",
            None,
            Quat::from_rotation_z(0.3),
            [0.2, -0.4, 1.1],
        ),
        turned(
            "SKEL_Spine0",
            Some(0),
            Quat::from_rotation_x(0.5),
            [0.5, 0.1, -0.2],
        ),
        turned(
            "SKEL_Head",
            Some(1),
            Quat::from_rotation_y(-0.7),
            [0.25, 0.6, 0.05],
        ),
    ])
}

/// A model whose palette is `palette` and whose matrix index is `matrix_index`.
fn model(palette: Palette, matrix_index: u8) -> Model {
    Model {
        geometries: Vec::new(),
        palette: Ok(palette),
        matrix_index,
        render_mask: 1,
    }
}

/// The sorted hash palette of `names`, and where each name sits in it.
fn hash_palette(names: &[&str]) -> (Palette, Vec<u16>) {
    let mut hashes: Vec<u32> = names.iter().map(|n| hash(n)).collect();
    hashes.sort_unstable();
    let at = (names.iter())
        .map(|n| hashes.iter().position(|h| *h == hash(n)).unwrap() as u16)
        .collect();
    (Palette::Hashes(hashes), at)
}

/// One vertex's weights and indices: lanes 0 to 3 in channels 16 and 20, 4 to 7 in 17 and 21.
fn lanes(weights: &[u8], indices: &[u16]) -> Vertices {
    let four = |k: usize, of: &[u8]| -> [f32; 4] {
        std::array::from_fn(|l| of.get(4 * k + l).map_or(0.0, |w| f32::from(*w) / 255.0))
    };
    let joints = |k: usize| -> [u16; 4] {
        std::array::from_fn(|l| indices.get(4 * k + l).copied().unwrap_or(0))
    };
    let sets = weights.len().div_ceil(4);
    Vertices {
        weights: (0..sets)
            .map(|k| (16 + k as u8, vec![four(k, weights)]))
            .collect(),
        joints: (0..sets).map(|k| (20 + k as u8, vec![joints(k)])).collect(),
        ..Vertices::default()
    }
}

/// The skin matrices of `source` with `moved` locals set over its bind pose.
fn skin_of(source: &Gta6Skeleton, moved: &[(u16, Quat, Vec3)]) -> Vec<Mat4> {
    let skeleton = skeleton(source);
    let mut pose = Pose::bind(&skeleton);
    for (bone, rotation, translation) in moved {
        pose.set_local(
            *bone,
            crate::pose::BoneTransform {
                translation: *translation,
                rotation: *rotation,
                scale: Vec3::ONE,
            },
        );
    }
    let (mut world, mut skin) = (Vec::new(), Vec::new());
    pose.pose_into(&skeleton, &mut world, &mut skin);
    skin
}

fn skinned(mesh: &SkinnedMesh, skin: &[Mat4]) -> Vec3 {
    let (mut positions, mut normals) = (Vec::new(), Vec::new());
    mesh.skin_into(skin, &mut positions, &mut normals);
    Vec3::from(positions[0])
}

const VERTEX: [f32; 3] = [0.7, -0.3, 1.9];

#[test]
fn the_skeleton_the_pose_code_takes_keeps_the_inverse_binds_the_file_states() {
    let mut source = chain();
    source.bones[1].inverse_bind = [
        [1.0, 2.0, 3.0],
        [4.0, 5.0, 6.0],
        [7.0, 8.0, 9.0],
        [10.0, 11.0, 12.0],
    ];
    let read = skeleton(&source);
    let stated = Mat4::from_cols_array(&[
        1.0, 2.0, 3.0, 0.0, 4.0, 5.0, 6.0, 0.0, 7.0, 8.0, 9.0, 0.0, 10.0, 11.0, 12.0, 1.0,
    ]);
    assert_eq!(read.inverse_bind[1], stated);
    assert!(close(read.inverse_bind[2], read.bind_world[2].inverse()));
}

#[test]
fn a_vertex_bound_to_one_bone_moves_by_that_bones_world_times_its_inverse_bind() {
    let source = chain();
    let (palette, at) = hash_palette(&["SKEL_ROOT", "SKEL_Spine0", "SKEL_Head"]);
    let vertices = lanes(&[255], &[at[1]]);
    let mesh = skin(
        &vertices,
        &[VERTEX],
        &[[0.0, 0.0, 1.0]],
        &model(palette, 0),
        None,
        &source,
    )
    .expect("every index joins");
    assert_eq!(mesh.bones_used, [1]);

    let (spin, step) = (Quat::from_rotation_y(1.1), Vec3::new(-0.3, 0.8, 0.4));
    let moved = skin_of(&source, &[(1, spin, step)]);
    let world = local_of(&source.bones[0]) * Mat4::from_rotation_translation(spin, step);
    let bind = local_of(&source.bones[0]) * local_of(&source.bones[1]);
    let expected = (world * bind.inverse()).transform_point3(Vec3::from(VERTEX));
    let got = skinned(&mesh, &moved);
    assert!(got.distance(expected) < 1e-4, "{got} against {expected}");
    let reversed = (bind.inverse() * world).transform_point3(Vec3::from(VERTEX));
    assert!(
        got.distance(reversed) > 0.1,
        "the reverse order lands elsewhere"
    );

    // At bind the vertex stays where the file put it.
    let rest = skinned(&mesh, &skin_of(&source, &[]));
    assert!(rest.distance(Vec3::from(VERTEX)) < 1e-4, "{rest}");
}

#[test]
fn a_palette_entry_of_zero_joins_no_bone_even_where_a_bone_has_hash_zero() {
    let mut body = chain();
    body.bones[0].hash = 0;
    let spine = hash("SKEL_Spine0");
    let model = model(Palette::Hashes(vec![0, spine]), 0);
    let normal = [[0.0, 0.0, 1.0]];
    let vertices = lanes(&[200, 55], &[0, 1]);
    let mesh = skin(&vertices, &[VERTEX], &normal, &model, None, &body).unwrap();
    assert_eq!(
        mesh.influences[0],
        VertexInfluences::rigid(1),
        "renormalised"
    );
    let only_zero = lanes(&[255], &[0]);
    assert_eq!(
        skin(&only_zero, &[VERTEX], &normal, &model, None, &body).unwrap_err(),
        Unjoined::NoSuchHash { hash: 0 }
    );
}
