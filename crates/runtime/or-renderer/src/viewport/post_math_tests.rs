use super::*;

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

fn assert_close(actual: f32, expected: f32) {
    assert!(close(actual, expected), "{actual} != {expected}");
}

#[test]
fn the_jitter_table_is_halton_2_3_mapped_to_minus_one_one() {
    // Index 1: (1/2, 1/3) -> (0, -1/3). Index 2: (1/4, 2/3) -> (-1/2, 1/3).
    // Index 3: (3/4, 1/9) -> (1/2, -7/9). Index 4: (1/8, 4/9) -> (-3/4, -1/9).
    let table = jitter_table();
    assert_close(table[0].x, 0.0);
    assert_close(table[0].y, -1.0 / 3.0);
    assert_close(table[1].x, -0.5);
    assert_close(table[1].y, 1.0 / 3.0);
    assert_close(table[2].x, 0.5);
    assert_close(table[2].y, -7.0 / 9.0);
    assert_close(table[3].x, -0.75);
    assert_close(table[3].y, -1.0 / 9.0);
    for point in table.iter() {
        assert!((-1.0..=1.0).contains(&point.x) && (-1.0..=1.0).contains(&point.y));
    }
}

#[test]
fn plus_weights_with_every_tap_zero_stay_zero() {
    // Tent at (2.5, 0): every tap is at least 1.5 texels away in x, so every weight is 0 and the sum is 0.
    let weights = plus_weights(ResolveKernel::Tent, Vec2::new(2.5, 0.0));
    assert_eq!(weights, [0.0; 5]);
}

#[test]
fn decay_is_exp_of_minus_dt_over_t_and_zero_for_an_unset_constant() {
    // dt = 1 s, T = 1 s: e^-1 = 0.367879. T = 0 (the image's value): 0.
    assert_close(decay(1.0, 1.0), 0.367_879_44);
    assert_close(decay(0.0, 0.0), 0.0);
}

fn test_knots() -> [Vec2; 7] {
    [
        Vec2::new(0.0, 0.0),
        Vec2::new(1.0, 10.0),
        Vec2::new(2.0, 10.0),
        Vec2::new(4.0, 0.0),
        Vec2::new(5.0, 0.0),
        Vec2::new(6.0, -2.0),
        Vec2::new(8.0, -2.0),
    ]
}

#[test]
fn the_exposure_curve_is_linear_between_knots_and_held_outside() {
    // 0.5 is half way 0 -> 10: 5. 3 is half way 10 -> 0: 5. 5.5 is half way 0 -> -2: -1.
    // -5 holds the first knot's 0; 9 holds the last knot's -2.
    let knots = test_knots();
    assert_close(exposure_offset(&knots, 0.5), 5.0);
    assert_close(exposure_offset(&knots, 3.0), 5.0);
    assert_close(exposure_offset(&knots, 5.5), -1.0);
    assert_close(exposure_offset(&knots, -5.0), 0.0);
    assert_close(exposure_offset(&knots, 9.0), -2.0);
}

fn frame_input(exposure: f32) -> WindowInput {
    WindowInput {
        exposure,
        dt: 0.1,
        reset: false,
        hold: false,
        live: false,
        force: false,
    }
}

#[test]
fn a_reset_empties_the_window_for_three_frames() {
    // Reset frame and the two after give (0, 1) live; the fourth pushes 5 at slot 0:
    // head 1, count 2, slot 1 never written, so (5 + 0) / 2 = 2.5.
    let mut window = ExposureWindow::new(4);
    window.update(&frame_input(7.0));
    let mut reset = frame_input(7.0);
    reset.reset = true;
    let empty = WindowMean {
        exposure: 0.0,
        dt: 1.0,
        live: true,
    };
    assert_eq!(window.update(&reset), empty);
    assert_eq!(window.update(&frame_input(7.0)), empty);
    assert_eq!(window.update(&frame_input(7.0)), empty);
    assert_close(window.update(&frame_input(5.0)).exposure, 2.5);
}

#[test]
fn the_tone_blend_weight_divides_by_one_on_an_empty_range() {
    // (1 - 0) / 4 = 0.25. a = b = 2: (2.3 - 2) / 1 = 0.3. (10 - 0) / 4 saturates to 1. NaN maps to 0.
    assert_close(tone_blend_weight(1.0, 0.0, 4.0), 0.25);
    assert_close(tone_blend_weight(2.3, 2.0, 2.0), 0.3);
    assert_close(tone_blend_weight(10.0, 0.0, 4.0), 1.0);
    assert_close(tone_blend_weight(f32::NAN, 0.0, 4.0), 0.0);
    let blended = blend_tone_sets(&[0.0; 8], &[4.0; 8], 0.25);
    assert_close(blended[7], 1.0);
}

fn neutral_grade(frame: &mut TimecycleFrame, base: usize) {
    for offset in 0..9 {
        frame[base + offset] = 1.0;
    }
    frame[base + 9] = 0.5;
    frame[base + 10] = 0.5;
    frame[base + 11] = 0.5;
    for offset in 12..18 {
        frame[base + offset] = 1.0;
    }
}

#[test]
fn a_pivot_of_zero_or_one_stays_finite() {
    // p = 0 and p = 1 would give 1/0; the margin keeps both reciprocals finite.
    let mut frame = [0.0_f32; FRAME_FLOATS];
    neutral_grade(&mut frame, GRADE_SET_1);
    neutral_grade(&mut frame, GRADE_SET_2);
    frame[GRADE_SET_1 + 9] = 0.0;
    frame[GRADE_SET_2 + 9] = 1.0;
    let block = GradeBlock::from_frame(&frame, 2.4);
    assert!(block.first.pivot.y.is_finite());
    assert!(block.second.pivot.x.is_finite());
    assert_close(block.first.mid.w, 0.0);
}

#[test]
fn the_packed_block_places_set_two_at_float_seventeen() {
    // Set 2 c0 at byte 0x44 = float 17, c4 at 0x84 = float 33; scalars at 34, 35; t at 36.
    let mut frame = [0.0_f32; FRAME_FLOATS];
    neutral_grade(&mut frame, GRADE_SET_1);
    neutral_grade(&mut frame, GRADE_SET_2);
    frame[GRADE_SET_2 + 0x0f] = 9.0;
    frame[GRADE_SET_2 + 0x15] = 7.0;
    frame[GRADE_SET_1 + 0x12] = 5.0;
    frame[GRADE_SET_2 + 0x12] = 6.0;
    frame[GRADE_SET_1 + 0x15] = 8.0;
    frame[GRADE_BLEND_VARIABLE] = 0.75;
    let floats = GradeBlock::from_frame(&frame, 2.0).to_floats();
    // Set 2 shadow (1, 1, 1) x 9, to the 0.5 = 3.
    assert_close(floats[17], 3.0);
    assert_close(floats[16], 8.0);
    assert_close(floats[33], 7.0);
    assert_close(floats[34], 5.0);
    assert_close(floats[35], 6.0);
    assert_close(floats[36], 0.75);
    // Set 1 c3 = (2, 2, 0, 0) at floats 12..16 for p = 0.5.
    assert_close(floats[12], 2.0);
    assert_close(floats[13], 2.0);
}
