use super::*;

fn close(actual: f32, expected: f32) -> bool {
    (actual - expected).abs() < 1e-5
}

#[test]
fn a_garbage_clock_does_not_overflow() {
    // i32::MAX mod 24 = 7, so (7 + 1) mod 24 = 8 is not A = 6; outside [6, 18): 0.
    assert!(close(hour_window(6, 18, i32::MAX, i32::MAX, i32::MAX), 0.0));
}

#[test]
fn the_name_hash_matches_the_loaders_constant() {
    // Worked by hand: after "name" h = 0xE7ECD7B6; mixed 0x27539566 -> 0x27577F14 -> 0xE6E17F14.
    assert_eq!(name_hash("name"), 0xE6E1_7F14);
}
