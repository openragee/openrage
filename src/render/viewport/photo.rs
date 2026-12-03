//! The thumbnails and the photographs the bridge draws of a model, each in a render of its own.

use super::*;

/// How bright the fill light of a photograph is, as a share of the sun.
pub(super) const FILL: f32 = 0.5;

/// The sRGB bytes in linear light, and the bytes of the linear values at sixty-five thousand steps of light.
///
/// ⚠ The exact formula cost a power per channel of every pixel, which was most of a picture's time; a linear value is looked up at a
/// step of 1/65535, which moves a byte by a fortieth of a level at the most.
struct Srgb {
    linear: [f32; 256],
    encoded: Vec<u8>,
}

fn srgb() -> &'static Srgb {
    static TABLES: std::sync::OnceLock<Srgb> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| Srgb {
        linear: std::array::from_fn(|byte| exact_linear(byte as u8)),
        encoded: (0..=65535u32)
            .map(|step| exact_encoded(step as f32 / 65535.0))
            .collect(),
    })
}

fn exact_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn exact_encoded(l: f32) -> u8 {
    let l = l.clamp(0.0, 1.0);
    let c = if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round() as u8
}

/// `fill`'s colour added to `key`'s as light adds, in linear values; `key`'s alpha kept.
pub(super) fn add_light(mut key: image::RgbaImage, fill: image::RgbaImage) -> image::RgbaImage {
    let tables = srgb();
    for (k, f) in key.pixels_mut().zip(fill.pixels()) {
        for channel in 0..3 {
            let sum =
                tables.linear[usize::from(k.0[channel])] + tables.linear[usize::from(f.0[channel])];
            k.0[channel] = tables.encoded[(sum.clamp(0.0, 1.0) * 65535.0).round() as usize];
        }
    }
    key
}

/// Cached sRGB-to-linear lookup table for undoing the colour target's second sRGB encoding.
fn srgb_decode_lut() -> &'static [u8; 256] {
    static LUT: std::sync::OnceLock<[u8; 256]> = std::sync::OnceLock::new();
    LUT.get_or_init(|| {
        std::array::from_fn(|byte| {
            let c = byte as f32 / 255.0;
            let linear = match c <= 0.04045 {
                true => c / 12.92,
                false => ((c + 0.055) / 1.055).powf(2.4),
            };
            (255.0 * linear).round() as u8
        })
    })
}

fn decode_srgb_inplace(image: &mut image::RgbaImage) {
    let lut = srgb_decode_lut();
    for px in image.as_mut().as_chunks_mut::<4>().0 {
        px[0] = lut[usize::from(px[0])];
        px[1] = lut[usize::from(px[1])];
        px[2] = lut[usize::from(px[2])];
    }
}

/// Without a ground plane, Shaded clears the background to transparent black and discards
/// uncovered pixels, so the frame carries the exact silhouette of posed meshes, cutouts, strand
/// hair, and forward-only surfaces (un-premultiplied from `let_through` alpha to straight RGBA).
fn unpremultiply_gta6_alpha(picture: &mut image::RgbaImage) {
    for px in picture.as_mut().as_chunks_mut::<4>().0 {
        let a = px[3];
        if a > 0 && a < 255 {
            let scale = 255.0 / f32::from(a);
            px[0] = (f32::from(px[0]) * scale).round().min(255.0) as u8;
            px[1] = (f32::from(px[1]) * scale).round().min(255.0) as u8;
            px[2] = (f32::from(px[2]) * scale).round().min(255.0) as u8;
        } else if a == 0 && (px[0] > 0 || px[1] > 0 || px[2] > 0) {
            px[3] = 255;
        }
    }
}

