//! Shaded GTA VI photo preparation, capture, shadow compositing, and near-black retry.

use super::*;

/// Mean luminance (0..1 over opaque pixels) below which a Shaded picture is retried once.
const NEAR_BLACK: f32 = 0.015;

/// Settle limit for subsequent Shaded models and near-black retries.
pub(super) const LATER_SETTLE: Duration = Duration::from_secs(90);

/// Mean sRGB luminance (0..1) of the opaque pixels in `image`.
fn mean_brightness(image: &image::RgbaImage) -> f32 {
    let (mut sum, mut count) = (0.0f64, 0u64);
    for pixel in image.pixels() {
        if pixel.0[3] == 0 {
            continue;
        }
        sum += 0.2126 * f64::from(pixel.0[0])
            + 0.7152 * f64::from(pixel.0[1])
            + 0.0722 * f64::from(pixel.0[2]);
        count += 1;
    }
    match count {
        0 => 0.0,
        n => (sum / (n as f64 * 255.0)) as f32,
    }
}

/// Drive Shaded preparation until no pack, map decode, program translation or lighting pass is
/// pending, or `limit` elapses — without submitting wasted GPU frames while CPU workers finish.
fn settle_shaded(
    state: &mut AppState,
    bridge: &mut RenderBridge,
    px: u32,
    limit: Duration,
    look: Option<[i32; 3]>,
    aimed: &mut bool,
) {
    // Frame the active model's camera on CPU right away so `--look` takes effect before any GPU
    // pass runs.
    let _ = state.step_viewport_camera_with(
        crate::render::viewport::CameraInputs::default(),
        bridge.gta6_overrides().framed_beside(),
    );
    if let (Some(look), false) = (look, *aimed) {
        let [yaw, pitch, lens] = look.map(|degrees| (degrees as f32).to_radians());
        state.look_active_camera(yaw, pitch, lens);
        *aimed = true;
    }

    let until = Instant::now() + limit;
    let mut decoding_started = false;
    let mut rendered_for_kinds = false;
    let mut settled = false;
    while Instant::now() < until {
        state.poll_jobs();
        let beside = bridge.gta6_overrides().beside();
        let opened = state.try_open_texture_pack_with(beside);
        let packs = !opened
            && !state.texture_packs_opening()
            && (state.texture_packs_indexed() > 0 || !state.wants_texture_packs(beside));
        if !packs {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        // Kick off worker decoding of every texture key before preparing `MeshletScene`, so the
        // scene binds real textures on its first prepare without a redundant rebind.
        if !decoding_started {
            bridge.start_decoding_gta6(state);
            decoding_started = true;
        }
        if crate::render::gta6_maps::pending() > 0 {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        let drawn = bridge.prepare_gta6(state, px);
        let opened_after = state.try_open_texture_pack_with(bridge.gta6_overrides().beside());
        if opened_after {
            decoding_started = false;
            continue;
        }
        let maps = crate::render::gta6_maps::pending() == 0;
        let programs_ready = !bridge.awaits_gta6_programs();
        let light_ready = !bridge.awaits_gta6_light();
        if drawn && maps && programs_ready && light_ready {
            // If any surface fell back to Material, ensure its fallback textures finish decoding
            // via `material_maps` before capture.
            if bridge.gta6_needs_material_meshes() {
                bridge.refresh_meshes(state);
                if bridge.material_maps_waiting() {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
            }
            settled = true;
            break;
        }
        // Render only the deferred G-buffer targets (skipping shadow map and lighting/metering)
        // so `kinds_held` can count material kinds on the GPU in 128 bytes.
        if drawn
            && maps
            && programs_ready
            && !light_ready
            && !rendered_for_kinds
            && !bridge.gta6_lit()
        {
            bridge.render_gta6_targets_only(state, px);
            rendered_for_kinds = true;
            continue;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    if !settled {
        tracing::warn!(
            packs_opening = state.texture_packs_opening(),
            maps_pending = crate::render::gta6_maps::pending(),
            awaits_programs = bridge.awaits_gta6_programs(),
            awaits_light = bridge.awaits_gta6_light(),
            "Shaded photo did not settle before the time limit"
        );
    }
}

/// The raw supersampled `(picture, whole)` buffers of the active GTA VI model in Shaded, ready
/// for shadow compositing, framing, downsampling and WebP encoding.
pub(super) fn capture_shaded(
    state: &mut AppState,
    bridge: &mut RenderBridge,
    size: u32,
    limit: Duration,
    look: Option<[i32; 3]>,
    shadow: bool,
    mut before_gpu_capture: impl FnMut(&mut AppState, &mut RenderBridge),
) -> Result<(image::RgbaImage, image::RgbaImage), String> {
    let px = size * SUPERSAMPLE;
    // The model alone on a clear frame: no sky is drawn behind it.
    state.drivers.world_background.colour = [0.0; 4];
    state.drivers.world_background.sky = false;
    // A ground is laid only for the shadow the model casts on it, and is no part of the picture.
    state.drivers.world_background.ground = shadow;
    let mut bridge = bridge.scoped_gta6_studio();
    let mut aimed = false;
    super::timing::time("11 gta6: settle", || {
        settle_shaded(state, &mut bridge, px, limit, look, &mut aimed);
    });
    before_gpu_capture(state, &mut bridge);
    let capture = |state: &mut AppState,
                   bridge: &mut RenderBridge|
     -> Result<(image::RgbaImage, image::RgbaImage), String> {
        super::timing::time("12 gta6: capture", || {
            bridge.capture_gta6_frame(state, px, shadow)
        })
    };
    let (mut large, mut whole) = capture(state, &mut bridge)?;
    let (empty, brightness) = super::timing::time("13 gta6: brightness", || {
        let b = mean_brightness(&large);
        let e = large.as_raw().as_chunks::<4>().0.iter().all(|p| p[3] == 0);
        (e, b)
    });
    if empty {
        return Err("has no geometry to draw".into());
    }
    if brightness < NEAR_BLACK {
        tracing::warn!(
            brightness,
            "Shaded picture mean brightness is near zero; retrying once"
        );
        bridge.recheck_gta6_lighting();
        settle_shaded(state, &mut bridge, px, LATER_SETTLE, look, &mut aimed);
        (large, whole) = capture(state, &mut bridge)?;
        let retry = mean_brightness(&large);
        if retry < NEAR_BLACK {
            tracing::warn!(
                brightness = retry,
                "Shaded picture mean brightness is still near zero after retry"
            );
        }
    }
    Ok((large, whole))
}

pub(super) fn finalize_shaded(
    mut large: image::RgbaImage,
    whole: image::RgbaImage,
    size: u32,
    shadow: bool,
) -> image::RgbaImage {
    // The picture is framed on the model and the shadow it casts, which is laid only where
    // the ground is darker than it varies in the open.
    if shadow {
        crate::render::viewport::lay_shadow(&mut large, &whole);
    }
    shrink(&large, &framing(&large), size)
}

/// The active GTA VI model as the viewport draws it in Shaded, once its texture packs are open and
/// its passes are translated, built and bound with their maps, or `limit` has passed.
pub(super) fn draw_shaded(
    state: &mut AppState,
    bridge: &mut RenderBridge,
    size: u32,
    limit: Duration,
    look: Option<[i32; 3]>,
    shadow: bool,
) -> Result<image::RgbaImage, String> {
    let (large, whole) = capture_shaded(state, bridge, size, limit, look, shadow, |_, _| {})?;
    Ok(finalize_shaded(large, whole, size, shadow))
}
