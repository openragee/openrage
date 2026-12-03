//! Cohesive per-pipeline state sub-structs owned by [`super::ViewportRenderer`].

use std::sync::Arc;

use glam::{Mat4, Vec3};

use crate::context::CLEAR_COLOR;
use crate::viewport::{MeshDraw, KEY_LIGHT_STRENGTH, KEY_LIGHT_TOWARDS};

/// The colour and depth targets sized to the viewport, and whether they were recreated.
pub(super) struct ViewportTargets {
    pub width: u32,
    pub height: u32,
    pub dirty: bool,
    pub colour: wgpu::Texture,
    pub colour_view: wgpu::TextureView,
    /// The colour target as the post-processing writes it, which gamma-encodes by itself where the target is sRGB.
    pub colour_display_view: wgpu::TextureView,
    pub depth_view: wgpu::TextureView,
}

impl ViewportTargets {
    pub(super) fn aspect(&self) -> f32 {
        self.width as f32 / self.height as f32
    }
}

/// Shared camera uniform buffer, layout, and bind group read by lines, plain meshes, and forward world passes.
pub(super) struct CameraUniformGpu {
    pub buffer: wgpu::Buffer,
    pub bgl: Arc<wgpu::BindGroupLayout>,
    pub bind_group: wgpu::BindGroup,
}

/// Depth-tested and always-in-front line overlay pipelines and vertex buffer.
pub(super) struct LineOverlayGpu {
    pub pipeline: wgpu::RenderPipeline,
    pub front_pipeline: wgpu::RenderPipeline,
    pub buffer: Option<wgpu::Buffer>,
    pub count: u32,
    /// How many of the lines, at the end of the buffer, draw over everything else.
    pub in_front: u32,
    pub capacity: u64,
}

/// Plain (non-game-shader) mesh render pipelines, material bind group layout, fallback texture, and current draws.
pub(super) struct PlainPipelines {
    pub solid: wgpu::RenderPipeline,
    pub material: wgpu::RenderPipeline,
    /// The material's translucent texels, drawn after every opaque one and writing no depth.
    pub material_blend: wgpu::RenderPipeline,
    /// The material of a mesh whose texture is a normal map.
    pub bump: wgpu::RenderPipeline,
    pub channel: wgpu::RenderPipeline,
    pub material_bgl: Arc<wgpu::BindGroupLayout>,
    pub fallback_material_bg: Arc<wgpu::BindGroup>,
    pub fallback_material_bytes: u64,
    pub meshes: Vec<MeshDraw>,
}

/// GTA VI meshlet scene and sky parameters drawn when Shaded renders a GTA VI drawable.
#[derive(Default)]
pub(super) struct Gta6GpuState {
    /// A GTA VI model drawn by its own mesh and pixel programs, which Shaded draws in place of `game_scene` where there is one.
    pub scene: Option<crate::game_shaders::meshlets::MeshletScene>,
    pub sky: crate::game_shaders::meshlets::Sky,
}

/// The game's deferred passes for the drawable Shaded shows, with the G-buffer they write and read.
pub(super) struct DeferredFrame {
    pub passes: crate::game_shaders::deferred::FramePasses,
    pub gbuffer: crate::game_shaders::deferred::GBuffer,
    pub depth: crate::game_shaders::deferred::DepthViews,
    /// Where the light is summed before it is mapped to the screen.
    pub hdr: wgpu::TextureView,
    /// Where the light is mapped to before the game's anti-aliasing draws it to the screen.
    pub ldr: wgpu::TextureView,
    /// The map of the sky that surfaces reflect, and the revision of the day it shows.
    pub reflection: crate::game_shaders::deferred::ReflectionTarget,
    pub reflection_of: Option<u64>,
    /// Whether the targets were made again since the scene read them.
    pub stale: bool,
    /// A copy of the lit frame that water reads behind itself, made when a scene holds water and made again with the targets.
    pub refraction: Option<wgpu::TextureView>,
    /// Where the second colour the water fog pass writes goes, which nothing reads; made with the copy.
    pub fog_sink: Option<wgpu::TextureView>,
}

/// The pipeline caches built for the deferred scenes, for the next to take.
#[derive(Default)]
pub(super) struct DeferredPipelines {
    pub gbuffer: crate::game_shaders::mesh::PipelineCache,
    pub blended: crate::game_shaders::mesh::PipelineCache,
    pub shadow: crate::game_shaders::mesh::PipelineCache,
    pub fog: crate::game_shaders::mesh::PipelineCache,
}

impl DeferredPipelines {
    pub(super) fn forget_textures(&mut self) {
        for cache in [
            &mut self.gbuffer,
            &mut self.blended,
            &mut self.shadow,
            &mut self.fog,
        ] {
            cache.forget_textures();
        }
    }

    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pack: &crate::game_shaders::pack::GamePack,
        hdr: wgpu::TextureFormat,
        surfaces: &[(
            crate::game_shaders::mesh::Surface,
            crate::game_shaders::mesh::Material,
        )],
    ) -> crate::game_shaders::deferred::DeferredScene {
        let mut caches = (
            std::mem::take(&mut self.gbuffer),
            std::mem::take(&mut self.blended),
            std::mem::take(&mut self.shadow),
            std::mem::take(&mut self.fog),
        );
        let scene = crate::game_shaders::deferred::DeferredScene::prepare(
            device,
            queue,
            pack,
            &mut caches,
            hdr,
            surfaces,
        );
        (self.gbuffer, self.blended, self.shadow, self.fog) = caches;
        scene
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn taking(taken: crate::game_shaders::states::Taken) -> Self {
        use crate::game_shaders::mesh::PipelineCache;
        Self {
            gbuffer: PipelineCache::taking(taken),
            blended: PipelineCache::taking(taken),
            shadow: PipelineCache::taking(taken),
            fog: PipelineCache::taking(taken),
        }
    }
}

