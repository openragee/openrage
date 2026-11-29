//! The sky of a GTA V day as the plain pass takes it: the colours the install's time cycle states
//! for the hour and the weather, and a plain sky by the height of the sun where it holds no cycle.
//!
//! ⚠ No arithmetic of the game's own sky is here: its clouds, its stars, its moon and the glow of
//! its sun are its programs'. A colour is the cycle's, squared and times its intensity, bent
//! under white; the horizon is the mean of the cycle's east and west.

use glam::Vec3;
use or_io::gta5::data::timecycle::{Keyframe, Timecycle};
use or_world::model::SkyFacts;

/// The hours the game's sun rises and sets at, which the samples of its cycles are made for.
const GAME_RISE: f32 = 6.0;
const GAME_SET: f32 = 20.0;
/// The hours the plain day's sun stands at the horizon.
const RISE: f32 = 6.0;
const SET: f32 = 18.0;
/// What a colour of the cycle is multiplied by before it is bent under white: its skies are stated for an exposure of the game's own.
const SKY_EXPOSURE: f32 = 0.18;
/// The disc's angular radius for the size the cycles state most, in radians, and that size.
// ⚠ Not measured against the game: the unit of the cycle's size is its programs'.
const DISC_RADIUS: f32 = 0.02;
const DISC_SIZE: f32 = 2.5;
/// The sine of the sun's height over which the lights of the night go from on to off about the horizon.
const DUSK: f32 = 0.083;

/// The hour of the game's day at which its sun stands as the plain day's does at `hour`.
pub(crate) fn cycle_hour(hour: f32) -> f32 {
    let hour = hour.rem_euclid(24.0);
    if (RISE..SET).contains(&hour) {
        return GAME_RISE + (hour - RISE) * (GAME_SET - GAME_RISE) / (SET - RISE);
    }
    let past = (hour - SET).rem_euclid(24.0);
    let night = 24.0 - (GAME_SET - GAME_RISE);
    (GAME_SET + past * night / (24.0 - (SET - RISE))).rem_euclid(24.0)
}

/// How far the lights of the night are on with the sun at `sun`: off with it well up, on with it well under the horizon.
pub(crate) fn night(sun: Vec3) -> f32 {
    (0.5 - sun.z / (2.0 * DUSK)).clamp(0.0, 1.0)
}

fn bent(colour: Vec3) -> [f32; 3] {
    colour
        .to_array()
        .map(|c| 1.0 - (-c.max(0.0) * SKY_EXPOSURE).exp())
}

/// The sky `frame` states, with the sun at `sun`.
pub(crate) fn of_cycle(frame: &Keyframe, sun: Vec3) -> SkyFacts {
    let get = |name: &str, default: f32| frame.get_or(name, default);
    let rgb = |stem: &str| {
        Vec3::new(
            get(&format!("{stem}_r"), 0.0),
            get(&format!("{stem}_g"), 0.0),
            get(&format!("{stem}_b"), 0.0),
        )
    };
    let linear = |stem: &str| {
        let colour = rgb(stem);
        colour * colour * get(&format!("{stem}_inten"), 1.0)
    };
    let hdr = get("sky_hdr", 1.0);
    let horizon = (linear("sky_azimuth_east_col") + linear("sky_azimuth_west_col")) * 0.5;
    let disc = rgb("sky_sun_disc_col");
    SkyFacts {
        zenith: bent(linear("sky_zenith_col") * hdr),
        horizon: bent(horizon * hdr),
        sun_disc: bent(disc * disc * get("sky_sun_hdr", 1.0)),
        sun_radius: DISC_RADIUS * get("sky_sun_disc_size", DISC_SIZE).max(0.0) / DISC_SIZE,
        night: night(sun),
    }
}

