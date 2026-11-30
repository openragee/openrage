use or_io::gta6::map::occluders::BoxOccluder;
use or_renderer::FlyCamera;

use super::*;

/// The occluders of one map of these boxes, each from its lowest corner to its highest.
fn walls(boxes: &[(Vec3, Vec3)]) -> Arc<[Arc<MapOccluders>]> {
    let boxes = (boxes.iter())
        .map(|(min, max)| BoxOccluder {
            corners: box_corners(*min, *max).map(|c| c.to_array()),
        })
        .collect();
    Arc::from([Arc::new(MapOccluders {
        boxes,
        models: Vec::new(),
    })])
}

/// Drawn for the default camera, which stands at the origin and looks along +Y with Z up.
fn drawn(occluders: &Arc<[Arc<MapOccluders>]>) -> Occlusion {
    let mut occlusion = Occlusion::default();
    let view_proj = FlyCamera::default().view_proj(1.0);
    occlusion.draw(occluders, view_proj, Vec3::ZERO);
    occlusion
}

/// A wall 20 m wide and high, 20 m ahead, a metre thick: its sides are at a half of the distance.
fn wall() -> (Vec3, Vec3) {
    (Vec3::new(-10.0, 20.0, -10.0), Vec3::new(10.0, 21.0, 10.0))
}

#[test]
fn a_sphere_half_out_from_behind_a_wall_is_seen() {
    let occlusion = drawn(&walls(&[wall()]));
    // Its centre on the line from the eye past the wall's side, and on the line past its top.
    assert!(!occlusion.hides(Vec3::new(25.0, 50.0, 0.0), 2.0));
    assert!(!occlusion.hides(Vec3::new(-25.0, 50.0, 0.0), 2.0));
    assert!(!occlusion.hides(Vec3::new(0.0, 50.0, 25.0), 2.0));
    // Barely out: a tenth of its radius past the side.
    assert!(!occlusion.hides(Vec3::new(25.0 + 2.0 * 1.1, 50.0, 0.0), 2.0));
}

/// Numbers from nought to one, the same on every run.
fn numbers(count: usize) -> Vec<f32> {
    let mut seed = 7u32;
    (0..count)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        })
        .collect()
}

#[test]
fn the_buffer_drawn_a_band_on_each_core_is_the_one_drawn_whole() {
    // Triangles over several bands, past the raster's edges and through one another.
    let n = numbers(900 * 3);
    let flat: Vec<[Vec3; 3]> = (n.as_chunks::<9>().0.iter())
        .map(|t| {
            let point = |k: usize| Vec3::new(t[k] * 160.0 - 16.0, t[k + 1] * 90.0 - 9.0, t[k + 2]);
            [point(0), point(3), point(6)]
        })
        .collect();
    let mut banded = Occlusion {
        corners: vec![0.0; CORNERS],
        ..Occlusion::default()
    };
    banded.raster(&flat);
    let mut whole = vec![0.0; CORNERS];
    for triangle in &flat {
        fill(&mut whole, 0, *triangle);
    }
    assert!(whole.iter().any(|near| *near > 0.0), "something is drawn");
    assert_eq!(banded.corners, whole);
}