/// Deferred G-buffer frame targets, prepared deferred scene, refraction tracking, and pipeline caches.
#[derive(Default)]
pub(super) struct DeferredResources {
    /// The scene drawn by the game's deferred passes, which Shaded draws in place of `game_scene` where there is one.
    pub frame: Option<DeferredFrame>,
    pub scene: Option<crate::game_shaders::deferred::DeferredScene>,
    /// Whether the deferred scene holds water, which reads a copy of the frame behind it and so is prepared again when the targets are made anew.
    pub refracts: bool,
    pub refraction_stale: bool,
    pub pipelines: DeferredPipelines,
}

/// Sun, ambient, plain key light, shadow toggle, dynamic light collections, and coronas.
pub(super) struct SceneLighting {
    /// The sun's colour and the ambient light the game's passes are lit by.
    pub game_light: (Vec3, Vec3),
    /// The way towards the sun the game's passes are lit from; over the camera's shoulder where none is set.
    pub game_sun: Option<Vec3>,
    /// The way towards the key light of the plain modes, and its strength.
    pub key_light: (Vec3, f32),
    /// Whether the sun's shadow is cast and received by the game's passes.
    pub shadows: bool,
    /// The lights the particles give, which light what the frame draws.
    pub point_lights: Vec<crate::game_shaders::point_lights::PointLight>,
    pub spot_lights: Vec<crate::game_shaders::spot_lights::SpotLight>,
    pub capsule_lights: Vec<crate::game_shaders::capsule_lights::CapsuleLight>,
    pub distant_lights: (
        crate::game_shaders::distant_lights::SpriteLook,
        Arc<[crate::game_shaders::distant_lights::DistantLight]>,
    ),
    /// The coronas of the lights, and how the pass reads the depth about each; none draws no corona.
    pub coronas: Option<(crate::CoronaLook, Vec<crate::Corona>)>,
    /// The lights of a world's models and maps, which light a Shaded frame of it beside the particles'.
    pub world_lights: crate::world::WorldLights,
}

impl Default for SceneLighting {
    fn default() -> Self {
        let day = crate::game_shaders::engine::EngineConstants::default();
        Self {
            game_light: (day.sun_colour, day.ambient),
            game_sun: None,
            key_light: (KEY_LIGHT_TOWARDS, KEY_LIGHT_STRENGTH),
            shadows: true,
            point_lights: Vec::new(),
            spot_lights: Vec::new(),
            capsule_lights: Vec::new(),
            distant_lights: Default::default(),
            coronas: None,
            world_lights: Default::default(),
        }
    }
}

/// Time-of-day, clock, sky/water textures, fog volumes, and clear background colour.
pub(super) struct EnvironmentState {
    /// The seconds of the game's clock a frame of the game's programs is fed.
    pub game_seconds: Option<f32>,
    /// Whether the game's own sky is drawn where nothing else is, in place of the background colour.
    pub sky_background: bool,
    /// The moment of the day the game's passes are lit by, which takes the place of the sun and the ambient light above.
    pub day: Option<crate::game_shaders::lighting::Day>,
    /// How many days have been set, so that what depends on the day knows it has changed.
    pub day_revision: u64,
    pub fog_volumes: Vec<crate::game_shaders::fog_volumes::FogVolume>,
    /// The stars and the face of the moon the install gives, which a sky background draws at night.
    pub sky_textures: crate::game_shaders::dome::SkyTextures,
    /// The ripples and the foam of the game's water.
    pub water_textures: crate::game_shaders::water::WaterTextures,
    /// What the colour target is cleared to before anything is drawn.
    pub background: wgpu::Color,
}

impl Default for EnvironmentState {
    fn default() -> Self {
        Self {
            game_seconds: None,
            sky_background: false,
            day: None,
            day_revision: 0,
            fog_volumes: Vec::new(),
            sky_textures: Default::default(),
            water_textures: Default::default(),
            background: CLEAR_COLOR,
        }
    }
}

/// Game-shader particle passes and their prepared sprite, trail, and model batches.
#[derive(Default)]
pub(super) struct ParticleGpuState {
    /// The sprites, trails and models of the particle batches drawn with the game's own passes; none where there is no pack.
    pub game: Option<crate::particle_game::GameParticles>,
    pub sprites: Vec<crate::particles::ParticleBatch>,
    pub trails: Vec<crate::trails::TrailBatch>,
    pub models: Vec<crate::particle_models::ModelBatch>,
}

/// Bone matrices of the active animation pose for game-shader skinned passes.
#[derive(Default)]
pub(super) struct SkinningState {
    /// The skin matrices of the pose the skinned surfaces of the game's passes are drawn in, by bone of the skeleton; none draws them at rest.
    pub matrices: Vec<Mat4>,
}

impl SkinningState {
    /// The skin matrices of the pose, one for each bone of `palette`; none where there is no pose or no skinned surface.
    pub(super) fn posed_bones(&self, palette: &[u16]) -> Option<Vec<Mat4>> {
        if self.matrices.is_empty() || palette.is_empty() {
            return None;
        }
        Some(
            palette
                .iter()
                .map(|bone| {
                    self.matrices
                        .get(usize::from(*bone))
                        .copied()
                        .unwrap_or(Mat4::IDENTITY)
                })
                .collect(),
        )
    }
}