/// Lay into `picture`, a model on a clear frame, the shadow it casts on the ground `whole`
/// shows under it: black, as opaque as the ground there is darker than the ground in the open,
/// so that a page under the picture is darkened by the share the ground was.
pub(crate) fn lay_shadow(picture: &mut image::RgbaImage, whole: &image::RgbaImage) {
    let light = |px: &[u8; 4]| u32::from(px[0]) + u32::from(px[1]) + u32::from(px[2]);
    // The ground in the open is the middle of what the frame shows of it, and how far its
    // brighter half lies over that is how much it varies with no shadow on it: the brightest
    // place is no measure, since a pixel at the model's edge holds some of the model.
    // `light` is an integer in 0..=765, so a fixed histogram gives exact median & p90 in O(N).
    let mut counts = [0u32; 766];
    let mut total = 0usize;
    let pic_px = picture.as_raw().as_chunks::<4>().0;
    let whole_px = whole.as_raw().as_chunks::<4>().0;
    for (pixel, ground) in pic_px.iter().zip(whole_px) {
        if pixel[3] == 0 {
            let l = light(ground);
            if l > 0 {
                counts[l as usize] += 1;
                total += 1;
            }
        }
    }
    if total == 0 {
        return;
    }
    let nth = |target: usize| -> u32 {
        let mut seen = 0usize;
        for (val, &c) in counts.iter().enumerate() {
            seen += c as usize;
            if seen > target {
                return val as u32;
            }
        }
        765
    };
    let open = nth(total / 2);
    let bright = nth(total * 9 / 10);
    let varies = (bright - open) as f32 / open as f32;
    let inv_open = 1.0 / open as f32;
    let inv_span = 1.0 / (1.0 - varies).max(1e-3);
    for (pixel, ground) in picture
        .as_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(whole_px)
    {
        // Where no ground is laid the frame is clear and stays so, and the ground in the open
        // is no shadow: a faint one over all of it would be a square in the picture.
        if pixel[3] == 0 {
            let l = light(ground);
            if l > 0 {
                let dark = 1.0 - l as f32 * inv_open;
                let dark = ((dark - varies) * inv_span).clamp(0.0, 1.0);
                if dark > 0.0 {
                    *pixel = [0, 0, 0, (255.0 * dark).round() as u8];
                }
            }
        }
    }
}

impl RenderBridge {
    pub fn thumbnail(
        &mut self,
        key: crate::render::thumbnails::ThumbKey,
    ) -> Option<&crate::render::thumbnails::Thumbnail> {
        self.photo.thumbnails.get(&key)
    }

    pub fn request_thumbnail(&mut self, key: crate::render::thumbnails::ThumbKey) {
        self.photo.thumbnails.request(key);
    }

    /// Ask for a tile of geometry no open document holds, such as a model inside an archive.
    pub fn request_thumbnail_with(
        &mut self,
        key: crate::render::thumbnails::ThumbKey,
        uploads: Vec<MeshUpload>,
    ) {
        self.photo.thumbnails.request_with(key, uploads);
    }

    pub fn thumbnail_pending(&self, key: crate::render::thumbnails::ThumbKey) -> bool {
        self.photo.thumbnails.is_pending(&key)
    }

    pub fn thumbnail_key(
        &self,
        state: &AppState,
        doc: &crate::state::Document,
        selection: crate::state::SelectionKey,
    ) -> crate::render::thumbnails::ThumbKey {
        crate::render::thumbnails::ThumbKey::of(doc, selection).drawn_by(state, self.frame.mode)
    }

    pub fn forget_document_thumbnails(
        &mut self,
        doc: DocumentId,
        egui_renderer: &mut egui_wgpu::Renderer,
    ) {
        self.photo.thumbnails.forget_document(doc, egui_renderer);
    }

    /// Starts building the thumbnails' renderer on a worker, which the first model otherwise builds on its frame.
    pub fn warm_thumbnails(mut self) -> Self {
        let (device, queue) = (self.device.clone(), self.queue.clone());
        self.photo.thumbnails.warm(device, queue);
        self
    }

    pub fn render_thumbnails(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        state: &AppState,
        egui_renderer: &mut egui_wgpu::Renderer,
    ) {
        use crate::render::thumbnails::{camera_for, geometry_for, tile_mode, Thumbnail};

        if !self.photo.thumbnails.has_pending() {
            return;
        }
        let device = self.device.clone();
        let queue = self.queue.clone();
        let mode = tile_mode(self.frame.mode);

        let (lod, channel) = (state.preview_scene.lod, state.preview_scene.debug_channel);
        let next = self.photo.thumbnails.next_to_draw(|key| {
            let payload = &state.document(key.doc)?.payload;
            crate::render::meshes::tile_job(payload, key.selection, lod, channel)
        });
        if let Some((key, built)) = next {
            let uploads = match built {
                Some(uploads) => uploads,
                None => {
                    let Some(doc) = state.document(key.doc) else {
                        return;
                    };
                    geometry_for(state, doc, key.selection)
                }
            };
            let triangles: usize = uploads.iter().map(|u| u.indices.len() / 3).sum();

            let Some(camera) = camera_for(&uploads) else {
                self.photo
                    .thumbnails
                    .insert(key, Thumbnail::empty(), egui_renderer);
                return;
            };

            let draws = self.upload_meshes(&uploads, state, Some(key.selection));
            let texture = self
                .photo
                .thumbnails
                .render_one(&device, &queue, encoder, draws, &camera, mode);
            let view = texture.create_view(&Default::default());
            let id =
                egui_renderer.register_native_texture(&device, &view, wgpu::FilterMode::Linear);
            self.photo.thumbnails.insert(
                key,
                Thumbnail::rendered(id, triangles, texture),
                egui_renderer,
            );
        }
    }

