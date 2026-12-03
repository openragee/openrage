//! A world's sea and the fog over its depth, drawn by the game's own programs in their place in the frame.

use std::sync::Arc;

use or_io::gta5::data::water::{CWaterData, CWaterQuad};
use or_io::gta5::data::watertune::CMainWaterTune;
use or_world_gta5::sea;

use super::tests::bytes_test_device;
use super::*;
use crate::game_shaders::depth_fog;
use crate::game_shaders::lighting::Day;
use crate::game_shaders::mesh::Image;
use crate::game_shaders::pack::GamePack;
use crate::game_shaders::test_pack::real_pack;
use crate::game_shaders::water::WaterTextures;
use crate::world::WorldSea;

const SIDE: u32 = 128;

fn map(shade: u8) -> Option<Image> {
    Some(Image {
        width: 2,
        height: 2,
        rgba: [shade, 255 - shade, 128, 255].repeat(4),
        srgb: false,
    })
}

/// Three quads of water: one under the camera, one behind it, and one further than the camera sees; and one the file hides.
fn given() -> Arc<WorldSea> {
    let quad = |min_x: i16, min_y: i16| {
        let mut quad = CWaterQuad::default();
        (quad.min_x, quad.max_x) = (min_x, min_x + 40);
        (quad.min_y, quad.max_y) = (min_y, min_y + 40);
        [quad.a1, quad.a2, quad.a3, quad.a4] = [128; 4];
        quad
    };
    let mut hidden = quad(-20, -20);
    hidden.is_invisible = true;
    let mut file = CWaterData::default();
    file.water_quads = vec![quad(-20, -20), quad(-20, 300), quad(3000, -20), hidden];
    let tune = CMainWaterTune {
        water_color: [20, 60, 80, 26],
        ripple_scale: 0.04,
        specular_falloff: 1000.0,
        fog_min: [-4000.0, -4000.0],
        fog_max: [4000.0, 4000.0],
        ..CMainWaterTune::default()
    };
    Arc::new(WorldSea {
        sea: sea::sea_of(&file, &tune),
        tune,
        weather: Default::default(),
    })
}

/// A camera a little above the first quad, looking down and along it towards the horizon.
fn camera() -> OrbitCamera {
    OrbitCamera {
        yaw: 0.0,
        pitch: 0.35,
        distance: 30.0,
        target: Vec3::ZERO,
        far: 800.0,
        ..OrbitCamera::default()
    }
}

