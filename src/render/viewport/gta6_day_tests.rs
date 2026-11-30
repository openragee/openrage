use super::*;

/// Thirteen samples, the last bent, and one cycle whose rows are `rows` beside a sun of a
/// thousand lux and a moon of two.
fn data(cycle: &str, rows: &str) -> TimecycleData {
    let samples: String = (0..13)
        .map(|hour| match hour {
            12 => format!(r#"<sample hour="{hour}" interpolation_type="EASE_QUARTIC_INOUT"/>"#),
            _ => format!(r#"<sample hour="{hour}"/>"#),
        })
        .collect();
    let thirteen = |value: &str| vec![value; 13].join(" ");
    let cycle = format!(
        r#"<timecycle_keyframe_data><High_Level_Vars><cloud_cover> 0.25</cloud_cover></High_Level_Vars>
        <cycle name="{cycle}" regions="1"><region name="GLOBAL">
        <sky_scattering_sun_illuminance> {}</sky_scattering_sun_illuminance>
        <sky_scattering_moon_illuminance> {}</sky_scattering_moon_illuminance>
        {rows}</region></cycle></timecycle_keyframe_data>"#,
        thirteen("1000"),
        thirteen("2"),
    );
    or_title::timecycle_of_documents([
        format!("<time_data>{samples}</time_data>").as_str(),
        cycle.as_str(),
        TUNED,
    ])
}

/// An install's tuning values: the curve a metered frame is exposed by, two filmic curves and
/// how the sun gives way.
const TUNED: &str = "# Visual Configuration Table
Exposure.curve.scale -1.5
Exposure.curve.verticalOffset 7
Exposure.curve.blend.scale -2
Tonemapping.bright.filmic.A 0.25
Tonemapping.bright.filmic.exposure -5
Tonemapping.dark.filmic.A 0.5
Tonemapping.dark.filmic.exposure -2.5
misc.SunFade.ThresholdLength 10
";

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).length() <= 0.01 * b.length().max(1e-3)
}

