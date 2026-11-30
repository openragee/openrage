use super::*;

fn time() -> String {
    let samples: String = (0..13)
        .map(|k| format!(r#"<sample name="s{k}" hour="{k}" interpolation_type="EASE_LINEAR_IN"/>"#))
        .collect();
    format!(r#"<?xml version="1.0"?><time_data mode="dynamic">{samples}</time_data>"#)
}

/// A cycle whose sun fades with the sample: sample 6 is the top of the round, 4 the rise, 0 the middle of the night.
fn cycle(name: &str, mult: f32) -> String {
    let all = |value: f32| vec![value.to_string(); 13].join(" ");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<timecycle_keyframe_data version="2.000000">
  <High_Level_Vars><cloud_cover> 0.25</cloud_cover></High_Level_Vars>
  <cycle name="{name}" regions="2">
    <region name="GLOBAL">
      <light_dir_mult> {mult} </light_dir_mult>
      <sky_scattering_sun_intensity_multiplier> 0 0 0 0 1 1 1 1 1 1 0 0 0</sky_scattering_sun_intensity_multiplier>
      <sky_scattering_sun_illuminance> {sun} </sky_scattering_sun_illuminance>
      <sky_scattering_moon_illuminance> {moon} </sky_scattering_moon_illuminance>
      <postfx_exposure_min> {least} </postfx_exposure_min>
      <postfx_exposure_max> {most} </postfx_exposure_max>
      <far_clip> 100 100 100 100 100 100 300 100 100 100 100 100 100</far_clip>
    </region>
    <region name="URBAN"><light_dir_mult> 9 9 9 9 9 9 9 9 9 9 9 9 9</light_dir_mult></region>
  </cycle>
</timecycle_keyframe_data>"#,
        mult = all(mult),
        sun = all(100_000.0),
        moon = all(0.5),
        least = all(-12.0),
        most = all(16.0),
    )
}

const WEATHER: &str = r#"<CContentsOfWeatherXmlFile>
  <WeatherTypeDatas>
    <Item><Name>WET</Name><Rain value="1.000000" /><TimeCycleName>Rainy</TimeCycleName></Item>
    <Item><Name>CLEAR</Name><TimeCycleName>ClearSky</TimeCycleName></Item>
  </WeatherTypeDatas>
  <WeatherTypes>
    <Item><Name>AM_Wet</Name><DataName>WET</DataName><ModAtmosphere>m</ModAtmosphere></Item>
    <Item><Name>AM_Sunny</Name><DataName>CLEAR</DataName></Item>
  </WeatherTypes>
  <WeatherTypeIndirectionList><Item><From>SUNNY</From><To>AM_Sunny</To></Item></WeatherTypeIndirectionList>
</CContentsOfWeatherXmlFile>"#;

const SETTINGS: &str = "# Visual Configuration Table\nmisc.MoonDimMult\t0.3\nTonemapping.dark.filmic.W 11.2\nsky.latitude.YPosMin\t-100.0\nsky.latitude.YPosMax\t100.0\nsky.latitude.rangeMin\t20.0\nsky.latitude.rangeMax\t30.0\nmisc.Moon.RollOffset 90\nmisc.Sun.Roll 270\nExposure.curve.scale -1.0\nExposure.curve.verticalOffset 6.0\nAdaptation.step.size.mult 1.0\n";

fn tables() -> DayTables {
    let (time, dry, wet) = (time(), cycle("Sunny", 1.0), cycle("Rainy", 0.5));
    let clear = cycle("ClearSky", 0.25);
    let mods = r#"<timecycle_modifier_data><modifier name="m" userFlags="0"><far_clip>1 1</far_clip><fog_start>2 2</fog_start></modifier><modifier name="s" userFlags="0"><far_clip>3 3</far_clip></modifier></timecycle_modifier_data>"#;
    DayTables::of_texts([
        wet.as_str(),
        "<some_other_table/>",
        SETTINGS,
        time.as_str(),
        "plain text of another kind",
        WEATHER,
        dry.as_str(),
        clear.as_str(),
        mods,
    ])
}

#[test]
fn a_moment_blends_the_two_samples_the_sun_stands_between_and_exposes_its_light() {
    let tables = tables();
    // Solar noon by the summer clock, with no noon table to move it: the top of the round, the seventh sample almost whole.
    let noon = tables
        .moment(13.0, "Rainy", 0.0)
        .expect("a cycle of that name");
    assert!(
        (noon.frame_hours - 13.0).abs() < 0.05,
        "{}",
        noon.frame_hours
    );
    assert!((noon.own.get("far_clip").expect("stated") - 300.0).abs() < 2.0);
    assert_eq!(noon.keyframe.get("far_clip"), noon.own.get("far_clip"));
    assert!(noon.sun[2] > 0.9 && noon.sun[1] < 0.0, "{:?}", noon.sun);
    assert!(
        (noon.table.sun_roll - (std::f32::consts::FRAC_PI_2 + 25f32.to_radians())).abs() < 1e-6
    );
    assert!((noon.table.moon_roll - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    assert_eq!((noon.moon_dim, noon.wetness), (0.3, 0.0));
    // The frame's own exposure is held at nought: the light it takes is exposed already.
    assert_eq!(noon.keyframe.get("postfx_exposure_max"), Some(0.0));
    assert_eq!(
        noon.light_scale,
        noon.stops.exp2() * or_io::gta6::timecycle::FRAME_DIFFUSE
    );

    // The middle of the night: the moon lights, and the frame is exposed far brighter.
    let night = tables
        .moment(1.45, "Rainy", 0.0)
        .expect("a cycle of that name");
    assert!(night.sun[2] < -0.5, "{:?}", night.sun);
    assert!(night.moon[2] > 0.5, "{:?}", night.moon);
    assert!(
        !(1.0..23.0).contains(&night.frame_hours),
        "{}",
        night.frame_hours
    );
    assert!(
        noon.stops < night.stops - 5.0,
        "{} {}",
        noon.stops,
        night.stops
    );
    let moon = night.keyframe.get("light_dir_mult").expect("worked out");
    let sun = noon.keyframe.get("light_dir_mult").expect("worked out");
    assert!(moon > 0.0 && moon < sun, "{moon} {sun}");
}
