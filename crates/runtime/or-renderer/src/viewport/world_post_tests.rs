//! The post chain of a world in the frame of the game's programs: the exposure measured from the lit frame by the game's own passes, and the frame mapped to the screen by the game's composite pass.

use std::sync::Arc;

use super::tests::bytes_test_device;
use super::world_fed_tests::{flat, prepared, shown, world_of_each, Stated};
use super::*;
use crate::game_shaders::lighting::Day;
use crate::game_shaders::mesh::Coverage;
use crate::game_shaders::meter;

/// The stops the frame's meter keeps.
fn kept_stops(device: &wgpu::Device, queue: &wgpu::Queue, renderer: &ViewportRenderer) -> f32 {
    let frame = renderer
        .deferred
        .frame
        .as_ref()
        .expect("the frame's passes");
    let kept = frame.passes.measured_exposure().expect("the pack meters");
    let read = crate::game_shaders::frame::read_back;
    let texel = read(device, queue, kept, meter::EXPOSURE_FORMAT, 1).bytes;
    or_io::half::half_to_f32(u16::from_le_bytes([texel[2], texel[3]]))
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_world_under_a_day_is_exposed_by_what_its_lit_frame_measures_and_a_world_under_none_is_not() {
    const WHAT: &str = "a_world_under_a_day_is_exposed_by_what_its_lit_frame_measures";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    let camera = OrbitCamera {
        pitch: std::f32::consts::FRAC_PI_2 - 0.2,
        distance: 3.0,
        ..OrbitCamera::default()
    };
    let on = (&device, &queue);
    // A wall that fills the picture, as pale or as dark as its map.
    let wall = |shade: u8| -> Stated {
        let maps = vec![("DiffuseSampler", flat([shade; 3], 255))];
        ("default", Coverage::Opaque, maps, Vec::new())
    };
    let bucket = or_world_gta5::profile::bucket::OPAQUE;
    let stands = Mat4::from_scale(Vec3::splat(4.0));
    // The passes a frame ran to measure itself, the stops it kept, and the middle of the picture.
    let frame_of = |shade: u8, day: bool| {
        let stated = wall(shade);
        let mut renderer = world_of_each(on, &pack, &[(&stated, bucket, stands)], &camera);
        renderer.set_shadows(false);
        if day {
            renderer.set_day(Some(Day {
                hours: 12.0,
                ..Day::default()
            }));
            renderer.prepare_game_frame(&device, &queue);
            prepared(&device, &queue, &mut renderer, &camera);
        }
        let (pixels, record) =
            crate::recorder::recording(|| shown(&device, &queue, &renderer, &camera));
        let metered = record
            .passes
            .iter()
            .filter(|pass| pass.label == meter::PASS);
        let by_the_post_effect = metered.clone().all(|pass| {
            (pass.draws.iter()).all(|draw| draw.effect == "postfx" && draw.technique == "PostFx")
        });
        assert!(
            by_the_post_effect,
            "each is a pass of the game's post effect"
        );
        let middle = 4 * (64 * 128 + 64);
        let stops = kept_stops(&device, &queue, &renderer);
        (metered.count(), stops, pixels[middle + 1])
    };
    let (passes, pale_stops, pale) = frame_of(230, true);
    // A copy at half the size, the brightest of four, the means down the chain the game holds for the height, and the exposure.
    assert_eq!(passes, 2 + meter::chain(128).len() + 1);
    let (_, dark_stops, dark) = frame_of(12, true);
    assert!(
        dark_stops > pale_stops + 0.5,
        "a dark wall is exposed for longer: {dark_stops} against {pale_stops}"
    );
    // The exposure brings the two walls nearer on the screen than their maps are: nineteen times apart in the light they turn back.
    assert!(pale > dark, "{pale} against {dark}");
    assert!(
        f32::from(pale) < 8.0 * f32::from(dark.max(1)),
        "{pale} against {dark}"
    );
    // A world under no day keeps the exposure worked out for its light: nothing is measured.
    let (passes, ..) = frame_of(230, false);
    assert_eq!(passes, 0);
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_world_under_a_day_is_mapped_by_the_composite_pass_which_darkens_its_corners_as_the_day_states()
{
    const WHAT: &str = "a_world_under_a_day_is_mapped_by_the_composite_pass";
    let Some((device, queue)) = bytes_test_device(WHAT) else {
        return;
    };
    let Some(pack) = crate::game_shaders::test_pack::real_pack(WHAT) else {
        return;
    };
    let pack = Arc::new(pack);
    let camera = OrbitCamera {
        pitch: std::f32::consts::FRAC_PI_2 - 0.2,
        distance: 3.0,
        ..OrbitCamera::default()
    };
    let on = (&device, &queue);
    let wall: Stated = (
        "default",
        Coverage::Opaque,
        vec![("DiffuseSampler", flat([200; 3], 255))],
        Vec::new(),
    );
    let bucket = or_world_gta5::profile::bucket::OPAQUE;
    let stands = Mat4::from_scale(Vec3::splat(6.0));
    // How bright the picture is near a corner and at its middle, under a day that darkens the corners as much as `intensity` says.
    let shown_under = |intensity: f32| {
        let mut renderer = world_of_each(on, &pack, &[(&wall, bucket, stands)], &camera);
        renderer.set_shadows(false);
        let mut day = Day {
            hours: 12.0,
            ..Day::default()
        };
        for (name, value) in [
            ("postfx_vignetting_intensity", intensity),
            ("postfx_vignetting_radius", 4.0),
            ("postfx_vignetting_contrast", 0.0),
        ] {
            day.keyframe.set(name, value);
        }
        renderer.set_day(Some(day));
        renderer.set_sky_background(true);
        renderer.prepare_game_frame(&device, &queue);
        prepared(&device, &queue, &mut renderer, &camera);
        let frame = renderer
            .deferred
            .frame
            .as_ref()
            .expect("the frame's passes");
        assert!(frame.passes.composites(), "the pack has the composite pass");
        let pixels = shown(&device, &queue, &renderer, &camera);
        let green = |x: usize, y: usize| f32::from(pixels[4 * (y * 128 + x) + 1]);
        (green(6, 6), green(64, 64))
    };
    // A day that states no vignette leaves the wall as bright at a corner as at the middle.
    let (corner, middle) = shown_under(0.0);
    assert!(middle > 40.0, "the wall is lit: {middle}");
    assert!((corner - middle).abs() < 0.12 * middle, "{corner} {middle}");
    // One that states it whole takes a corner towards its colour, black, and leaves the middle.
    let (dark_corner, same_middle) = shown_under(1.0);
    assert!(
        dark_corner < 0.6 * corner,
        "the corner is darkened: {dark_corner} against {corner}"
    );
    assert!(
        (same_middle - middle).abs() < 0.12 * middle,
        "{same_middle} {middle}"
    );
}