    /// Prepare the active GTA VI drawable's Shaded scene (shaders, textures, lighting passes) at
    /// `px` square without submitting a GPU render pass. Returns whether all shaders, passes and
    /// maps for the drawable are ready.
    pub fn prepare_gta6(&mut self, state: &mut AppState, px: u32) -> bool {
        self.set_desired_size(px, px);
        self.renderer.resize(&self.device, px, px);
        self.frame.mode = ShadingMode::Shaded;
        self.refresh_game_scene(state);
        let report = self.game_scene.report.as_ref();
        let translated = matches!(report.and_then(|r| r.gta6.as_ref()), Some((false, _)));
        translated
            && self.gta6.building.is_none()
            && !self.gta6.decoding
            && self.gta6.fallback.is_empty()
    }

    /// Render only the active GTA VI scene's deferred G-buffer targets (skipping shadow map,
    /// lighting, and viewport passes) so `kinds_held` can inspect material kinds cheaply.
    pub fn render_gta6_targets_only(&mut self, state: &mut AppState, px: u32) {
        self.begin_frame();
        self.set_desired_size(px, px);
        self.frame.mode = ShadingMode::Shaded;
        self.frame.camera = state
            .step_viewport_camera_with(self.frame.inputs, self.gta6.overrides.framed_beside())
            .clone();
        self.renderer.resize(&self.device, px, px);
        self.refresh_day(state);
        self.refresh_key_light(state);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.renderer
            .render_gta6_targets_only(&mut encoder, &self.queue, &self.frame.camera);
        self.queue.submit(std::iter::once(encoder.finish()));
    }

    /// Drop the active GTA VI scene's lighting passes so its material kinds are read back again
    /// from the current camera and bound maps.
    pub fn recheck_gta6_lighting(&mut self) {
        if let Some(mut scene) = self.renderer.take_gta6_scene() {
            scene.recheck_lighting();
            self.renderer.set_gta6_scene(Some(scene));
        }
    }

    /// Whether the active GTA VI scene has any forward (translucent) surfaces.
    pub fn gta6_has_forward(&self) -> bool {
        self.renderer
            .gta6_scene()
            .is_some_and(|scene| scene.has_forward())
    }

    /// Whether the active GTA VI scene is lit by the game's lighting passes.
    pub fn gta6_lit(&self) -> bool {
        self.renderer
            .gta6_scene()
            .is_none_or(|scene| scene.lit_by_game())
    }

    /// Whether the active GTA VI scene has fallback Material surfaces (or no meshlet scene) that
    /// need textured `mesh_draws`.
    pub fn gta6_needs_material_meshes(&self) -> bool {
        self.renderer
            .gta6_scene()
            .is_none_or(|scene| !scene.rest.is_empty())
    }

    /// Whether Material fallback textures are still decoding in `material_maps`.
    pub fn material_maps_waiting(&self) -> bool {
        !self.doc_cache.maps_waiting.is_empty()
    }

    fn ensure_photo_readback(&mut self, px: u32) -> &(u32, wgpu::Buffer, wgpu::Buffer) {
        let needs = !matches!(self.photo.readback, Some((held, _, _)) if held == px);
        if needs {
            let a = crate::render::read_back::staging_buffer(&self.device, px, px);
            let b = crate::render::read_back::staging_buffer(&self.device, px, px);
            self.photo.readback = Some((px, a, b));
        }
        self.photo.readback.as_ref().unwrap()
    }

