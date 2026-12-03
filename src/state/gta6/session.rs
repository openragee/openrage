//! Per-`AppState` owned session state for GTA VI subsystems.
//!
//! Each domain holds `Arc`-backed interior-mutable stores so background worker threads and
//! `&AppState` callers operate on the owning `AppState`'s isolated session rather than
//! process-global mutable statics.

use std::ops::Deref;
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct Gta6SessionInner {
    pub(crate) anim: super::anim::AnimSession,
    pub(crate) audio: super::audio::AudioSession,
    pub(crate) bodies: super::bodies::BodiesSession,
    pub(crate) drawable: super::drawable::DrawableSession,
    pub(crate) particles: super::particles::ParticlesSession,
    pub(crate) physics: super::physics::PhysicsSession,
    pub(crate) textures: super::textures::TexturesSession,
    pub(crate) modding: super::modding::ModdingSession,
    pub(crate) install: super::install::InstallSession,
    pub(crate) world: super::world::WorldSession,
    pub(crate) rpf9: crate::state::rpf::Rpf9Session,
    pub(crate) ttpf: crate::state::ttpf_document::TtpfSession,
    pub(crate) script: crate::state::document::gta6_script::ScriptSession,
}

#[derive(Clone, Default)]
pub(crate) struct Gta6Session(Arc<Gta6SessionInner>);

impl Deref for Gta6Session {
    type Target = Gta6SessionInner;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