/// A viewport whose Shaded frame is a world of no entity under a day, with `sea` as its sea, once the water's pipeline has come.
fn world(
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    pack: &Arc<GamePack>,
    sea: Option<Arc<WorldSea>>,
) -> ViewportRenderer {
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut renderer = ViewportRenderer::new(device, queue, format, SIDE, SIDE);
    renderer
        .prepare_deferred(device, queue, pack, &[])
        .expect("the deferred passes prepare");
    renderer.set_world_pack(device, Some(Arc::clone(pack)));
    renderer.set_water_textures(WaterTextures {
        bump: map(128),
        bump2: map(128),
        foam: map(10),
        fog: map(40),
        noise: map(90),
    });
    renderer.set_day(Some(Day {
        hours: 12.0,
        ..Day::default()
    }));
    renderer.set_sky_background(true);
    // With what the clouds are cut from, so that the sky draws their noise into its map before its dome.
    renderer.set_sky_textures(crate::game_shaders::dome::SkyTextures {
        noise: map(70),
        detail: map(200),
        ..Default::default()
    });
    renderer.set_game_seconds(Some(3.0));
    renderer.set_world_sea(sea);
    let started = std::time::Instant::now();
    loop {
        renderer.prepare_game_frame(device, queue);
        renderer.prepare_world_fed(device, queue, &camera(), ShadingMode::Shaded);
        let building = renderer.world_sea_report().is_some_and(|report| {
            report.not_drawn.as_deref() == Some("its pipeline is being built")
        });
        if !building {
            break;
        }
        assert!(started.elapsed().as_secs() < 120, "the pipeline never came");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // Once more, so that the frame makes the depth the water reads.
    renderer.prepare_world_fed(device, queue, &camera(), ShadingMode::Shaded);
    renderer
}

fn frame(
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    renderer: &ViewportRenderer,
) -> (Vec<u8>, crate::recorder::FrameRecord) {
    let ((), record) = crate::recorder::recording(|| {
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.render(&mut encoder, queue, &camera(), ShadingMode::Shaded);
        queue.submit([encoder.finish()]);
    });
    let read = crate::game_shaders::frame::read_back;
    let texture = renderer.colour_texture();
    let pixels = read(device, queue, texture, renderer.colour_format, SIDE).bytes;
    (pixels, record)
}

#[test]
fn the_sea_of_a_world_is_drawn_by_the_water_effect_after_the_light_and_before_the_fog_and_the_sky()
{
    let test =
        "the_sea_of_a_world_is_drawn_by_the_water_effect_after_the_light_and_before_the_fog_and_the_sky";
    let Some(pack) = real_pack(test) else {
        return;
    };
    let Some((device, queue)) = bytes_test_device(test) else {
        return;
    };
    let pack = Arc::new(pack);
    let on = (&device, &queue);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let renderer = world(on, &pack, Some(given()));
    let report = renderer
        .world_sea_report()
        .expect("the world has a sea")
        .clone();
    assert_eq!(report.not_drawn, None, "{report:?}");
    // Of the four quads one is hidden by its file, one lies behind the camera and one past what it sees.
    assert_eq!((report.sheets, report.left_out.invisible), (3, 1));
    assert_eq!(
        (report.drawn, report.out_of_view, report.past_the_reach),
        (1, 1, 1),
        "{report:?}"
    );
    assert_eq!(report.draws, 1);
    let (with_sea, record) = frame(on, &renderer);
    let refused = pollster::block_on(validation.pop());
    assert!(refused.is_none(), "the device refused: {refused:?}");
    // The sea is drawn by the water effect's own technique, and nothing else is drawn in its pass.
    let pass = record.pass(SEA_PASS).expect("the sea has its pass");
    let drawn: Vec<(&str, &str)> = (pass.draws.iter())
        .map(|draw| (draw.effect.as_str(), draw.technique.as_str()))
        .collect();
    assert_eq!(drawn, [(sea::EFFECT, sea::TECHNIQUE)]);
    // The fog over depth is the post effect's own pass.
    let fog = record.pass(FOG_PASS).expect("the fog has its pass");
    let fogged: Vec<(&str, &str)> = (fog.draws.iter())
        .map(|draw| (draw.effect.as_str(), draw.technique.as_str()))
        .collect();
    assert_eq!(fogged, [(depth_fog::EFFECT, depth_fog::TECHNIQUE)]);
    // The noise of the clouds is drawn in a pass of its own, between the fog and the dome, and each draw is noted in the pass it is issued in.
    let noise = record
        .pass("sky-noise-pass")
        .expect("the noise has its pass");
    let drawn: Vec<&str> = (noise.draws.iter())
        .map(|draw| draw.technique.as_str())
        .collect();
    assert_eq!(drawn, ["draw_perlin_noise"]);
    // After the light, the water; then the fog; then the sky.
    let at = |label: &str| {
        let found = record.passes.iter().position(|pass| pass.label == label);
        found.unwrap_or_else(|| panic!("no pass {label}"))
    };
    let order = [
        at("viewport-lighting-pass"),
        at(SEA_PASS),
        at(FOG_PASS),
        at("sky-noise-pass"),
        at("viewport-sky-pass"),
    ];
    assert!(order.is_sorted(), "{order:?}");
    // The sky does not draw over the sea: under the camera the frame with the sea is another picture than the frame without.
    let bare = world(on, &pack, None);
    assert!(bare.world_sea_report().is_none());
    let (without_sea, bare_record) = frame(on, &bare);
    assert!(bare_record
        .pass(SEA_PASS)
        .is_none_or(|pass| pass.draws.is_empty()));
    let low = |pixels: &[u8]| {
        let (x, y) = (SIDE as usize / 2, SIDE as usize * 3 / 4);
        pixels[4 * (y * SIDE as usize + x)..][..3].to_vec()
    };
    assert_ne!(low(&with_sea), low(&without_sea), "the sea shows");
    // Above the horizon both are the sky: the same light in the lit frame, which each frame then exposes by what it measures of itself.
    let high = |renderer: &ViewportRenderer| {
        let lit = renderer
            .deferred
            .frame
            .as_ref()
            .expect("the frame's passes");
        let format = crate::game_shaders::deferred::HDR_FORMAT;
        let read = crate::game_shaders::frame::read_back;
        let texels = read(on.0, on.1, lit.hdr.texture(), format, SIDE).bytes;
        texels[8 * (4 * SIDE as usize + SIDE as usize / 2)..][..6].to_vec()
    };
    assert_eq!(high(&renderer), high(&bare));
}

#[test]
fn the_pass_the_sea_is_drawn_by_reads_the_map_of_the_sky_and_no_picture_drawn_for_its_reflection() {
    let test =
        "the_pass_the_sea_is_drawn_by_reads_the_map_of_the_sky_and_no_picture_drawn_for_its_reflection";
    let Some(pack) = real_pack(test) else {
        return;
    };
    let manifest = pack.manifest();
    let effects = manifest.effects.iter();
    let effect = (effects.into_iter())
        .find(|effect| effect.name == sea::EFFECT)
        .expect("the pack has the water effect");
    let technique = (effect.techniques.iter())
        .find(|technique| technique.name == sea::TECHNIQUE)
        .expect("and its technique");
    let pass = &technique.passes[sea::SINGLE_PASS_FLAT];
    let read: Vec<&str> = (pass.stages.values())
        .filter_map(|key| manifest.programs.get(key))
        .flat_map(|program| program.reflection.bindings.iter())
        .map(|binding| binding.name.as_str())
        .collect();
    // The one pass reads the frame behind the sheet, how far it lies, the fog's map and the map of the sky.
    for wanted in [
        "RefractionSampler",
        "RefractionDepthSampler",
        "FogSampler",
        "ReflectionSampler",
    ] {
        assert!(read.contains(&wanted), "{wanted} is not among {read:?}");
    }
    // What only the game's two-pass water reads is no input of it: the picture drawn for the reflection, and what its fog pass leaves.
    for other in ["PlanarReflectionSampler", "LightingSampler"] {
        assert!(!read.contains(&other), "{other} is among {read:?}");
    }
    // The fog over depth is the first pass of the post effect that reads the fog's registers.
    let post = (manifest.effects.iter())
        .find(|effect| effect.name == depth_fog::EFFECT)
        .expect("the pack has the post effect");
    let chain = (post.techniques.iter())
        .find(|technique| technique.name == depth_fog::TECHNIQUE)
        .expect("and its technique");
    let reads_fog = |pass: &or_io::gta5::shaders::spirv_pack::Pass| {
        let programs = pass
            .stages
            .values()
            .filter_map(|key| manifest.programs.get(key));
        programs.into_iter().any(|program| {
            let buffers = manifest.constant_buffers_of(program);
            let mut used = buffers.into_iter().flat_map(|buffer| &buffer.variables);
            used.any(|variable| variable.used && variable.name == "globalFogParams")
        })
    };
    assert_eq!(
        chain.passes.iter().position(reads_fog),
        Some(depth_fog::DEPTH_FX)
    );
}
