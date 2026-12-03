use super::*;

#[test]
fn the_world_view_and_projection_compose_in_that_order() {
    let scene = EngineConstants {
        world: Mat4::from_scale(Vec3::splat(2.0)),
        view: Mat4::from_translation(Vec3::new(0.0, 0.0, -5.0)),
        projection: Mat4::IDENTITY,
        ..EngineConstants::default()
    };
    let values = scene.values();
    // Scaled first, then moved: a point at one lands at two, then at minus three
    let point = scene.view * scene.world * glam::Vec4::new(0.0, 0.0, 1.0, 1.0);
    assert_eq!(point.z, -3.0);
    assert_eq!(values["gWorldViewProj"], columns(scene.view * scene.world));
    assert_ne!(
        values["gWorldViewProj"],
        columns(scene.world * scene.view),
        "the order matters"
    );
}

#[test]
fn how_near_and_how_far_a_projection_sees_is_read_back_from_it_whichever_way_it_maps_depth() {
    let standard = Mat4::perspective_rh(1.0, 1.0, 0.1, 250.0);
    let (near, far) = near_far(&standard);
    assert!(
        (near - 0.1).abs() < 1e-4 && (far - 250.0).abs() < 0.05,
        "{near} {far}"
    );
    // The projection the viewport draws with: a nearer surface has the greater depth
    let (n, f) = (0.25_f32, 80.0_f32);
    let reversed = Mat4::from_cols(
        glam::Vec4::new(1.0, 0.0, 0.0, 0.0),
        glam::Vec4::new(0.0, 1.0, 0.0, 0.0),
        glam::Vec4::new(0.0, 0.0, n / (f - n), -1.0),
        glam::Vec4::new(0.0, 0.0, n * f / (f - n), 0.0),
    );
    let (near, far) = near_far(&reversed);
    assert!(
        (near - n).abs() < 1e-4 && (far - f).abs() < 0.01,
        "{near} {far}"
    );
}

#[test]
fn a_cut_out_surface_is_discarded_below_the_engines_alpha_references() {
    let values = EngineConstants::default().values();
    assert_eq!(values["gAlphaRefVec0"][0], 90.0 / 255.0);
    assert_eq!(values["gAlphaRefVec0"][1], 128.0 / 255.0);
    assert_eq!(values["gAlphaRefVec1"][3], 32.0 / 255.0);
}

// ⚠ This holds the code to the feed notes, not to the game: the numbers are worked out here from the notes' rule.
#[test]
fn a_frame_fed_the_clock_states_the_timer_and_the_suns_rows_and_a_drawable_alone_keeps_its_own() {
    use crate::game_shaders::deferred::{lighting_values, Screen};
    let screen = Screen {
        width: 64,
        height: 64,
        near: 0.1,
        far: 100.0,
        reflection_levels: 1,
    };
    let row = |engine: &EngineConstants, at: usize| -> Vec<f32> {
        lighting_values(engine, &screen)["deferredLightParams"][4 * at..4 * at + 4].to_vec()
    };
    // Ninety seconds into the game's clock.
    let fed = EngineConstants {
        seconds: Some(90.0),
        ..EngineConstants::default()
    };
    // The timer is a turn a second, in radians; the rest of its register is the frame's as it was.
    let scalars = &fed.values()["globalScalars2"];
    assert_eq!(scalars[0], (std::f64::consts::TAU * 90.0) as f32);
    assert_eq!(
        scalars[1..],
        EngineConstants::default().values()["globalScalars2"][1..]
    );
    // The sun is the light of the kind the game numbers eight, with no radius; it has no cone; and the water's shimmer has moved a fortieth of the seconds.
    assert_eq!(row(&fed, 4), [8.0, 0.0, 0.0, 0.0]);
    assert_eq!(row(&fed, 5), [0.0, 0.0, 1.0, 0.0]);
    assert_eq!(row(&fed, 7), [0.0, 0.0, 0.0, 90.0 / 40.0]);
    // The way the light travels and its colour are where they were.
    let alone = EngineConstants::default();
    assert_eq!(
        (row(&fed, 1), row(&fed, 3)),
        (row(&alone, 1), row(&alone, 3))
    );
    // A drawable alone is fed no clock: its timer stands at one and the rows at nought, as they did.
    assert_eq!(alone.values()["globalScalars2"][0], 1.0);
    for at in [4, 5, 7] {
        assert_eq!(row(&alone, at), [0.0; 4], "{at}");
    }
}