/// The sky of an install that holds no cycle, by the height of the sun at `sun` alone: blue by day, warm at the horizon about sunrise and sunset, near black by night.
pub(crate) fn plain(sun: Vec3) -> SkyFacts {
    let night = night(sun);
    let day = 1.0 - night;
    // How near the horizon the sun stands, 1 at it and gone a sixth of a right angle either side.
    let low = (1.0 - sun.z.abs() / 0.26).clamp(0.0, 1.0);
    let mix = |by_night: [f32; 3], by_day: [f32; 3]| {
        std::array::from_fn(|c| by_night[c] + (by_day[c] - by_night[c]) * day)
    };
    let zenith: [f32; 3] = mix([0.004, 0.006, 0.016], [0.10, 0.24, 0.58]);
    let horizon: [f32; 3] = mix([0.012, 0.016, 0.03], [0.50, 0.66, 0.84]);
    let warm = [0.55, 0.22, 0.04];
    SkyFacts {
        zenith,
        horizon: std::array::from_fn(|c| horizon[c] * (1.0 - 0.6 * low) + warm[c] * low * 0.6),
        sun_disc: [1.0, 0.95 - 0.35 * low, 0.85 - 0.6 * low],
        sun_radius: DISC_RADIUS,
        night,
    }
}

/// The sky at `hour` under the weather named `weather`: the cycle's where `cycles` holds that weather's, the plain one where it does not.
pub(crate) fn at(cycles: &Timecycle, weather: Option<&str>, hour: f32, sun: Vec3) -> SkyFacts {
    let frame = weather
        .and_then(|name| cycles.keyframe(cycle_hour(hour), name, name, 0.0, 0.0))
        .filter(|frame| frame.get("sky_zenith_col_r").is_some());
    match frame {
        Some(frame) => of_cycle(&frame, sun),
        None => plain(sun),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::sun_at;

    fn luminance(colour: [f32; 3]) -> f32 {
        0.2126 * colour[0] + 0.7152 * colour[1] + 0.0722 * colour[2]
    }

    #[test]
    fn the_plain_sky_differs_from_horizon_to_zenith_and_follows_the_hour() {
        let at = |hour: f32| plain(sun_at(hour));
        let (noon, dusk, midnight) = (at(12.0), at(18.0), at(0.0));
        for sky in [noon, dusk, midnight] {
            assert_ne!(sky.zenith, sky.horizon);
            assert!(luminance(sky.horizon) > luminance(sky.zenith), "{sky:?}");
        }
        assert!(luminance(noon.zenith) > 10.0 * luminance(midnight.zenith));
        assert!(luminance(noon.horizon) > luminance(dusk.horizon));
        assert!(luminance(dusk.horizon) > luminance(midnight.horizon));
        // At dusk the horizon is warm where at noon it is blue.
        assert!(dusk.horizon[0] > dusk.horizon[2] && noon.horizon[2] > noon.horizon[0]);
        assert_eq!((noon.night, midnight.night), (0.0, 1.0));
        assert!((dusk.night - 0.5).abs() < 1e-3);
        // The lights of the night come on over a sun from `DUSK` above the horizon to as far under it.
        let lit = |up: f32| night(Vec3::new(0.0, 0.0, up));
        assert_eq!((lit(DUSK), lit(-DUSK)), (0.0, 1.0));
        assert!((lit(DUSK / 2.0) - 0.25).abs() < 1e-6 && (lit(-DUSK / 2.0) - 0.75).abs() < 1e-6);
    }

    #[test]
    fn the_cycle_is_read_at_the_hour_of_the_games_day_its_sun_stands_alike_at() {
        for (plain, game) in [
            (6.0, 6.0),
            (12.0, 13.0),
            (18.0, 20.0),
            (0.0, 1.0),
            (24.0, 1.0),
        ] {
            assert!((cycle_hour(plain) - game).abs() < 1e-4, "{plain} h");
        }
        assert!((cycle_hour(5.999) - 5.999).abs() < 1e-2);
    }

    const TIME: &str =
        r#"<time_data><sample name="a" hour="0"/><sample name="b" hour="13"/></time_data>"#;
    const CYCLE: &str = r#"<timecycle_keyframe_data><cycle name="CLEAR" regions="1"><region name="GLOBAL">
        <sky_zenith_col_r> 0 0.2 </sky_zenith_col_r><sky_zenith_col_g> 0 0.4 </sky_zenith_col_g>
        <sky_zenith_col_b> 0.2 1 </sky_zenith_col_b><sky_zenith_col_inten> 1 1 </sky_zenith_col_inten>
        <sky_azimuth_east_col_r> 0.1 1 </sky_azimuth_east_col_r><sky_azimuth_east_col_g> 0.1 1 </sky_azimuth_east_col_g>
        <sky_azimuth_east_col_b> 0.3 1 </sky_azimuth_east_col_b><sky_azimuth_east_col_inten> 1 1 </sky_azimuth_east_col_inten>
        <sky_azimuth_west_col_r> 0.1 0 </sky_azimuth_west_col_r><sky_azimuth_west_col_g> 0.1 0 </sky_azimuth_west_col_g>
        <sky_azimuth_west_col_b> 0.3 1 </sky_azimuth_west_col_b><sky_azimuth_west_col_inten> 1 1 </sky_azimuth_west_col_inten>
        <sky_hdr> 1 4 </sky_hdr><sky_sun_disc_col_r> 1 1 </sky_sun_disc_col_r><sky_sun_disc_size> 2.5 5 </sky_sun_disc_size>
        </region></cycle></timecycle_keyframe_data>"#;

    #[test]
    fn the_sky_is_the_cycles_of_the_weather_at_the_hour_and_the_plain_one_where_none_is_read() {
        let mut cycles = Timecycle::new(TIME);
        cycles.add_cycles(CYCLE);
        let noon = at(&cycles, Some("CLEAR"), 12.0, sun_at(12.0));
        // The sample at 13 h of the game's day: blue squared times the sky's strength, bent under white.
        let bent = |c: f32| 1.0 - (-c * SKY_EXPOSURE).exp();
        let close = |held: [f32; 3], stated: [f32; 3]| {
            (held.iter().zip(stated)).all(|(held, stated)| (held - stated).abs() < 1e-5)
        };
        let zenith = [bent(0.04 * 4.0), bent(0.16 * 4.0), bent(4.0)];
        assert!(close(noon.zenith, zenith), "{:?}", noon.zenith);
        let horizon = [bent(2.0), bent(2.0), bent(4.0)];
        assert!(close(noon.horizon, horizon), "{:?}", noon.horizon);
        assert!((noon.sun_radius - 2.0 * DISC_RADIUS).abs() < 1e-6);
        assert!(
            close(noon.sun_disc, [bent(1.0), 0.0, 0.0]),
            "{:?}",
            noon.sun_disc
        );
        let midnight = at(&cycles, Some("CLEAR"), 23.0, sun_at(23.0));
        assert!(midnight.zenith[2] < noon.zenith[2] && midnight.zenith[0] < 0.01);
        // A weather the install holds no cycle of, and an install with none, take the plain sky.
        assert_eq!(
            at(&cycles, Some("RAIN"), 12.0, sun_at(12.0)),
            plain(sun_at(12.0))
        );
        assert_eq!(
            at(&Timecycle::default(), Some("CLEAR"), 12.0, sun_at(12.0)),
            plain(sun_at(12.0))
        );
        assert_eq!(at(&cycles, None, 12.0, sun_at(12.0)), plain(sun_at(12.0)));
        // A cycle that states no colour of a sky is no black sky.
        cycles.add_cycles(
            r#"<timecycle_keyframe_data><cycle name="FOGGY" regions="1"><region name="GLOBAL">
            <fog_start> 1 1 </fog_start></region></cycle></timecycle_keyframe_data>"#,
        );
        assert_eq!(
            at(&cycles, Some("FOGGY"), 12.0, sun_at(12.0)),
            plain(sun_at(12.0))
        );
    }
}