#[test]
fn the_cycle_states_the_light_by_its_lux_its_tint_its_multipliers_and_the_air() {
    // Sample 6 is the top of the round and 0 the middle of the night.
    let rows = "<light_dir_col_g> 0.5 0.5 0.5 0.5 0.5 0.5 0.5 0.5 0.5 0.5 0.5 0.5 0.5</light_dir_col_g>
        <light_dir_mult> 3 1 1 1 1 1 2 2 1 1 1 1 3</light_dir_mult>
        <sky_scattering_sun_intensity_multiplier> 0 0 0 0 1 1 0.5 0.5 1 1 0 0 0</sky_scattering_sun_intensity_multiplier>
        <light_dir_moon_mult> 0.5 1 1 1 1 1 1 1 1 1 1 1 0.5</light_dir_moon_mult>
        <ambient_bounce_intensity> 2 2 2 2 2 2 2 2 2 2 2 2 2</ambient_bounce_intensity>";
    let ambient = "<ambient_sky_intensity> 1 1 1 1 1 1 0.5 0.5 1 1 1 1 1</ambient_sky_intensity>
        <ambient_sky_color_mult_r> 1 1 1 1 1 1 0.5 0.5 1 1 1 1 1</ambient_sky_color_mult_r>
        <sky_scattering_sky_col_r> 1 1 1 1 1 1 0.5 0.5 1 1 1 1 1</sky_scattering_sky_col_r>
        <indirect_light_sky_global_multiplier> 1 1 1 1 1 1 0.5 0.5 1 1 1 1 1</indirect_light_sky_global_multiplier>";
    let data = data("Rain", &format!("{rows}{ambient}"));
    let at = |hours: f32| sky(&data, hours, WeatherState::Rain).expect("lit by the cycle");
    let air = Air::of(&Keyframe::default());
    let noon_hours = SOLAR_NOON * 24.0;

    let noon = at(noon_hours);
    // A thousand lux, half of it, by the tint, through the air, with the air's own share of
    // a matte surface's light; and the cycle's multiplier of two twice, once on the tint and
    // once on the lux.
    let through = air.light_through(sun_towards(noon_hours)) / PI;
    let sun = Vec3::new(1.0, 0.5, 1.0) * 1000.0 * 0.5 * 2.0 * 2.0 * through;
    assert!(close(noon.sun, sun), "{:?} against {sun:?}", noon.sun);
    assert!(
        sun.x > sun.z && sun.x > 400.0,
        "the air takes the blue: {sun:?}"
    );
    assert!(close(noon.towards, sun_towards(noon_hours)));
    assert_eq!(noon.exposure, 1.0);

    // The sky is the air's under the sun's lux, by its own tint and the one row that
    // multiplies what the sky lights: without them it is twice what it is with them, and its
    // red four times. The rows named for the ambient light and its bounce change nothing.
    let bare = sky(&self::data("Rain", rows), noon_hours, WeatherState::Rain).expect("lit");
    let of_the_air = air.sky_on_the_ground(sun_towards(noon_hours)) * 500.0 / PI;
    assert!(
        close(bare.sky, of_the_air),
        "{:?} against {of_the_air:?}",
        bare.sky
    );
    assert!(
        close(noon.sky * Vec3::new(4.0, 2.0, 2.0), bare.sky),
        "{:?}",
        noon.sky
    );
    assert!(noon.sky.z > noon.sky.x, "blue: {:?}", noon.sky);
    // The clouds cover a quarter of the sky and their shadow shows whole: three quarters of
    // the light comes through, onto the model and onto the ground that lights it from below.
    assert_eq!(noon.scene.clouds, clouds_of(0.25, &Keyframe::default()));
    assert_eq!(noon.scene.clouds.open, 0.75);
    let ground = (noon.sky + noon.sun * 0.75 * noon.towards.z / PI) * GROUND;
    assert!(close(noon.ground, ground), "{:?}", noon.ground);
    // The light from all around is a probe's nine numbers of that sky and that ground: what
    // falls on a surface that faces up is the sky's, and on one that faces down the ground's,
    // as far as nine numbers hold a sky that is brighter towards the sun.
    use or_renderer::game_shaders::meshlets::falls_on;
    let nine = noon.scene.around.expect("gathered");
    let within = |a: Vec3, b: Vec3| (a - b).length() <= 0.12 * b.length();
    let (up, down) = (falls_on(&nine, Vec3::Z), falls_on(&nine, -Vec3::Z));
    assert!(within(up, noon.sky * PI), "{up:?} {:?}", noon.sky * PI);
    assert!(
        within(down, noon.ground * PI),
        "{down:?} {:?}",
        noon.ground * PI
    );
    // And the sky itself along each way, for a meter that takes the whole frame: brighter by
    // day than by night, by the sky's own tint and not by the rows that multiply what the sky
    // lights; and nothing asks for that meter unasked.
    let (by_day, by_night) = (
        noon.scene.dome.expect("gathered").0,
        at(noon_hours + 12.0).scene.dome.expect("gathered").0,
    );
    assert!(by_day.iter().all(|way| *way > 0.0));
    assert!(
        by_day[0] > 50.0 * by_night[0],
        "{} {}",
        by_day[0],
        by_night[0]
    );
    let untinted = bare.scene.dome.expect("gathered").0[0];
    assert!(
        untinted > by_day[0] && untinted < 1.2 * by_day[0],
        "{untinted} {}",
        by_day[0]
    );
    assert!(!noon.tone.expect("stated").whole_frame);
    // A shadow that shows by half hides half as much, and the rows of the light under it are
    // the cycle's.
    let mut stated = Keyframe::default();
    stated.set("local_atmosphere_cloud_shadow_alpha", 0.5);
    stated.set("direct_light_roughness_mod_cloud_shadow", 0.3);
    stated.set("direct_light_haze_blend_scale", 0.2);
    stated.set("direct_light_haze_intensity", 4.0);
    let under = clouds_of(0.8, &stated);
    assert_eq!(
        (
            under.open,
            under.roughness_mod,
            under.haze_blend,
            under.haze
        ),
        (0.6, 0.3, 0.2, 4.0)
    );
    assert_eq!(clouds_of(0.0, &stated).open, 1.0);

    let night = at(noon_hours + 12.0);
    // Two lux of moon, three times, halved by the moon's own multiplier, and that strength of
    // one and a half again.
    let through = air.light_through(moon_towards(noon_hours + 12.0)) / PI;
    let moon = Vec3::new(1.0, 0.5, 1.0) * 2.0 * 1.5 * 1.5 * through;
    assert!(close(night.sun, moon), "{:?} against {moon:?}", night.sun);
    assert!(close(night.towards, moon_towards(noon_hours + 12.0)));
    assert!(night.sky.y < noon.sky.y * 0.02, "{:?}", night.sky);

    // A sun at the horizon lights from no lower than the floor of the light's way.
    let low = at(SUNSET * 24.0).towards;
    assert!(
        (low.z - LIGHT_FLOOR).abs() < 0.02 && low.x < -0.9,
        "{low:?}"
    );
}
