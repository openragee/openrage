//! Cohesive per-pipeline state sub-structs owned by [`super::RenderBridge`].

use std::sync::Arc;

use or_renderer::game_shaders::pack::GamePack;
use or_renderer::{LineVertex, MeshDraw, OrbitCamera, ShadingMode};

use super::game_shaders::GameSceneReport;
use super::{CameraInputs, LinesCacheKey, MeshCacheKey};
use crate::render::meshes::MeshUpload;
use crate::state::DocumentId;

/// Camera, shading mode, sizing, presentation handle, and device-health state for the viewport.
pub(super) struct FrameState {
    /// The active document's camera as of the last `end_frame`; the state owns it.
    pub camera: OrbitCamera,
    pub inputs: CameraInputs,
    pub mode: ShadingMode,
    pub desired_size: (u32, u32),
    pub visible: bool,
    pub texture_id: Option<egui::TextureId>,
    /// The view of the frame egui was last handed.
    pub shown: Option<wgpu::TextureView>,
    pub material_bgl: Arc<wgpu::BindGroupLayout>,
    /// What the device came from, which `with_instance` gives for wgpu to count its objects through.
    pub instance: Option<wgpu::Instance>,
    /// Set once the device is lost: nothing drawn on it after that is seen.
    pub lost: Arc<std::sync::atomic::AtomicBool>,
}

/// Cached document lines, meshes, CPU skinning scratch buffers, material textures, and invalidation keys.
pub(super) struct DocumentMeshCache {
    pub lines: Vec<LineVertex>,
    /// How many of `lines`, at their end, are bones and what plugins draw, which draw in front of the meshes.
    pub bone_lines: usize,
    pub cached_doc_lines: Vec<LineVertex>,
    pub doc_lines_key: Option<LinesCacheKey>,
    pub mesh_draws: Vec<MeshDraw>,
    pub mesh_uploads: Vec<MeshUpload>,
    pub mesh_key: Option<MeshCacheKey>,
    pub offered_channels: Vec<crate::render::debug_channel::DebugChannel>,
    /// What the last mesh build's palette retarget did, for a panel to report.
    pub palette_retarget: Option<or_anim::PaletteRetarget>,
    pub skin_positions: Vec<[f32; 3]>,
    pub skin_normals: Vec<[f32; 3]>,
    /// The `skin_revision` of the pose `mesh_uploads` hold.
    pub skinned_revision: Option<u64>,
    pub gpu_textures: crate::render::gpu_budget::GpuTextures<Arc<wgpu::BindGroup>>,
    /// Decoded Material-view texture-pack maps cached for this bridge.
    pub material_maps: super::material_maps::MaterialMapsCache,
    /// The maps of open packs a worker still read when the meshes were last built without them.
    pub maps_waiting: Vec<(u64, bool)>,
    /// The bytes of those maps the build of the meshes uploaded so far.
    pub maps_uploaded: usize,
    pub cache_doc: Option<DocumentId>,
    pub cache_selected_entry: Option<u32>,
    pub texture_report: crate::state::TextureResolutionReport,
}

impl DocumentMeshCache {
    pub(super) fn new() -> Self {
        Self {
            lines: Vec::new(),
            bone_lines: 0,
            cached_doc_lines: Vec::new(),
            doc_lines_key: None,
            mesh_draws: Vec::new(),
            mesh_uploads: Vec::new(),
            mesh_key: None,
            offered_channels: Vec::new(),
            palette_retarget: None,
            skin_positions: Vec::new(),
            skin_normals: Vec::new(),
            skinned_revision: None,
            gpu_textures: crate::render::gpu_budget::GpuTextures::new(
                crate::state::DEFAULT_GPU_TEXTURE_MIB as usize * 1024 * 1024,
            ),
            material_maps: super::material_maps::MaterialMapsCache::default(),
            maps_waiting: Vec::new(),
            maps_uploaded: 0,
            cache_doc: None,
            cache_selected_entry: None,
            texture_report: Default::default(),
        }
    }
}

/// GTA V game-shader pack, prepared scene/skin/day invalidation keys, decoded textures, and pipeline cache.
#[derive(Default)]
pub(super) struct GameSceneCache {
    /// The game's shaders as a SPIR-V pack, which `ShadingMode::Shaded` draws with.
    pub pack: Option<Arc<GamePack>>,
    pub pack_epoch: u64,
    /// What the scene the viewport holds was prepared from.
    pub key: Option<MeshCacheKey>,
    /// The pose the game's passes hold: its number and how many bones it has.
    pub skin_key: Option<(u64, usize)>,
    /// The textures the last game scene was made from, as decoded for it.
    pub decoded: crate::render::game_scene::DecodedTextures,
    pub report: Option<GameSceneReport>,
    /// The pipelines of the game's passes built for this pack and this viewport, kept across the scenes an edit makes again.
    pub pipelines: or_renderer::game_shaders::mesh::PipelineCache,
    /// The revision of the sky maps the renderer holds, which the install load moves when it reads them.
    pub sky_textures_of: u64,
    /// What the day the renderer holds was worked out from: the install's timecycle, the hour and the weather.
    pub day_key: Option<(usize, u32, u32, crate::state::drivers::WeatherState)>,
    /// What the day of a world drawn by the game's own programs was worked out for: the install's timecycle, the session's hour and its weather.
    pub world_day_key: Option<(usize, u32, u64)>,
    /// Last GTA VI sky computed from the install's timecycle tables.
    pub gta6_sky_cache: super::day::Gta6SkyCache,
}

