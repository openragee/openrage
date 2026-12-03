pub(crate) mod gta6_bound;
pub(crate) mod gta6_bound_vertex;
pub(crate) mod gta6_collision_edit;
pub(crate) mod gta6_navmesh;
pub(crate) mod gta6_navmesh_delete;
pub(crate) mod gta6_navmesh_edit;
pub(crate) mod gta6_physics_edit;

/// Per-instance physics and navmesh caches owned by [`crate::state::gta6::session::Gta6Session`].
#[derive(Clone, Default)]
pub(crate) struct PhysicsSession {
    navmesh: gta6_navmesh::NavMeshCache,
    navmesh_delete: gta6_navmesh_delete::NavMeshDeleteCache,
    bound_reshape: gta6_physics_edit::bound_reshape::BoundReshapeCache,
}
