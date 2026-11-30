use super::*;

fn keyframe(pairs: &[(&str, f32)]) -> Keyframe {
    let mut k = Keyframe::default();
    for (name, value) in pairs {
        k.set(name, *value);
    }
    k
}

/// Settings of this test's own, not an install's.
fn settings() -> ExposureSettings {
    ExposureSettings {
        min_step: 0.2,
        max_step: 10.0,
        step_mult: 1.0,
        bodies: LightTunables::image_defaults(),
    }
}

#[test]
fn adaptation_moves_at_a_held_rate_and_never_past_its_target() {
    let settings = settings();
    let k = keyframe(&[("postfx_exposure_adaption_step_mult", 0.5)]);
    let step = adapt(&settings, &k, 0.0, 4.0, 0.1);
    assert!((step - 0.2).abs() < 1e-5, "{step}");
    // Slower than the least step: the least step, held at the target.
    assert_eq!(adapt(&settings, &k, 3.99, 4.0, 1.0), 4.0);
    assert!((adapt(&settings, &k, 3.0, 4.0, 0.1) - 3.05).abs() < 1e-5);
    // Faster than the most: the most.
    let fast = keyframe(&[("postfx_exposure_adaption_step_mult", 1.0)]);
    assert_eq!(adapt(&settings, &fast, 0.0, -50.0, 1.0), -10.0);
    assert_eq!(
        adapt(&settings, &k, 1.0, 4.0, 0.0),
        4.0,
        "no time, no history"
    );
}
