use super::*;

fn assert_close3(actual: Vec3, expected: Vec3, tolerance: f32) {
    assert!(
        (actual - expected).abs().max_element() <= tolerance,
        "{actual:?} is not within {tolerance} of {expected:?}"
    );
}

fn tunables() -> SunTunables {
    // x1 is not in the image; 11000 is a test value.
    SunTunables::image_defaults(11000.0)
}

/// Observer at y 0 (latitude 25.8) and the west edge (longitude -81.8).
fn camera() -> Vec3 {
    Vec3::new(-11000.0, 0.0, 0.0)
}

#[test]
fn the_equinox_sun_crosses_the_meridian_at_noon_and_rises_due_east() {
    let noon = solar_noon(80, 0.0, &tunables());
    let geometry = SunGeometry::new(80, noon, camera(), &tunables());
    // Latitude 24 + 3.6 * 0.5 = 25.8: noon sun south at elevation 64.2,
    // (0, -sin 25.8, cos 25.8) = (0, -0.435231, 0.900319).
    assert_close3(
        geometry.direction(noon),
        Vec3::new(0.0, -0.435231, 0.900319),
        1e-5,
    );
    // Six hours earlier the hour angle is a quarter turn less: due east on the horizon.
    assert_close3(
        geometry.direction(noon - 0.25),
        Vec3::new(1.0, 0.0, 0.0),
        1e-5,
    );
}