    /// Render the prepared GTA VI Shaded scene and read back `(picture, whole)` in the minimum
    /// number of GPU submissions and a single `device.poll(Wait)`.
    pub fn capture_gta6_frame(
        &mut self,
        state: &mut AppState,
        px: u32,
        ground: bool,
    ) -> Result<(image::RgbaImage, image::RgbaImage), String> {
        let forward_pair = ground && self.gta6_has_forward();
        crate::photo::timing::time("12a cap: meshes", || {
            if self.gta6_needs_material_meshes() {
                self.refresh_meshes(state);
                self.refresh_skinning(state);
            } else if ground && !forward_pair {
                // Only `ShadingMode::Solid` uses `mesh_draws` here; skip Material texture decode.
                self.refresh_meshes_untextured(state);
                self.refresh_skinning(state);
            } else {
                self.doc_cache.mesh_draws.clear();
                self.doc_cache.mesh_uploads.clear();
            }
        });

        let refused = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let _ = self.ensure_photo_readback(px);

        if forward_pair {
            // Submission 1: lit scene with ground shadow -> buf_whole.
            self.begin_frame();
            self.set_desired_size(px, px);
            self.frame.mode = ShadingMode::Shaded;
            let mut enc_whole = self.device.create_command_encoder(&Default::default());
            crate::photo::timing::time("12b cap: end_frame", || {
                self.end_frame(&mut enc_whole, state);
            });
            {
                let (_, buf_whole, _) = self.photo.readback.as_ref().unwrap();
                crate::render::read_back::encode_copy(
                    &mut enc_whole,
                    self.renderer.colour_texture(),
                    buf_whole,
                    px,
                    px,
                );
            }
            crate::photo::timing::time("12c cap: submit", || {
                self.queue.submit(std::iter::once(enc_whole.finish()));
            });

            // Submission 2: groundless redraw for translucent glass alpha -> buf_pic.
            let was = state.drivers.world_background.ground;
            state.drivers.world_background.ground = false;
            self.begin_frame();
            self.set_desired_size(px, px);
            self.frame.mode = ShadingMode::Shaded;
            let mut enc_pic = self.device.create_command_encoder(&Default::default());
            crate::photo::timing::time("12b cap: end_frame", || {
                self.end_frame(&mut enc_pic, state);
            });
            state.drivers.world_background.ground = was;
            {
                let (_, _, buf_pic) = self.photo.readback.as_ref().unwrap();
                crate::render::read_back::encode_copy(
                    &mut enc_pic,
                    self.renderer.colour_texture(),
                    buf_pic,
                    px,
                    px,
                );
            }
            crate::photo::timing::time("12c cap: submit", || {
                self.queue.submit(std::iter::once(enc_pic.finish()));
            });

            if let Some(error) = crate::photo::timing::time("12d cap: refused_pop", || {
                pollster::block_on(refused.pop())
            }) {
                return Err(format!("the readback was refused: {error}"));
            }
            let (_, buf_whole, buf_pic) = self.photo.readback.as_ref().unwrap();
            let mut imgs = crate::photo::timing::time("12e cap: map_and_read", || {
                crate::render::read_back::map_and_read(
                    &self.device,
                    &[(buf_whole, px, px), (buf_pic, px, px)],
                )
            })?;
            let mut picture = imgs.pop().unwrap();
            let mut whole = imgs.pop().unwrap();
            crate::photo::timing::time("12f cap: srgb_alpha", || {
                decode_srgb_inplace(&mut whole);
                decode_srgb_inplace(&mut picture);
                unpremultiply_gta6_alpha(&mut picture);
            });
            return Ok((picture, whole));
        }

        // Single submission: lit scene -> buf_whole, and optional Solid silhouette -> buf_solid.
        self.begin_frame();
        self.set_desired_size(px, px);
        self.frame.mode = ShadingMode::Shaded;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        crate::photo::timing::time("12b cap: end_frame", || {
            self.end_frame(&mut encoder, state);
        });
        {
            let (_, buf_whole, _) = self.photo.readback.as_ref().unwrap();
            crate::render::read_back::encode_copy(
                &mut encoder,
                self.renderer.colour_texture(),
                buf_whole,
                px,
                px,
            );
        }
        if ground {
            let camera = self.frame.camera.clone();
            self.renderer
                .render(&mut encoder, &self.queue, &camera, ShadingMode::Solid);
            let (_, _, buf_solid) = self.photo.readback.as_ref().unwrap();
            crate::render::read_back::encode_copy(
                &mut encoder,
                self.renderer.colour_texture(),
                buf_solid,
                px,
                px,
            );
        }
        crate::photo::timing::time("12c cap: submit", || {
            self.queue.submit(std::iter::once(encoder.finish()));
        });
        if let Some(error) =
            crate::photo::timing::time("12d cap: refused_pop", || pollster::block_on(refused.pop()))
        {
            return Err(format!("the readback was refused: {error}"));
        }
        let (_, buf_whole, buf_solid) = self.photo.readback.as_ref().unwrap();
        let (mut whole, covered) =
            crate::photo::timing::time("12e cap: map_and_read", || -> Result<_, String> {
                if ground {
                    let mut imgs = crate::render::read_back::map_and_read(
                        &self.device,
                        &[(buf_whole, px, px), (buf_solid, px, px)],
                    )?;
                    let covered = imgs.pop().unwrap();
                    let whole = imgs.pop().unwrap();
                    Ok((whole, Some(covered)))
                } else {
                    let mut imgs = crate::render::read_back::map_and_read(
                        &self.device,
                        &[(buf_whole, px, px)],
                    )?;
                    Ok((imgs.remove(0), None))
                }
            })?;
        // The frame's texture encodes what is written to it, and the game's tone curve has encoded
        // it already: the second encoding is taken off, or every picture is pale.
        let picture = crate::photo::timing::time("12f cap: srgb_alpha", || {
            decode_srgb_inplace(&mut whole);
            let mut picture = whole.clone();
            if let Some(covered) = covered {
                for (pixel, cover) in picture
                    .as_mut()
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(covered.as_raw().as_chunks::<4>().0)
                {
                    pixel[3] = cover[3];
                }
            } else {
                unpremultiply_gta6_alpha(&mut picture);
            }
            picture
        });
        Ok((picture, whole))
    }

