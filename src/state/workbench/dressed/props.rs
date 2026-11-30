//! A prop worn on the dressed ped: carried to the bone of its anchor, and bound to that bone so that a clip moves it with the ped.
//!
//! ⚠ A prop is stored in the axes of the bone it is worn at, where a component is stored in the skeleton's own space and
//! drawn as it is. So a prop is carried by the bone's bind transform at rest, and a rigid skin to that one bone lets the
//! pose the clip gives the bone move it from there.

use std::sync::Arc;

use glam::Mat4;
use or_anim::skin::VertexInfluences;
use or_anim::SkinnedMesh;
use or_wardrobe::Ped;

use crate::render::dressed::Geometry;

/// `geometry` carried by `at`: positions as points and normals as directions.
pub(super) fn placed(geometry: &[Geometry], at: Mat4) -> Vec<Geometry> {
    (geometry.iter())
        .map(|g| Geometry {
            vertices: (g.vertices.iter())
                .map(|v| or_renderer::MeshVertex {
                    position: at.transform_point3(v.position.into()).into(),
                    normal: at
                        .transform_vector3(v.normal.into())
                        .normalize_or_zero()
                        .into(),
                    ..*v
                })
                .collect(),
            indices: g.indices.clone(),
        })
        .collect()
}

/// What a prop draws as when worn at bone `bone` of the skeleton, whose bind transform is `at`: its meshes carried there, and for each a skin that holds every vertex to that bone.
pub(super) fn carried(
    geometry: &[Geometry],
    (bone, at): (usize, Mat4),
) -> (Arc<Vec<Geometry>>, Vec<Option<Arc<SkinnedMesh>>>) {
    let geometry = placed(geometry, at);
    let skins = geometry
        .iter()
        .map(|g| {
            Some(Arc::new(SkinnedMesh {
                influences: vec![VertexInfluences::rigid(bone as u16); g.vertices.len()],
                bind_positions: g.vertices.iter().map(|v| v.position).collect(),
                bind_normals: g.vertices.iter().map(|v| v.normal).collect(),
                bones_used: vec![bone as u16],
                ..SkinnedMesh::default()
            }))
        })
        .collect();
    (Arc::new(geometry), skins)
}

impl super::Dressed {
    /// Where the bone called `bone` of `ped`'s skeleton stands at rest, with its place in the skeleton; none while the skeleton is not read.
    pub fn bone_at_rest(&self, ped: Ped, bone: &str) -> Option<(usize, Mat4)> {
        let skeleton = self.skeleton(ped)?;
        let at = (skeleton.bones.iter()).position(|b| b.name.eq_ignore_ascii_case(bone))?;
        Some((at, *skeleton.bind_world.get(at)?))
    }
}

/// A skeleton of a root and a head bone a metre and six tenths above it, which a hat is worn at.
#[cfg(test)]
pub(crate) fn head_skeleton() -> or_anim::Skeleton {
    use or_io::gta5::{CrBoneData, CrSkeletonData, Vec4V};
    let v4 = |x: f32, y: f32, z: f32, w: f32| Vec4V {
        x,
        y,
        z,
        w,
        ..Vec4V::default()
    };
    let bone = |index: u16, name: &str, parent: i16, z: f32| CrBoneData {
        rotation: v4(0.0, 0.0, 0.0, 1.0),
        translation: v4(0.0, 0.0, z, 0.0),
        scale: v4(1.0, 1.0, 1.0, 0.0),
        next_index: -1,
        parent_index: parent,
        name: name.to_string(),
        index,
        bone_id: 100 + index,
        ..CrBoneData::default()
    };
    or_anim::Skeleton::build(&CrSkeletonData {
        parent_indices: vec![-1, 0],
        bones: vec![bone(0, "SKEL_ROOT", -1, 0.0), bone(1, "SKEL_Head", 0, 1.6)],
        ..CrSkeletonData::default()
    })
}
