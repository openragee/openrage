use or_io::gta5::data::timecycle::Keyframe;

use super::*;

fn day() -> Keyframe {
    let mut day = Keyframe::default();
    for (name, value) in [
        ("sky_azimuth_east_col_b", 1.0),
        ("sky_azimuth_east_col_g", 0.6),
        ("sky_azimuth_east_col_inten", 1.0),
        ("sky_azimuth_west_col_b", 1.0),
        ("sky_azimuth_west_col_g", 0.6),
        ("sky_azimuth_west_col_inten", 1.0),
        ("sky_azimuth_transition_col_b", 0.9),
        ("sky_azimuth_transition_col_g", 0.7),
        ("sky_azimuth_transition_col_inten", 1.0),
        ("sky_azimuth_transition_position", 0.5),
        ("sky_zenith_col_b", 0.5),
        ("sky_zenith_col_g", 0.2),
        ("sky_zenith_col_inten", 1.0),
        ("sky_zenith_transition_position", 0.8),
        ("sky_zenith_blend_start", 0.0),
        ("sky_hdr", 2.0),
        ("sky_sun_col_r", 1.0),
        ("sky_sun_col_g", 1.0),
        ("sky_sun_col_b", 1.0),
        ("sky_sun_hdr", 4.0),
    ] {
        day.set(name, value);
    }
    day
}

#[test]
fn the_pass_is_picked_by_what_is_up_as_the_game_picks_it() {
    let day = day();
    let sky = |sun: Vec3, moon: Vec3| Sky::new(&day, sun, Vec3::ZERO).placed(sun, moon);
    let up = Vec3::new(0.0, 1.0, 0.5);
    let down = -up;
    // The sun is the 8, the moon the 4 and the stars the 1, and the stars wait for a map of them
    assert_eq!(sky(up, down).variant(false, false), 8);
    assert_eq!(sky(up, down).variant(true, false), 8 | 1);
    assert_eq!(sky(down, up).variant(false, false), 4);
    assert_eq!(sky(down, up).variant(true, false), 4 | 1);
    assert_eq!(sky(down, down).variant(false, false), 0);
    // The clouds are the 2, and wait for the noise they are cut from
    assert_eq!(sky(up, down).variant(true, true), 8 | 2 | 1);
    assert_eq!(sky(down, down).variant(false, true), 2);
    assert_eq!(sky(down, down).variant(false, false), 0);
    // A moon of no intensity is not up, and a sun of no intensity either
    let mut dark = day.clone();
    dark.set("sky_moon_iten", 0.0);
    dark.set("sky_sun_hdr", 0.0);
    let dim = Sky::new(&dark, up, Vec3::ZERO).placed(up, up);
    assert_eq!(dim.variant(false, false), 0);
}