    /// `uploads` of `selection` drawn alone, textured, from `camera`, on a transparent `px`-square target, read back.
    ///
    /// ⚠ Draws with this bridge's own renderer, so it is for a bridge that has no viewport to show.
    pub fn photograph(
        &mut self,
        state: &AppState,
        uploads: &[MeshUpload],
        selection: crate::state::SelectionKey,
        camera: &OrbitCamera,
        px: u32,
        game: Option<&[(Surface, GameMaterial)]>,
    ) -> Result<image::RgbaImage, String> {
        let draws = self.upload_meshes(uploads, state, Some(selection));
        self.shoot(draws, camera, px, Alpha::Drawn, game)
    }

    /// `draws` alone, textured, from `camera`, on a transparent `px`-square target, read back; its colour drawn by the game's own passes from `game` where there is a pack of them.
    ///
    /// ⚠ The alpha is taken as `alpha` says, and never from Material alone: Material writes a texture's
    /// own alpha, which a garment's diffuse uses for something else, and left a whole shirt half clear.
    pub(super) fn shoot(
        &mut self,
        draws: Vec<MeshDraw>,
        camera: &OrbitCamera,
        px: u32,
        alpha: Alpha,
        game: Option<&[(Surface, GameMaterial)]>,
    ) -> Result<image::RgbaImage, String> {
        self.renderer.resize(&self.device, px, px);
        self.renderer.set_background([0.0; 4]);
        self.renderer.set_meshes(draws);
        let colour = match (game, self.game_scene.pack.clone()) {
            (Some(surfaces), Some(pack)) if !surfaces.is_empty() => {
                // A pass the device refuses is reported by its error scope and not by a panic
                let validation = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
                let scene = crate::photo::timing::time("30 prepare game scene", || {
                    MeshScene::prepare_with(
                        &mut self.game_scene.pipelines,
                        &self.device,
                        &self.queue,
                        &pack,
                        &self.renderer.game_target(),
                        surfaces,
                    )
                });
                if let Some(error) = pollster::block_on(validation.pop()) {
                    self.game_scene.pipelines = Default::default();
                    return Err(format!("the game's passes did not prepare: {error}"));
                }
                self.renderer.set_game_scene(Some(scene));
                ShadingMode::Shaded
            }
            _ => ShadingMode::Material,
        };
        let mut picture =
            crate::photo::timing::time("31 key pass", || self.render_pass(camera, colour, px));
        if colour == ShadingMode::Shaded {
            picture = picture.and_then(|key| {
                let fill =
                    crate::photo::timing::time("32 fill pass", || self.fill_pass(camera, px))?;
                Ok(crate::photo::timing::time("33 add light", || {
                    add_light(key, fill)
                }))
            });
        }
        let covered = crate::photo::timing::time("34 solid pass", || {
            self.render_pass(camera, ShadingMode::Solid, px)
        });
        // ⚠ A cut is the textures' alpha as Material draws it: the game's passes for a ped write none.
        let kept = match (alpha, game) {
            (Alpha::Cut, _) if colour == ShadingMode::Shaded => {
                Some(crate::photo::timing::time("35 kept pass", || {
                    self.render_pass(camera, ShadingMode::Material, px)
                }))
            }
            (Alpha::Worn, Some(surfaces)) => {
                let draws =
                    crate::photo::timing::time("35 coverage draws", || self.coverage_of(surfaces));
                self.renderer.set_meshes(draws);
                Some(crate::photo::timing::time("35 kept pass", || {
                    self.render_pass(camera, ShadingMode::Material, px)
                }))
            }
            _ => None,
        };
        self.renderer.set_game_scene(None);
        let (mut picture, covered, kept) = (picture?, covered?, kept.transpose()?);
        for (at, (pixel, cover)) in picture.pixels_mut().zip(covered.pixels()).enumerate() {
            let drawn = pixel.0[3];
            let kept = kept.as_ref().map_or(drawn, |k| k.as_raw()[at * 4 + 3]);
            pixel.0[3] = match alpha {
                Alpha::Drawn if colour == ShadingMode::Shaded => drawn.min(cover.0[3]),
                Alpha::Cut => kept.min(cover.0[3]),
                Alpha::Worn if game.is_some() => kept,
                Alpha::Drawn | Alpha::Worn => cover.0[3],
            };
        }
        Ok(picture)
    }

