use super::*;

#[test]
fn air_a_keyframe_gives_no_height_still_gives_a_camera_a_sky_and_never_a_panic() {
    // The Kármán line is a keyframe's own number, which nothing holds above the camera.
    for karman in [0.0, -5.0, f32::NAN] {
        let mut k = Keyframe::default();
        k.set("sky_new_karman_line", karman);
        let seen = Atmosphere::of(&k).radiance_from(300.0, [0.0, 0.0, 1.0], [0.0, -0.6, 0.8], 1e5);
        assert!(seen.iter().all(|c| c.is_finite()), "{karman}: {seen:?}");
    }
}

#[test]
fn an_unstated_atmosphere_is_the_published_earth_one() {
    let air = Atmosphere::of(&Keyframe::default());
    assert_eq!((air.ground, air.top), (6360.0, 6460.0));
    assert_eq!(
        (air.rayleigh_height, air.mie_height),
        (8.0, f64::from(1.2f32))
    );
    let earth = |got: [f64; 3], want: [f64; 3]| (0..3).all(|c| (got[c] - want[c]).abs() < 1e-9);
    assert!(
        earth(air.rayleigh, [0.005802, 0.013558, 0.0331]),
        "{:?}",
        air.rayleigh
    );
    assert!(earth(air.mie_scattering, [0.003996; 3]));
    assert!(earth(air.mie_absorption, [0.000444; 3]));
    assert!(
        earth(air.ozone, [0.000650, 0.001881, 0.000085]),
        "{:?}",
        air.ozone
    );
    // The ozone's density is a tent between ten and forty kilometres.
    assert!(air.densities(10.0)[2] < 1e-6);
    assert!((air.densities(25.0)[2] - 1.0).abs() < 1e-6);
    assert_eq!(air.densities(41.0)[2], 0.0);
}
