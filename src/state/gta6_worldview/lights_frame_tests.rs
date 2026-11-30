use super::*;

fn light(kind: LightKind, x: f32, hours: u32) -> Light {
    Light {
        kind,
        position: [x, 0.0, 0.0],
        direction: [0.0, 0.0, -1.0],
        colour: [1.0, 0.5, 0.0],
        intensity: 10.0,
        radius: 5.0,
        falloff_exponent: 8.0,
        hours,
        flags: 0,
        cone_inner: 20.0,
        cone_outer: 40.0,
        length: 4.0,
        corona: [0.0; 3],
    }
}

fn placed(kind: LightKind, x: f32, hours: u32) -> Lamp {
    Lamp {
        light: light(kind, x, hours),
        reach: None,
        room: None,
    }
}

#[test]
fn the_nearest_by_the_edge_of_their_reach_are_kept_however_bright_a_far_one_is() {
    let mut far = placed(LightKind::Point, 60.0, ALL_HOURS);
    far.light.intensity = 10_000.0;
    let mut wide = placed(LightKind::Point, 40.0, ALL_HOURS);
    wide.light.radius = 38.0;
    let dim = placed(LightKind::Point, 10.0, ALL_HOURS);
    let one = frame_lights(&[far, dim], Vec3::ZERO, 12.0, 1.0, 1);
    assert_eq!(one.kept, [(Vec3::new(10.0, 0.0, 0.0), 1.0)]);
    let one = frame_lights(&[dim, wide], Vec3::ZERO, 12.0, 1.0, 1);
    assert_eq!(
        one.points[0].position.x, 40.0,
        "its reach comes to 2 m of the camera"
    );
}

#[test]
fn a_level_of_detail_light_with_a_placed_light_in_its_place_gives_way_to_it() {
    let lod = |x: f32| Lamp {
        light: light(LightKind::Point, x, ALL_HOURS),
        reach: Some([500.0, 100.0]),
        room: None,
    };
    let near = [placed(LightKind::Point, 10.015, 1)];
    let kept = without_placed(vec![lod(10.0), lod(10.05), lod(-0.001)], &near);
    let xs: Vec<f32> = kept.iter().map(|l| l.light.position[0]).collect();
    assert_eq!(xs, [10.05, -0.001]);
}

/// A straight ramp across the cosine, from the outer half angle (0) to the inner (1), as the spot pass fades a cone.
fn ramp(c: f32, outer: f32, inner: f32) -> f32 {
    let (o, i) = (outer.to_radians().cos(), inner.to_radians().cos());
    ((c - o) / (i - o)).clamp(0.0, 1.0)
}

/// What the pieces of a cone give together at the cosine `c` from the light's axis.
fn pieces_at(pieces: &[(f32, f32, f32, f32)], c: f32) -> f32 {
    (pieces.iter())
        .map(|&(way, outer, inner, share)| match outer >= 180.0 {
            true => share,
            false => share * ramp(way * c, outer.min(89.0), inner),
        })
        .sum()
}

#[test]
fn a_cone_wider_than_a_right_angle_is_a_point_less_the_cone_behind_it() {
    assert_eq!(cones_within(20.0, 60.0), [(1.0, 60.0, 20.0, 1.0)]);
    for (inner, outer) in [(40.0f32, 120.0f32), (100.0, 150.0), (10.0, 95.0)] {
        let pieces = cones_within(inner, outer);
        // Away from the degree either side of a right angle that the pass cannot reach.
        for degrees in [0.0f32, 30.0, 60.0, 80.0, 100.0, 120.0, 140.0, 170.0, 180.0] {
            let c = degrees.to_radians().cos();
            let (got, wanted) = (pieces_at(&pieces, c), ramp(c, outer, inner));
            assert!(
                (got - wanted).abs() < 0.03,
                "{inner} {outer} at {degrees}: {got} {wanted}"
            );
        }
    }
}
