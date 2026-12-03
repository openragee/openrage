pub(crate) mod gta6_map;
pub(crate) mod gta6_map_edit;
pub(crate) mod gta6_world;
pub(crate) mod gta6_world_edit;
pub(crate) mod gta6_world_fits;

/// Per-instance GTA VI world, map, and viewer state owned by
/// [`crate::state::gta6::session::Gta6Session`].
#[derive(Clone, Default)]
pub(crate) struct WorldSession {
    world: gta6_world::WorldCache,
    fill: gta6_world::fill::FillCache,
    viewer: gta6_world::worldview::ViewerCache,
    entity_job: gta6_map::entity::EntityJobCache,
    map: gta6_map::MapCache,
    links: gta6_map::links::LinksCache,
}
