use super::*;

const TIME: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<time_data version="1.000000" mode="dynamic">
  <suninfo sun_roll="122" sun_yaw="0.0"/>
  <mooninfo moon_roll="-122" moon_wobble_freq="2" moon_wobble_amp="0.2" moon_wobble_offset="0.375"/>
  <sample name="00:00" hour="0" duration="4" uw_tc_mod="underwater"/>
  <sample name="06:00" hour="6" duration="0" uw_tc_mod="underwater"/>
  <sample name="12:00" hour="12" duration="0" uw_tc_mod="underwater"/>
  <sample name="22:00" hour="22" duration="0" uw_tc_mod="underwater"/>
  <region name="URBAN"/>
</time_data>"#;

fn cycle(name: &str, global: [f32; 4], urban: [f32; 4]) -> String {
    let row = |v: [f32; 4]| format!("{} {} {} {}", v[0], v[1], v[2], v[3]);
    format!(
        r#"<timecycle_keyframe_data version="1.000000">
  <cycle name="{name}" regions="2">
    <region name="GLOBAL">
      <light_dir_mult> {} </light_dir_mult>
      <fog_start>
        100.0 100.0 100.0 100.0
      </fog_start>
    </region>
    <region name="URBAN">
      <light_dir_mult> {} </light_dir_mult>
    </region>
  </cycle>
</timecycle_keyframe_data>"#,
        row(global),
        row(urban)
    )
}

fn cycles() -> Timecycle {
    let mut timecycle = Timecycle::new(TIME);
    timecycle.add_cycles(&cycle(
        "CLEAR",
        [0.0, 10.0, 20.0, 30.0],
        [1.0, 1.0, 1.0, 1.0],
    ));
    timecycle.add_cycles(&cycle("RAIN", [0.0, 0.0, 0.0, 0.0], [2.0, 2.0, 2.0, 2.0]));
    timecycle
}

#[test]
fn a_keyframe_blends_the_samples_of_the_hour_and_the_weather() {
    let timecycle = cycles();
    // 9 o'clock is halfway from the 6 sample to the 12 one, and CLEAR is all of the weather
    let frame = timecycle.keyframe(9.0, "CLEAR", "CLEAR", 0.0, 0.0).unwrap();
    assert!((frame.get("light_dir_mult").unwrap() - 15.0).abs() < 1e-5);
    assert_eq!(frame.get("fog_start"), Some(100.0));
    // Half of the way from clear to rain is half of the value
    let mixed = timecycle.keyframe(9.0, "clear", "rain", 0.5, 0.0).unwrap();
    assert!((mixed.get("light_dir_mult").unwrap() - 7.5).abs() < 1e-5);
}
