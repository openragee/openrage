//! A world's sea and the fog over its depth in the frame of the game's programs: what the frame lends the water pass, the registers the water programs share, and the two steps that draw them.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::*;
use crate::fly::Frustum;
use crate::game_shaders::fed::View;
use crate::game_shaders::lighting::Lighting;
use crate::world::water_fed::{cycle_water, water_values, Lent, SeaReport, REACH};
use crate::world::WorldSea;

/// The label of the pass a world's sea is drawn in, of the copy of the lit frame it reads behind itself, and of the pass the day's fog is laid over a world's depth in.
pub const SEA_PASS: &str = "viewport-world-sea-pass";
pub const SEA_COPY: &str = "sea-refraction";
pub const FOG_PASS: &str = "viewport-depth-fog-pass";

impl ViewportRenderer {
    /// The sea a Shaded frame of the world draws by the game's water effect, or none.
    pub fn set_world_sea(&mut self, sea: Option<Arc<WorldSea>>) {
        self.world.give_sea(sea);
    }

    /// What the last Shaded frame of the world drew of its sea; `None` where it has none or no pack was given.
    pub fn world_sea_report(&self) -> Option<&SeaReport> {
        self.world.sea().map(|sea| sea.report())
    }

    /// The registers the water programs of a frame of the world from `camera` share; none where the world has no sea.
    pub(crate) fn world_water_values(
        &self,
        camera: &OrbitCamera,
        lighting: Option<&Lighting>,
    ) -> Option<BTreeMap<&'static str, Vec<f32>>> {
        let given = self.world.sea_given()?;
        let day = self.env.day.as_ref();
        let cycle = cycle_water(&|name, default| {
            day.map_or(default, |day| day.keyframe.get_or(name, default))
        });
        let (width, height) = self.size();
        Some(water_values(
            given,
            &cycle,
            lighting,
            (
                self.env.game_seconds.unwrap_or(0.0),
                day.map_or(12.0, |day| day.hours),
            ),
            (camera.near, camera.far),
            (width as f32, height as f32),
        ))
    }

    /// What the frame lends the water: how far the opaque surfaces lie, the map of the sky, and the map of the sun's shadow.
    fn lent_to_the_water(&self) -> Option<Lent> {
        let frame = self.deferred.frame.as_ref()?;
        Some(Lent {
            depth: frame.passes.half_depth()?.clone(),
            reflection: frame.reflection.view().clone(),
            shadow: frame.passes.shadow_map(),
        })
    }

    /// What the water of a map reads beside its material's own maps in a Shaded frame of the world, by the hash of each sampler's name; nothing where the world has no sea to lend it.
    pub(crate) fn world_water_maps(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Vec<(u32, wgpu::TextureView)> {
        let lent = self.lent_to_the_water();
        let size = self.size();
        let maps = &self.env.water_textures;
        let Some(sea) = self.world.sea_made(device, queue, maps) else {
            return Vec::new();
        };
        sea.lend(device, size, lent);
        sea.lent_to_a_map()
    }

    /// Make the draws of the world's sea for a Shaded frame as `view` sees it from `camera`.
    pub(crate) fn prepare_world_sea(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &OrbitCamera,
        view: View,
    ) {
        let lent = self.lent_to_the_water();
        let size = self.size();
        let aspect = size.0 as f32 / size.1.max(1) as f32;
        let seen = Frustum::of(camera.view_proj(aspect));
        let reach = camera.far.min(REACH);
        let maps = &self.env.water_textures;
        if let Some(sea) = self.world.sea_made(device, queue, maps) {
            let about = (&seen, camera.eye(), reach);
            sea.prepare(device, queue, view, size, lent, about);
        }
    }

    /// Whether the frame draws any of the world's sea or of the water of its maps, which read how far the opaque surfaces lie.
    pub(crate) fn draws_world_sea(&self) -> bool {
        self.world.sea().is_some_and(|sea| sea.draws()) || self.world.draws_fed_water()
    }

    /// Draw the world's sea and the water of its maps over the lit frame `hdr`: a copy of the frame is taken for them to read behind themselves, and each is drawn where it is nearer than what it covers, writing its depth and its mark in the stencil.
    pub(super) fn record_world_sea(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        hdr: &wgpu::TextureView,
    ) {
        let Some(sea) = self.world.sea() else {
            return;
        };
        if !self.draws_world_sea() {
            return;
        }
        let Some(refraction) = sea.refraction() else {
            return;
        };
        encoder.copy_texture_to_texture(
            hdr.texture().as_image_copy(),
            refraction.texture().as_image_copy(),
            refraction.texture().size(),
        );
        let kept = wgpu::StoreOp::Store;
        let mut pass = encoder.noted_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(SEA_PASS),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: hdr,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: kept,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.targets.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: kept,
                }),
                stencil_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: kept,
                }),
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        sea.record(&mut pass);
        self.world.record_fed_water(&mut pass);
    }

    /// Whether a frame lays the game's fog over the depth of a world: one drawn by the game's programs under a day, where the pack has the pass.
    pub fn world_fog_applied(&self) -> bool {
        let passes = self.deferred.frame.as_ref().map(|frame| &frame.passes);
        self.world.is_fed()
            && self.env.day.is_some()
            && passes.is_some_and(|passes| passes.has_depth_fog())
    }

    /// Whether a frame of a world measures its exposure from its lit frame by the game's passes, and whether the game's composite pass maps it to the screen: both for a world drawn by the game's programs under a day, each where the pack has its passes.
    pub fn world_post_chain(&self) -> (bool, bool) {
        let passes = self.deferred.frame.as_ref().map(|frame| &frame.passes);
        let of_a_world = self.world.is_fed() && self.env.day.is_some();
        (
            of_a_world && passes.is_some_and(|passes| passes.meters()),
            of_a_world && passes.is_some_and(|passes| passes.meters() && passes.composites()),
        )
    }

    /// Lay the day's fog over the depth of a world's lit frame, by the game's own pass for it.
    pub(super) fn record_world_fog(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        deferred: &DeferredFrame,
    ) {
        if !self.world_fog_applied() {
            return;
        }
        let mut pass = over_the_frame(
            encoder,
            FOG_PASS,
            &deferred.hdr,
            wgpu::LoadOp::Load,
            &self.targets.depth_view,
            None,
        );
        deferred.passes.record_depth_fog(&mut pass);
    }
}
