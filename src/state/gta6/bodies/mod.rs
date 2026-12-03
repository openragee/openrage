use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use or_io::container::rpf::Rpf9Role;
use or_io::gta5::shaders::shader_defs::ShaderDefinitions;

pub(crate) mod gta6_meta_save;
pub(crate) mod gta6_other_bodies;
pub(crate) mod gta6_other_bodies_save;
pub(crate) mod gta6_resource;
pub(crate) mod gta6_resource_save;
pub(crate) mod gta6_save;

#[derive(Default)]
pub(super) struct EffectsCache {
    pub(super) loaded_from: Option<Option<PathBuf>>,
    pub(super) defs: Option<ShaderDefinitions>,
}

#[derive(Default)]
pub(super) struct KeptState {
    pub(super) started_for: Option<Option<PathBuf>>,
    pub(super) loaded_for: Option<Option<PathBuf>>,
}

/// Per-session GTA VI effect database, learned counter and kept-file load state.
#[derive(Clone, Default)]
pub(super) struct EffectsSession {
    pub(super) effects: Arc<Mutex<EffectsCache>>,
    pub(super) learned: Arc<AtomicU64>,
    pub(super) kept_state: Arc<Mutex<KeptState>>,
}

/// Per-instance body, effect, save-cipher and MoVE-network caches owned by
/// [`crate::state::gta6::session::Gta6Session`].
#[derive(Clone, Default)]
pub(crate) struct BodiesSession {
    pub(super) effects: EffectsSession,
    save: gta6_save::SaveCipherCache,
    outlines: gta6_other_bodies::nodes::OutlinesCache,
}

/// The role's name, or that it is not known.
pub(crate) fn role_name(role: Option<Rpf9Role>) -> &'static str {
    match role {
        Some(Rpf9Role::Bound) => tr!("bound"),
        Some(Rpf9Role::Drawable) => tr!("drawable"),
        Some(Rpf9Role::Dictionary) => tr!("dictionary"),
        Some(Rpf9Role::DrawableWithBound) => tr!("fragment"),
        Some(Rpf9Role::NavMesh) => tr!("navigation mesh"),
        Some(Rpf9Role::NavOctree) => tr!("navigation octree"),
        Some(Rpf9Role::AccelerationStructure) => tr!("acceleration structure"),
        Some(Rpf9Role::Cloth) => tr!("cloth"),
        Some(Rpf9Role::MorphTarget) => tr!("morph target"),
        Some(Rpf9Role::VertexBuffers) => tr!("vertex buffers"),
        Some(Rpf9Role::KeyedBlob) => tr!("keyed blob"),
        Some(Rpf9Role::KeyedBlobDescriptor) => tr!("keyed-blob descriptor"),
        Some(Rpf9Role::AssetIndex) => tr!("asset index"),
        Some(Rpf9Role::NeighbourTable) => tr!("neighbour table"),
        Some(Rpf9Role::ParticleEffects) => tr!("particle effects"),
        None => tr!("not known"),
    }
}