/// GTA VI meshlet async pipeline build, late-map binding, session caches, and per-draw overrides.
pub(crate) struct Gta6MeshletState {
    /// How the active GTA VI drawable's own mesh and pixel programs came out: the surfaces they
    /// draw and the bindings left at nought, or why it draws without them; `None` where they
    /// were not tried.
    pub(super) own: Option<Result<crate::render::gta6_shaded::Own, String>>,
    /// The passes of GTA VI's own programs built so far, kept across the models opened.
    pub(super) pipelines: or_renderer::game_shaders::meshlets::MeshletPipelines,
    /// The active GTA VI drawable while a worker still builds a pass of its own programs: asked
    /// for again each frame, and the surfaces of that pass drawn as Material until then.
    pub(super) building: Option<or_renderer::gta6::meshlets::Meshlets>,
    /// Whether a worker still decodes a map of the active GTA VI drawable: its surfaces draw with
    /// the blank texel there, and it is read again once a map comes in.
    pub(super) decoding: bool,
    /// The maps a worker still decodes for the active GTA VI drawable's surfaces the pack's passes
    /// draw: they are prepared again once all are in.
    pub(super) fallback: Vec<u64>,
    /// The GTA VI drawable Shaded was last asked for, since when, and whether its own programs
    /// have drawn a surface of it since, and every surface they draw: how long a model takes to
    /// each is said once.
    pub(super) since: Option<(DocumentId, std::time::Instant, bool, bool)>,
    /// What came of the active GTA VI drawable's maps since Shaded was asked for it.
    pub(super) maps: super::gta6_late_maps::LateMaps,
    /// Whether the graphics device sits on a hardware adapter rather than a software fallback.
    pub(crate) hardware_adapter: bool,
    /// Explicit per-draw overrides (paint, finish, beside parts, ped pose, hair, skin preset, studio).
    pub(crate) overrides: or_renderer::gta6::overrides::Gta6DrawOverrides,
    /// Per-bridge meshlet session state (awaited programs, device-lost effects, decoded textures).
    pub(crate) session: or_renderer::gta6::meshlets::MeshletSession,
    /// Per-bridge GTA VI deferred lighting and tone-mapping pass state.
    pub(crate) frame_light: or_renderer::gta6::frame_light::FrameLightState,
    /// Per-bridge GTA VI traced sun-mask state.
    pub(crate) trace: or_renderer::gta6::trace::TraceState<crate::render::gta6_trace::Of>,
    /// Cached bounding box of the last measured GTA VI drawable.
    pub(super) shaded_cache: crate::render::gta6_shaded::ShadedCache,
    /// Cached 512×512 terrain layer slices keyed by source image address.
    pub(super) terrain_cache: or_renderer::gta6::terrain::TerrainCache,
}

impl Gta6MeshletState {
    pub(super) fn new() -> Self {
        Self {
            own: None,
            pipelines: super::game_shaders::gta6_pipelines(),
            building: None,
            decoding: false,
            fallback: Vec::new(),
            since: None,
            maps: Default::default(),
            hardware_adapter: false,
            overrides: Default::default(),
            session: Default::default(),
            frame_light: Default::default(),
            trace: Default::default(),
            shaded_cache: Default::default(),
            terrain_cache: Default::default(),
        }
    }

    pub(super) fn clear_scene(&mut self) {
        self.own = None;
        self.building = None;
        self.decoding = false;
        self.fallback.clear();
    }
}

/// Dressed-ped draw key, uploaded diffuse bind groups, and poseable mesh/wireframe state.
#[derive(Default)]
pub(super) struct DressedPedGpu {
    /// What the draws are, when they are the dressed ped's and not a document's.
    pub key: Option<u64>,
    /// The bind group of each texture the dressed ped is drawn with, by the id its pixels were given.
    pub textures: std::collections::HashMap<u64, Arc<wgpu::BindGroup>>,
    /// What the dressed ped's draws are made of, which a pose rewrites and the wireframe view draws.
    pub held: super::dressed::Held,
}

/// Particle texture and model mesh caches owned by the viewport bridge.
pub(super) struct ParticleGpuCache {
    pub textures: crate::render::particles::ParticleTextureCache,
    pub model_meshes: crate::render::particle_models::ParticleModelMeshCache,
}

impl ParticleGpuCache {
    pub(super) fn new() -> Self {
        Self {
            textures: crate::render::particles::ParticleTextureCache::new(),
            model_meshes: crate::render::particle_models::ParticleModelMeshCache::new(),
        }
    }
}

/// Offscreen thumbnail renderer and reusable photo readback staging buffers.
pub(super) struct PhotoCaptureState {
    pub thumbnails: crate::render::thumbnails::ThumbnailRenderer,
    /// Reusable staging buffers for headless photo readbacks `(px, primary, secondary)`.
    pub readback: Option<(u32, wgpu::Buffer, wgpu::Buffer)>,
}

impl PhotoCaptureState {
    pub(super) fn new(colour_format: wgpu::TextureFormat) -> Self {
        Self {
            thumbnails: crate::render::thumbnails::ThumbnailRenderer::new(colour_format),
            readback: None,
        }
    }
}
