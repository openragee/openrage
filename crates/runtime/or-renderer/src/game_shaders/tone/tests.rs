use glam::Vec4;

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

fn lit_by(sun: f32, ambient: f32) -> Lighting {
    Lighting {
        directional_colour: Vec4::new(sun, sun, sun, 0.0),
        natural_ambient: [Vec4::splat(ambient); 2],
        ..Lighting::default()
    }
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

#[test]
fn curves_blended_by_the_stops_of_the_light_are_written_as_that_blend_whatever_the_frames_stops() {
    let tone = Tone {
        bright_exposure: -5.0,
        dark_exposure: -2.5,
        stops: 0.0,
        ..Tone::new(&install(), None, &lit_by(1.0, 1.0))
    };
    // The frame's own stops, held at nought, would give the dark curve at noon.
    assert_eq!(tone.values()["TonemapParams"], vec![0.4, 2.0]);
    let noon = tone.blended_by(-12.0);
    assert_eq!(noon.values()["TonemapParams"], vec![0.0, 0.0]);
    assert_eq!(
        noon.one_over_white_point(),
        1.0 / install().bright.w.max(1e-4)
    );
    // A linear exposure of two to the minus twelve, taken as stops, would be the dark curve whole.
    assert_eq!(
        tone.blended_by((-12f32).exp2()).values()["TonemapParams"],
        vec![0.0, 1.0]
    );
    let dusk = tone.blended_by(-4.375);
    assert_eq!(dusk.values()["TonemapParams"], vec![0.0, 0.25]);
    let night = tone.blended_by(3.1);
    assert_eq!(night.values()["TonemapParams"], vec![0.0, 1.0]);
}
