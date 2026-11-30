use super::*;

/// The numbers of the install's visual settings.
fn install() -> ToneSettings {
    ToneSettings::from_visual(&|name, default| match name {
        "Tonemapping.bright.filmic.exposure" => -0.5,
        "Tonemapping.dark.filmic.exposure" => 3.0,
        "Tonemapping.dark.filmic.E" => 0.0,
        "Exposure.curve.scale" => -106.2,
        "Exposure.curve.power" => 0.007,
        "Exposure.curve.offset" => 104.7,
        _ => default,
    })
}

#[test]
fn a_setting_the_install_does_not_state_is_the_games_own() {
    let settings = install();
    assert_eq!(settings.bright.a, 0.22);
    assert_eq!(settings.bright.w, 4.0);
    assert_eq!(settings.dark.e, 0.0);
    assert_eq!(settings.bright.e, 0.01);
    assert_eq!(
        (settings.bright_exposure, settings.dark_exposure),
        (-0.5, 3.0)
    );
}

#[test]
fn the_exposure_follows_the_curve_of_the_luminance_and_stays_within_what_the_moment_allows() {
    let settings = install();
    // One unit of luminance wants a stop and a half less light
    assert!((settings.exposure(1.0, 0.0, -3.5, 5.0) + 1.5).abs() < 1e-4);
    // Darker frames want more light, and brighter ones less, as far as the moment lets them
    assert!(settings.exposure(0.01, 0.0, -3.5, 5.0) > settings.exposure(1.0, 0.0, -3.5, 5.0));
    assert_eq!(settings.exposure(5000.0, 0.0, -3.5, 5.0), -3.5);
    assert_eq!(settings.exposure(1e-6, 0.0, -3.5, 1.0), 1.0);
}