    /// The game's passes lit by the fill alone: a light from the camera's other side and a little below, a half of the sun, and no ambient.
    ///
    /// ⚠ The passes are lit by one sun, and what the key leaves in shadow, a ring's inside and a
    /// watch's crown, was black: the fill is a second frame, added to the first as light adds.
    pub(super) fn fill_pass(
        &mut self,
        camera: &OrbitCamera,
        px: u32,
    ) -> Result<image::RgbaImage, String> {
        let (sun, ambient) = self.renderer.game_light();
        let back = (camera.eye() - camera.target).normalize_or(glam::Vec3::Y);
        let right = OrbitCamera::WORLD_UP
            .cross(back)
            .normalize_or(glam::Vec3::X);
        let fill = (back - right * 0.8 - OrbitCamera::WORLD_UP * 0.15).normalize_or(back);
        self.renderer.set_game_light(sun * FILL, glam::Vec3::ZERO);
        self.renderer.set_game_sun(Some(fill));
        let frame = self.render_pass(camera, ShadingMode::Shaded, px);
        self.renderer.set_game_sun(None);
        self.renderer.set_game_light(sun, ambient);
        frame
    }

    /// One frame of what is set, drawn in `mode` and read back.
    pub(super) fn render_pass(
        &self,
        camera: &OrbitCamera,
        mode: ShadingMode,
        px: u32,
    ) -> Result<image::RgbaImage, String> {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.renderer
            .render(&mut encoder, &self.queue, camera, mode);
        self.queue.submit(std::iter::once(encoder.finish()));
        crate::render::read_back::rgba(
            &self.device,
            &self.queue,
            self.renderer.colour_texture(),
            px,
            px,
        )
    }

