use super::*;

fn close(actual: f32, expected: f32, tolerance: f32) -> bool {
    (actual - expected).abs() <= tolerance
}

#[test]
fn saturate_maps_nan_to_zero() {
    // max(NaN, 0) is 0, then min(0, 1) is 0; clamp would have kept NaN.
    assert_eq!(saturate(f32::NAN), 0.0);
    assert_eq!(saturate_f64(f64::NAN), 0.0);
    // A zero blend width: (200 - 200) / 0 is NaN, so near is 0.
    let flat = CoronaTunables {
        far_blend_width: 0.0,
        ..CoronaTunables::default()
    };
    assert_eq!(corona_near(200.0, &flat), 0.0);
}

#[test]
fn lamp_mode_bits_pick_night_day_always_or_never() {
    // At 03:00 with d = 60, o = 0 the night amount is 1; at 12:00 it is 0.
    let night = 1 << 15;
    let day = 1 << 16;
    assert_eq!(lamp_hour_factor(night, 3.0, 60.0, 0.0), 1.0);
    assert_eq!(lamp_hour_factor(night, 12.0, 60.0, 0.0), 0.0);
    assert_eq!(lamp_hour_factor(day, 3.0, 60.0, 0.0), 0.0);
    assert_eq!(lamp_hour_factor(day, 12.0, 60.0, 0.0), 1.0);
    assert_eq!(lamp_hour_factor(0, 3.0, 60.0, 0.0), 1.0);
    // Both bits at 03:00, where the night amount is 1: never on.
    assert_eq!(lamp_hour_factor(night | day, 3.0, 60.0, 0.0), 0.0);
}

#[test]
fn map_light_chain_applies_the_clock_terms_only_without_a_handle() {
    // Without a handle: 2 * (1 * 0.25 * 2) * 3 = 3. With one: 2 * 3 = 6.
    let chain = MapLightChain {
        attr_intensity: 2.0,
        attr_bits_factor: 1.0,
        no_object_handle: true,
        clock_factor: 1.0,
        hour_factor: 0.25,
        global_intensity: 2.0,
        vehicle: Some(3.0),
        entity_state: None,
        attr_bit2: None,
        setup_bit: None,
        per_object: 1.0,
        final_factor: 1.0,
        entity_alpha: 255,
    };
    assert!(close(chain.intensity(), 3.0, 1e-6));
    let handled = MapLightChain {
        no_object_handle: false,
        ..chain
    };
    assert!(close(handled.intensity(), 6.0, 1e-6));
    // v302 and v310 multiply in when flagged: 3 * 0.5 * 4 = 6.
    let flagged = MapLightChain {
        attr_bit2: Some(0.5),
        setup_bit: Some(4.0),
        ..chain
    };
    assert!(close(flagged.intensity(), 6.0, 1e-6));
    // An owner at alpha 51 scales by 51 / 255 = 0.2: 3 * 0.2 = 0.6; alpha 0 puts the lamp out.
    let fading = MapLightChain {
        entity_alpha: 51,
        ..chain
    };
    assert!(close(fading.intensity(), 0.6, 1e-6));
    let gone = MapLightChain {
        entity_alpha: 0,
        ..chain
    };
    assert_eq!(gone.intensity(), 0.0);
}

#[test]
fn spot_normalisation_stays_finite_for_a_zero_outer_cone() {
    // Outer 0 degrees has cos 1 exactly: k = 1 gives exactly 1, k = 0 a finite n.
    let cos_inner = 1.0_f32.to_radians().cos();
    assert_eq!(spot_intensity_factor(cos_inner, 1.0, 1.0), 1.0);
    assert!(spot_intensity_factor(cos_inner, 1.0, 0.0).is_finite());
}

#[test]
fn main_cull_keeps_only_lights_within_400_m_by_day() {
    // Noon (0.5): 399 m kept, 401 m dropped; 400 m dropped too, as 400^2 = 160000 is not < 160000.
    // 0.9 is hour 21, so 401 m is kept.
    let camera = Vec3::ZERO;
    assert!(light_in_day_reach(Vec3::new(399.0, 0.0, 0.0), camera, 0.5));
    assert!(!light_in_day_reach(Vec3::new(401.0, 0.0, 0.0), camera, 0.5));
    assert!(!light_in_day_reach(Vec3::new(400.0, 0.0, 0.0), camera, 0.5));
    assert!(light_in_day_reach(Vec3::new(401.0, 0.0, 0.0), camera, 0.9));
}

#[test]
fn free_camera_splits_match_the_build() {
    // n = 0.5, f = 176.5517, f/n = 353.1; split1 = 0.1 * 44.5129 + 0.9 * 0.5 * 353.1^0.25 = 4.451 + 1.951 = 6.40;
    // split2 = 8.853 + 0.9 * 9.396 = 17.31; split3 = 13.254 + 0.9 * 40.73 = 49.91; near min(0.5, 0.05).
    let splits = cascade_splits(4, 1.0, CASCADE_DEFAULT_LAMBDA, 1.0, true, false, false);
    let expected = [0.05, 6.40, 17.31, 49.91, 176.55];
    for (actual, wanted) in splits.iter().zip(expected.iter()) {
        assert!(close(*actual, *wanted, 0.01), "{actual} against {wanted}");
    }
}

#[test]
fn a_zero_scale_collapses_the_splits_without_nan() {
    // Every split scales to 0, so near = far = 0 and the blend is skipped.
    let splits = cascade_splits(4, 0.0, 0.9, 1.0, true, false, false);
    assert!(splits.iter().all(|split| *split == 0.0));
}

#[test]
fn a_map_light_s_range_takes_its_side_s_scale_held_to_one() {
    // At the defaults nothing scales.
    assert_eq!(map_range_scale(map_light_flags(0), 1.0, 1.0), 1.0);
    // A light that states no side is outdoors only after set-up.
    assert_eq!(map_light_flags(0), 2);
    assert_eq!(map_light_flags(0x10), 0x10, "a flag that keeps its side");
    assert!(close(
        map_range_scale(map_light_flags(0), 0.5, 0.8),
        0.5,
        1e-6
    ));
    assert!(close(map_range_scale(1, 0.5, 0.8), 0.8, 1e-6));
    // Both sides: the larger, and never past one.
    assert!(close(map_range_scale(0, 0.5, 0.8), 0.8, 1e-6));
    assert_eq!(map_range_scale(2, 3.0, 1.0), 1.0);
    // A flag of the unscaled set leaves it whole.
    assert_eq!(map_range_scale(2 | 0x400, 0.5, 0.5), 1.0);
}
