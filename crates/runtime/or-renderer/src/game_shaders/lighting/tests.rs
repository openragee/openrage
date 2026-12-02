use super::*;

fn table() -> TimeTable {
    TimeTable {
        sun_roll: 122f32.to_radians(),
        moon_roll: -122f32.to_radians(),
        moon_wobble_frequency: 2.0,
        moon_wobble_amplitude: 0.2,
        moon_wobble_offset: 0.375,
        ..TimeTable::default()
    }
}

fn keyframe() -> Keyframe {
    let mut k = Keyframe::default();
    for (name, value) in [
        ("light_dir_col_r", 1.0),
        ("light_dir_col_g", 0.5),
        ("light_dir_col_b", 0.25),
        ("light_dir_mult", 64.0),
        ("light_natural_amb_down_col_r", 0.1),
        ("light_natural_amb_down_col_g", 0.2),
        ("light_natural_amb_down_col_b", 0.4),
        ("light_natural_amb_down_intensity", 5.0),
        ("light_natural_amb_up_col_r", 0.5),
        ("light_natural_amb_up_col_g", 0.5),
        ("light_natural_amb_up_col_b", 0.5),
        ("light_natural_amb_up_intensity", 2.0),
        ("light_natural_amb_up_intensity_mult", 3.0),
        ("light_amb_down_wrap", 0.25),
        ("light_directional_amb_col_r", 1.0),
        ("light_directional_amb_col_g", 1.0),
        ("light_directional_amb_col_b", 1.0),
        ("light_directional_amb_intensity", 2.0),
        ("light_directional_amb_intensity_mult", 1.5),
        ("light_ambient_bake_ramp", 0.75),
        ("light_directional_amb_bounce_enabled", 1.0),
        ("reflection_tweak_directional", 0.9),
        ("fog_start", 100.0),
        ("far_clip", 1000.0),
        ("fog_density", 10.0),
        ("fog_falloff", 0.0),
        ("fog_hdr", 2.0),
        ("fog_col_r", 0.5),
        ("fog_col_g", 0.25),
        ("fog_col_b", 0.125),
    ] {
        k.set(name, value);
    }
    k
}

fn view() -> View {
    View {
        camera_height: 0.0,
        projection: Mat4::perspective_rh(60f32.to_radians(), 1.0, 0.1, 1000.0),
        near: 0.1,
    }
}

fn at(hours: f32, k: &Keyframe, table: &TimeTable) -> Lighting {
    let moment = Moment {
        keyframe: k,
        table,
        hours,
        cycle_time: 13.0,
        moon_dim: 0.3,
        wetness: 0.0,
        night_emissive: 0.0,
        bake: DynamicBake::default(),
    };
    Lighting::at(&moment, &view())
}

// ⚠ This holds the code to the feed notes, not to the game.
#[test]
fn the_ambient_a_baked_surface_keeps_is_between_the_ends_the_visual_settings_state() {
    // An install that states its own ends, by the names the game reads them under.
    let stated = |name: &str, default: f32| match name {
        "dynamic.bake.start.min" => 0.6,
        "dynamic.bake.start.max" => 1.8,
        "dynamic.bake.end.min" => 0.2,
        "dynamic.bake.end.max" => 1.0,
        _ => default,
    };
    let bake = DynamicBake::from_visual(&stated);
    assert_eq!((bake.start, bake.end), ((0.6, 1.8), (0.2, 1.0)));
    // The cycle's tweak runs from 2, the start, to -2, the end: the least a surface keeps, and how far it rises above it.
    let near = |got: (f32, f32), wanted: (f32, f32)| {
        (got.0 - wanted.0).abs() < 1e-6 && (got.1 - wanted.1).abs() < 1e-6
    };
    assert!(near(bake.at(2.0), (0.6, 1.8 - 0.6)), "{:?}", bake.at(2.0));
    assert!(near(bake.at(-2.0), (0.2, 1.0 - 0.2)), "{:?}", bake.at(-2.0));
    let (least, range) = bake.at(0.0);
    assert!((least - (0.6 + 0.2) / 2.0).abs() < 1e-6);
    assert!((range - ((1.8 + 1.0) / 2.0 - least)).abs() < 1e-6);
    // An install that states none has the game's own, and a tweak past either end is held to it.
    let none = DynamicBake::from_visual(&|_, default| default);
    assert_eq!(none, DynamicBake::default());
    assert_eq!(none.at(9.0), none.at(2.0));
    // The register a moment writes holds them before the wetness.
    let (k, table) = (Keyframe::default(), TimeTable::default());
    let moment = Moment {
        keyframe: &k,
        table: &table,
        hours: 12.0,
        cycle_time: 13.0,
        moon_dim: 0.3,
        wetness: 0.25,
        night_emissive: 0.0,
        bake,
    };
    let lit = Lighting::at(&moment, &view());
    let (least, range) = bake.at(0.0);
    assert_eq!(lit.dynamic_bakes.to_array(), [least, range, 0.25, 0.0]);
}

#[test]
fn the_sun_at_noon_lights_from_above_and_the_light_travels_down_away_from_it() {
    let (k, t) = (keyframe(), table());
    let light = at(12.0, &k, &t);
    let travel = light.directional_light.truncate();
    assert!((travel.length() - 1.0).abs() < 1e-5);
    // The source is never lower than the clamp, so the light never travels flatter than it
    assert!(travel.z <= -LOWEST_SOURCE + 1e-5, "{travel}");
    assert_eq!(light.directional_light.w, 0.9);
}

#[test]
fn every_variable_it_writes_is_a_whole_number_of_registers_under_the_name_the_buffer_has() {
    let (k, t) = (keyframe(), table());
    let values = at(12.0, &k, &t).values();
    let names: Vec<_> = values.iter().map(|(name, _)| *name).collect();
    for name in [
        "gDirectionalLight",
        "gDirectionalColour",
        "gLightNaturalAmbient0",
        "gLightNaturalAmbient1",
        "gLightArtificialIntAmbient0",
        "gLightArtificialExtAmbient1",
        "gDirectionalAmbientColour",
        "gDynamicBakesAndWetness",
        "globalFogParams",
        "globalFogColor",
        "globalFogColorE",
        "globalFogColorN",
        "globalFogColorMoon",
    ] {
        assert!(names.contains(&name), "{name}");
    }
    for (name, v) in values {
        assert_eq!(
            v.len(),
            if name == "globalFogParams" { 20 } else { 4 },
            "{name}"
        );
        assert!(v.iter().all(|x| x.is_finite()), "{name} {v:?}");
    }
}

#[test]
fn a_surface_that_bakes_its_own_shade_keeps_the_ambient_ramp_the_tweak_sets() {
    let table = table();
    let mut k = keyframe();
    // No tweak is the middle of the ramp
    assert_eq!(
        at(12.0, &k, &table).dynamic_bakes,
        Vec4::new(0.5, 1.0, 0.0, 0.0)
    );
    k.set("light_dynamic_bake_tweak", 2.0);
    let most = at(12.0, &k, &table).dynamic_bakes;
    k.set("light_dynamic_bake_tweak", -2.0);
    let least = at(12.0, &k, &table).dynamic_bakes;
    assert!(
        (most - Vec4::new(0.7, 1.0, 0.0, 0.0)).abs().max_element() < 1e-6,
        "{most}"
    );
    assert!(
        (least - Vec4::new(0.3, 1.0, 0.0, 0.0)).abs().max_element() < 1e-6,
        "{least}"
    );
}
