//! A GTA VI cutscene's cast on the device, drawn with the world: each member's meshes in buffers of
//! their own, written again as its clip poses it, at one instance where its mover stands.

use std::sync::Arc;

use or_renderer::world::WorldSurface;
use or_renderer::{WorldBucket, WorldInstance, WorldMaterial, WorldMesh};

use super::RenderBridge;
use crate::state::gta6::cutscene::cast::CastDraw;

/// One member's meshes on the device, by the body they were made from.
struct Member {
    key: u64,
    revision: u64,
    /// Each mesh with the place of the upload it was made from.
    meshes: Vec<(usize, Arc<WorldMesh>)>,
}

/// The cast the world draws this frame.
#[derive(Default)]
pub(super) struct Cast {
    members: Vec<Member>,
    /// What every member is drawn with: white, its surface left unmapped.
    material: Option<WorldMaterial>,
    /// One a member, in its order.
    pub(super) instances: Vec<WorldInstance>,
    /// Counted up whenever a member comes, leaves or moves, so that the world is laid out again.
    pub(super) version: u64,
}

impl Cast {
    /// Each mesh with the place of the instance that draws it, among [`Self::instances`].
    pub(super) fn draws(&self) -> impl Iterator<Item = (&Arc<WorldMesh>, u32)> {
        (self.members.iter().enumerate())
            .flat_map(|(at, member)| member.meshes.iter().map(move |(_, mesh)| (mesh, at as u32)))
    }
}

impl RenderBridge {
    /// The cast the GTA VI world draws from the next frame on: each member's meshes, uploaded the
    /// first time its body is handed, written again when its revision moves, placed where it stands.
    pub fn set_world_cast(&mut self, cast: &[CastDraw<'_>]) {
        let device = &*self.device;
        let renderer = &self.renderer;
        let held = &mut self.world.gta6.cast;
        let material = held.material.get_or_insert_with(|| {
            let surface = WorldSurface {
                bucket: WorldBucket::Opaque,
                colour: None,
            };
            renderer.world_surface(device, &surface)
        });
        let mut before = std::mem::take(&mut held.members);
        let mut changed = before.len() != cast.len();
        for drawn in cast {
            let member = match before.iter().position(|m| m.key == drawn.key) {
                Some(at) => {
                    let member = before.swap_remove(at);
                    if member.revision != drawn.revision {
                        for (from, mesh) in &member.meshes {
                            if let Some(upload) = drawn.meshes.get(*from) {
                                mesh.write_vertices(&self.queue, &upload.vertices);
                            }
                        }
                    }
                    member
                }
                None => {
                    changed = true;
                    let meshes = (drawn.meshes.iter().enumerate())
                        .filter(|(_, m)| !m.indices.is_empty() && !m.vertices.is_empty())
                        .map(|(from, m)| {
                            let mesh =
                                WorldMesh::new(device, &m.vertices, &m.indices, material.clone());
                            (from, Arc::new(mesh))
                        })
                        .collect();
                    Member {
                        key: drawn.key,
                        revision: drawn.revision,
                        meshes,
                    }
                }
            };
            held.members.push(Member {
                revision: drawn.revision,
                ..member
            });
        }
        let instances: Vec<WorldInstance> = (cast.iter())
            .map(|drawn| WorldInstance::of(drawn.place, [1.0; 4]))
            .collect();
        let moved = bytemuck::cast_slice::<_, u8>(&instances)
            != bytemuck::cast_slice::<_, u8>(&held.instances);
        if changed || moved {
            held.instances = instances;
            held.version += 1;
        }
    }
}
