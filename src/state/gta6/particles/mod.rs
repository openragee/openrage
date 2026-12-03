pub(crate) mod gta6_particle_models;
pub(crate) mod gta6_particles;
pub(crate) mod gta6_particles_save;

/// Per-instance particle caches owned by [`crate::state::gta6::session::Gta6Session`].
#[derive(Clone, Default)]
pub struct ParticlesSession {
    models: gta6_particle_models::ParticleModelsCache,
    scanned: gta6_particles::ScannedParticlesCache,
    spawners: gta6_particles::spawners::SpawnersCache,
    sprites: gta6_particles::sprites::SpritesCache,
}
