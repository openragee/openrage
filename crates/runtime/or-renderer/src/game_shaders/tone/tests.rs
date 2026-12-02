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

// Holds the code to the private notes of what the game's composite pass is handed, not to the game.
#[test]
fn the_composite_pass_is_handed_the_bloom_the_vignette_as_the_day_states_it_and_the_screens_gamma()
{
    let mut moment = Keyframe::default();
    for (name, value) in [
        ("postfx_vignetting_intensity", 0.25),
        ("postfx_vignetting_radius", 3.0),
        ("postfx_vignetting_contrast", 0.5),
        ("postfx_vignetting_col_r", 0.125),
        ("postfx_vignetting_col_g", 0.25),
        ("postfx_vignetting_col_b", 0.5),
        ("postfx_intensity_bloom", 2.0),
        ("postfx_bright_pass_thresh", 1.5),
        ("postfx_exposure", 0.75),
        ("postfx_exposure_min", -1.0),
        ("postfx_exposure_max", 2.5),
    ] {
        moment.set(name, value);
    }
    let settings = ToneSettings::from_visual(&|name, default| match name {
        "Adaptation.step.size.mult" => 6.0,
        "Adaptation.max.step.size" => 12.0,
        "Adaptation.min.step.size" => 0.25,
        "Adaptation.threshold" => 0.5,
        _ => default,
    });
    let tone = Tone::new(&settings, Some(&moment), &Lighting::default());
    let handed = tone.composite_values();
    // One less the strength, the radius, and one and the share of the radius past one the contrast states.
    assert_eq!(
        handed["VignettingParams"],
        [1.0 - 0.25, 3.0, 1.0 + (3.0 - 1.0) * 0.5, 0.0]
    );
    assert_eq!(handed["VignettingColor"], [0.125, 0.25, 0.5, 0.0]);
    assert_eq!(handed["Gamma"], [1.0 / 2.2]);
    assert_eq!(handed["BloomParams"], tone.bloom.params());
    assert_eq!(handed["BloomParams"][1], 2.0);
    // What a measured exposure is worked out by: the install's curve and steps, and the moment's tweak and bounds.
    let metering = tone.metering;
    assert_eq!(
        (
            metering.curve_scale,
            metering.curve_power,
            metering.curve_offset
        ),
        (
            settings.curve_scale,
            settings.curve_power,
            settings.curve_offset
        )
    );
    assert_eq!(
        (metering.tweak, metering.least, metering.most),
        (0.75, -1.0, 2.5)
    );
    assert_eq!(
        (
            metering.step_mult,
            metering.max_step,
            metering.min_step,
            metering.threshold
        ),
        (6.0, 12.0, 0.25, 0.5)
    );
}
