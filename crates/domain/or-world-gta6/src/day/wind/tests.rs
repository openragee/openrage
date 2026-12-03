use super::*;

fn assert_close(actual: f32, expected: f32, tolerance: f32) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} is not within {tolerance} of {expected}"
    );
}

fn assert_close3(actual: Vec3, expected: Vec3, tolerance: f32) {
    assert!(
        (actual - expected).abs().max_element() <= tolerance,
        "{actual:?} is not within {tolerance} of {expected:?}"
    );
}

/// The variable table's defaults for v1103..v1121.
fn variables() -> WindVariables {
    WindVariables {
        heading_weight: 0.0,
        heading_degrees: 0.0,
        gust_strength_kmh: [10.0, 30.0],
        gust_duration: [3.0, 20.0],
        gust_interval: [0.0, 0.0],
        speed_a_kmh: [0.0, 0.0],
        speed_b_kmh: [0.0, 0.0],
        speed_mult: 1.0,
        falloff_height: 0.0,
    }
}

#[test]
fn the_heading_moves_toward_the_timecycle_the_short_way() {
    let mut v = variables();
    v.heading_weight = 0.5;
    v.heading_degrees = 10.0;
    // 350 -> 10: arc = wrap(10 - 350) = +20 degrees = 0.349066; 6.108652 + 0.5 * 0.349066 = 6.283185,
    // wrapped: (6.283185 + pi) % 2 pi - pi = about 0. Without the outer wrap a = 6.283; the long arc gives -pi.
    let a = heading(350.0, &v);
    assert_close(a, 0.0, 1e-5);
    assert_close3(direction(a), Vec3::new(0.0, -1.0, 0.0), 1e-5);
}
