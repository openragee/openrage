use super::*;

fn assert_close(actual: f32, expected: f32, tolerance: f32) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} is not within {tolerance} of {expected}"
    );
}

fn entry(weather: u32, time: f32) -> DayEntry {
    DayEntry { weather, time }
}

#[test]
fn a_cycle_index_past_63_reads_cycle_0() {
    assert_eq!(cycle_slot(63), 63);
    assert_eq!(cycle_slot(64), 0);
    assert_eq!(cycle_slot(u32::MAX), 0);
}

#[test]
fn a_negative_or_nan_duration_is_0() {
    // -1 and NaN become 0, so the step gives min(dt/0 = inf, 1) = 1 at once; -1 kept
    // would give max(0, dt/-1) = 0 for ever.
    assert_close(AutoTransition::start(2, 5, -1.0).duration, 0.0, 0.0);
    assert_close(AutoTransition::start(2, 5, f32::NAN).duration, 0.0, 0.0);
    assert_close(AutoTransition::start(2, 5, 0.0).duration, 0.0, 0.0);
    let mut change = AutoTransition::start(2, 5, -1.0);
    change.advance(1.0);
    assert!(change.finished());
    // -1 s would be -1000 ms; 0 ms gives left/total = -1000/0 = -inf < 0 after dt 1, so weight 1.
    let queued = QueuedWeather::new(7, -1.0);
    assert_close(queued.total_ms, 0.0, 0.0);
    assert_close(queued.left_ms, 0.0, 0.0);
    assert_eq!(queued.advance(1.0), QueueStep::Commit(7));
}

#[test]
fn a_nan_time_is_passed_over() {
    let records = vec![DayRecord {
        entries: vec![entry(1, f32::NAN), entry(1, 0.52)],
    }];
    // NaN - 0.5 is skipped; 0.52 - 0.5 = 0.02. Kept, the NaN would stay best and be returned.
    let hit = find_in_schedule(&[0], &records, 0, 0.5, 1).expect("weather 1 is scheduled");
    assert_eq!(hit.day_offset, 0);
    assert_close(hit.time_offset, 0.02, 1e-6);
    // A NaN day fraction makes every offset NaN: nothing is found.
    assert_eq!(find_in_schedule(&[0], &records, 0, f32::NAN, 1), None);
}
