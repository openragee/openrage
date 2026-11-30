//! The decimator cuts a geometry to the ratio asked and invents nothing: every vertex it keeps is a vertex of the source.

mod common;

use common::{farthest_from_surface, sphere};
use or_interchange::doctor::decimate::{decimate, target_of};
use or_interchange::Primitive;

/// Whether vertex `v` of `kept` is a vertex of `source` in every channel, bit for bit.
fn is_a_vertex_of(kept: &Primitive, v: usize, source: &Primitive) -> bool {
    (0..source.positions.len()).any(|s| {
        kept.positions[v] == source.positions[s]
            && kept.normals[v] == source.normals[s]
            && kept.tangents[v] == source.tangents[s]
            && kept.uvs.iter().zip(&source.uvs).all(|(k, o)| k[v] == o[s])
            && kept
                .colours
                .iter()
                .zip(&source.colours)
                .all(|(k, o)| k[v] == o[s])
            && kept.joints[v] == source.joints[s]
            && kept.weights[v] == source.weights[s]
    })
}

#[test]
fn a_sphere_is_cut_to_the_ratio_asked_and_keeps_its_texture_seam_and_its_skin() {
    let source = sphere(24, 48);
    let triangles = source.indices.len() / 3;
    for ratio in [0.5f32, 0.25, 0.1] {
        let cut = decimate(&source, ratio);
        let target = target_of(triangles, ratio);
        assert_eq!(cut.target, target);
        assert!(
            cut.reached,
            "ratio {ratio}: stopped at {}",
            cut.triangles_after
        );
        // The last collapse takes two triangles, so the result is the target or one under it.
        assert!(
            (target - 1..=target).contains(&cut.triangles_after),
            "ratio {ratio}: {} triangles for a target of {target}",
            cut.triangles_after
        );
        assert_eq!(cut.primitive.indices.len() / 3, cut.triangles_after);
        assert_eq!(cut.primitive.positions.len(), cut.vertices_after);
        assert!(cut.vertices_after < cut.vertices_before);

        let kept = &cut.primitive;
        let count = kept.positions.len();
        assert!(kept.indices.iter().all(|i| (*i as usize) < count));
        assert!(kept
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .all(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]));
        // Nothing is invented: each vertex is one the source had, in every channel.
        for v in 0..count {
            assert!(
                is_a_vertex_of(kept, v, &source),
                "ratio {ratio}: vertex {v} is new"
            );
        }
        // The channel set is the source's.
        assert_eq!(kept.uvs.len(), source.uvs.len());
        assert_eq!(kept.colours.len(), source.colours.len());
        assert_eq!(kept.uv_channels, source.uv_channels);
        // No triangle reaches across the seam, where the texture runs from 1 back to 0.
        let widest = kept
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let us = [0, 1, 2].map(|k| kept.uvs[0][t[k] as usize][0]);
                us.iter().cloned().fold(f32::MIN, f32::max)
                    - us.iter().cloned().fold(f32::MAX, f32::min)
            })
            .fold(0.0, f32::max);
        assert!(
            widest < 0.5,
            "ratio {ratio}: a triangle spans {widest} of the texture"
        );
        // The skin of every kept vertex sums to a whole.
        assert!(kept
            .weights
            .iter()
            .all(|w| (w.iter().sum::<f32>() - 1.0).abs() < 1e-6));
        // The surface stays near where it was.
        let off = farthest_from_surface(&source, kept);
        let bound = match ratio {
            r if r >= 0.5 => 0.05,
            r if r >= 0.25 => 0.1,
            _ => 0.25,
        };
        assert!(
            off < bound,
            "ratio {ratio}: the source lies {off} from the result"
        );
    }
}

#[test]
fn a_texture_seam_is_never_torn() {
    let source = common::sheet_with_a_seam(16);
    assert_eq!(common::cracks(&source), 0);
    let cut = decimate(&source, 0.2);
    assert!(
        cut.reached,
        "stopped at {} of {}",
        cut.triangles_after, cut.target
    );
    assert_eq!(common::cracks(&cut.primitive), 0, "a crack opened");
    // The texture still jumps by a quarter across the seam and by nothing else: no triangle spans more than the jump and its own width.
    let kept = &cut.primitive;
    let widest = kept
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| {
            let us = [0, 1, 2].map(|k| kept.uvs[0][t[k] as usize][0]);
            us.iter().cloned().fold(f32::MIN, f32::max)
                - us.iter().cloned().fold(f32::MAX, f32::min)
        })
        .fold(0.0, f32::max);
    assert!(widest <= 0.5, "a triangle spans {widest} of the texture");
}