    /// `surfaces` as meshes whose texture's alpha is what each covers: its diffuse's where its material blends or cuts it out, whole where the material is opaque.
    pub(super) fn coverage_of(&self, surfaces: &[(Surface, GameMaterial)]) -> Vec<MeshDraw> {
        use or_renderer::game_shaders::mesh::Coverage;
        let mut draws = Vec::new();
        for (surface, material) in surfaces {
            let uvs = surface.uvs.get(&0);
            let vertices: Vec<or_renderer::MeshVertex> = (surface.positions.iter().enumerate())
                .map(|(at, p)| {
                    let normal = surface.normals.get(at).copied().unwrap_or([0.0, 0.0, 1.0]);
                    let uv = uvs.and_then(|u| u.get(at)).copied().unwrap_or([0.0; 2]);
                    or_renderer::MeshVertex::new(*p, normal, uv)
                })
                .collect();
            if vertices.is_empty() || surface.indices.is_empty() {
                continue;
            }
            let texture = material.textures.get("DiffuseSampler").map(|image| {
                let mut rgba = image.rgba.clone();
                if material.coverage == Coverage::Opaque {
                    for texel in rgba.as_chunks_mut::<4>().0 {
                        texel[3] = u8::MAX;
                    }
                }
                let (group, _) = texture_upload::upload_rgba(
                    &self.device,
                    &self.queue,
                    &self.frame.material_bgl,
                    (image.width, image.height),
                    &rgba,
                    image.srgb,
                );
                Arc::new(group)
            });
            draws.push(MeshDraw {
                bump: false,
                vertex_buffer: self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("photo-coverage-vb"),
                        contents: bytemuck::cast_slice(&vertices),
                        usage: wgpu::BufferUsages::VERTEX,
                    }),
                index_buffer: self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("photo-coverage-ib"),
                        contents: bytemuck::cast_slice(&surface.indices),
                        usage: wgpu::BufferUsages::INDEX,
                    }),
                index_count: surface.indices.len() as u32,
                texture_bind_group: texture,
            });
        }
        draws
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_table_is_the_formula_to_within_a_level() {
        let tables = srgb();
        let mut worst = 0i32;
        for key in (0..=255u16).step_by(5) {
            for fill in (0..=255u16).step_by(5) {
                let sum = exact_linear(key as u8) + exact_linear(fill as u8);
                let by_table = tables.encoded[(sum.clamp(0.0, 1.0) * 65535.0).round() as usize];
                worst = worst.max((i32::from(by_table) - i32::from(exact_encoded(sum))).abs());
            }
        }
        assert!(worst <= 1, "the table is {worst} levels from the formula");
    }

    #[test]
    fn histogram_lay_shadow_matches_sort_reference() {
        let mut pic_fast = image::RgbaImage::new(32, 32);
        let mut whole = image::RgbaImage::new(32, 32);
        for (i, (p, g)) in pic_fast.pixels_mut().zip(whole.pixels_mut()).enumerate() {
            // Mix opaque model pixels, translucent glass pixels, shadowed ground, and lit ground.
            if i % 7 == 0 {
                *p = image::Rgba([200, 100, 50, 255]);
            } else if i % 11 == 0 {
                *p = image::Rgba([80, 140, 200, 128]);
            } else {
                *p = image::Rgba([0, 0, 0, 0]);
            }
            let v = match i % 5 {
                0 => 0,
                1 => ((i * 13) % 90 + 30) as u8,
                _ => (180 + (i % 15)) as u8,
            };
            *g = image::Rgba([v, v.saturating_sub(3), v.saturating_add(2), 255]);
        }
        let mut pic_ref = pic_fast.clone();
        // Sort-based reference implementation.
        let light =
            |px: image::Rgba<u8>| u32::from(px.0[0]) + u32::from(px.0[1]) + u32::from(px.0[2]);
        let mut ground: Vec<u32> = pic_ref
            .pixels()
            .zip(whole.pixels())
            .filter(|(p, _)| p.0[3] == 0)
            .map(|(_, g)| light(*g))
            .filter(|&l| l > 0)
            .collect();
        ground.sort_unstable();
        let open = ground[ground.len() / 2];
        let bright = ground[ground.len() * 9 / 10];
        let varies = (bright - open) as f32 / open as f32;
        for (p, g) in pic_ref.pixels_mut().zip(whole.pixels()) {
            if p.0[3] == 0 {
                let l = light(*g);
                if l > 0 {
                    let dark = 1.0 - l as f32 / open as f32;
                    let dark = ((dark - varies) / (1.0 - varies).max(1e-3)).clamp(0.0, 1.0);
                    if dark > 0.0 {
                        *p = image::Rgba([0, 0, 0, (255.0 * dark).round() as u8]);
                    }
                }
            }
        }
        lay_shadow(&mut pic_fast, &whole);
        assert_eq!(pic_fast.as_raw(), pic_ref.as_raw());
    }
}
