use super::*;

#[test]
fn the_plan_reads_the_frame_first_writes_it_last_and_fills_each_buffer_before_it_reads_it() {
    let steps = plan();
    assert_eq!(
        steps.first().map(|s| (s.0, s.1)),
        Some((Kind::Bright, Slot::Frame))
    );
    assert_eq!(
        steps.last().map(|s| (s.0, s.2)),
        Some((Kind::Add(Amount::Whole), Slot::Frame))
    );
    let mut written = vec![Slot::Frame];
    for (kind, from, to) in &steps {
        assert!(
            written.contains(from),
            "{kind:?} reads {from:?} before it holds anything"
        );
        if !matches!(kind, Kind::Add(_)) {
            // What is not added is written whole, so it is written once before it is read
            written.retain(|slot| slot != to);
        }
        written.push(*to);
    }
    // The blurs of the four sizes: one across and down at half, a quarter, and twice at an eighth and a sixteenth, and once more at half
    let across = steps.iter().filter(|s| s.0 == Kind::Across).count();
    assert_eq!(across, 1 + 1 + 2 + 2 + 1);
    // Every buffer is part of the plan
    for buffer in Slot::BUFFERS {
        assert!(
            steps.iter().any(|s| s.1 == buffer || s.2 == buffer),
            "{buffer:?}"
        );
    }
}
