//! What a world's host does on the device whichever session feeds it: its budgets, a mesh of the
//! store as the renderer draws it, a material made again when its map changes, and a frame's draws
//! handed to the renderer with the marks of what is picked.
//!
//! ⚠ What a title's world differs by stays with its bridge: how its models and textures arrive, how
//! its instances are culled and laid out, how large a map is asked for, and what is let go first.

use std::sync::Arc;

use or_renderer::game_shaders::store::{Store, Stored};
use or_renderer::world::{FedMaterial, WorldSurface};
use or_renderer::{WorldBucket, WorldDraw, WorldInstance, WorldMaterial, WorldMesh};

use super::budget::{colour_alone_set, memory_set, Budgets, MAPS_VARIABLE, MEMORY_VARIABLE};
use super::layout::{order, Order};
use super::RenderBridge;

impl RenderBridge {
    /// What the world may hold on this device and put there in a frame, worked out at the first frame of a world.
    // ponytail: wgpu 29's adapter states no size of memory, so the kept bytes are the fixed ones or those a person set; a size read from the backend goes here.
    pub(super) fn world_budgets(&mut self) -> Budgets {
        let limits = self.device.limits();
        *(self.world.budgets).get_or_insert_with(|| {
            let set = std::env::var(MEMORY_VARIABLE).ok();
            let maps = std::env::var(MAPS_VARIABLE).ok();
            Budgets {
                every_map: !colour_alone_set(maps.as_deref()),
                ..Budgets::of(&limits, memory_set(set.as_deref()))
            }
        })
    }
}

/// What a game's own programs draw a mesh with, and what tells one making of it from the next.
pub(super) type Fed = Option<(Arc<FedMaterial>, u64)>;

/// The mesh at `place` of `store` as the renderer draws it with `made`, and by a game's programs with `fed`, kept in `drawn` until either is made again, which `making` and the number beside `fed` count; `None` where its page is gone.
pub(super) fn drawn_mesh(
    store: &Store,
    place: &Stored,
    drawn: &mut Option<(Arc<WorldMesh>, (u64, u64))>,
    (made, making): (&WorldMaterial, u64),
    fed: &Fed,
) -> Option<Arc<WorldMesh>> {
    // A making of nought is no material of a game's: none is counted so.
    let with = (making, fed.as_ref().map_or(0, |(_, making)| *making));
    if drawn.as_ref().is_none_or(|(_, of)| *of != with) {
        let (vertices, indices) = store.buffers(place)?;
        let shared = WorldMesh::shared(
            vertices.clone(),
            indices.clone(),
            Arc::clone(store.layout(place)?),
            place.base_vertex as i32,
            place.first_index,
            place.indices,
            made.clone(),
        );
        let fed = fed.as_ref().map(|(fed, _)| Arc::clone(fed));
        // Meshes of one page of one layout draw from one pair of buffers.
        let page = (place.layout << 12) | (place.place.page & 0xfff);
        *drawn = Some((Arc::new(shared.fed_by(fed, page)), with));
    }
    drawn.as_ref().map(|(mesh, _)| Arc::clone(mesh))
}

/// What a material draws with, and what its colour map was when it was made.
pub(super) type Made = Option<(WorldMaterial, u64)>;

/// Make the material of `bucket` again where `made` was made with another map than the one that is `with` now: with `colour`, or with no map where it is `None`. `making` counts each making up, so that a mesh built with an earlier one is built again.
pub(super) fn make_again(
    bridge: (&or_renderer::ViewportRenderer, &wgpu::Device),
    (made, making): (&mut Made, &mut u64),
    bucket: WorldBucket,
    colour: Option<&wgpu::TextureView>,
    with: u64,
) {
    if made
        .as_ref()
        .is_some_and(|(_, made_with)| *made_with == with)
    {
        return;
    }
    let (renderer, device) = bridge;
    let surface = WorldSurface { bucket, colour };
    *made = Some((renderer.world_surface(device, &surface), with));
    *making += 1;
}

/// The renderer a frame is handed to, with the device it draws on.
pub(super) type On<'a> = (
    &'a mut or_renderer::ViewportRenderer,
    &'a wgpu::Device,
    &'a wgpu::Queue,
);

/// The draws of a frame as its bridge gathered them, each with what it is sorted by.
#[derive(Default)]
pub(super) struct Gathered {
    keyed: Vec<(Order, WorldDraw)>,
    /// The meshes of the runs that hold what is picked, which the overlay draws again.
    marked: Vec<(Arc<WorldMesh>, std::ops::Range<u32>)>,
}

impl Gathered {
    pub(super) fn with_room(runs: usize) -> Self {
        Self {
            keyed: Vec::with_capacity(runs),
            marked: Vec::new(),
        }
    }

    /// One more draw: `mesh`, which lies at `place` and draws in `bucket` with the material whose key is `material`, once for each of the instances `run` of the layout, the nearest of which stands `away`; marked where the run holds one of `picked`.
    pub(super) fn draw(
        &mut self,
        mesh: Arc<WorldMesh>,
        (bucket, material): (WorldBucket, usize),
        place: &Stored,
        (run, away): (std::ops::Range<u32>, f32),
        picked: &[u32],
    ) {
        if picked.iter().any(|at| run.contains(at)) {
            self.marked.push((Arc::clone(&mesh), run.clone()));
        }
        self.keyed.push((
            order(bucket, away, place, material),
            WorldDraw {
                mesh,
                instances: run,
            },
        ));
    }

    /// One more draw of `mesh`, which lies in buffers of its own, once for each of the instances `run`.
    pub(super) fn draw_alone(&mut self, mesh: Arc<WorldMesh>, run: std::ops::Range<u32>) {
        let material = mesh.material();
        let key = (material.bucket(), 0, (u32::MAX, u32::MAX), material.key());
        self.keyed.push((
            key,
            WorldDraw {
                mesh,
                instances: run,
            },
        ));
    }

    /// Hand the frame to the renderer: its draws in the order the renderer sends most of them together, over the instances `laid`, and the marks of the places `picked` of them. How many draws it handed.
    pub(super) fn hand(mut self, on: On<'_>, laid: &[WorldInstance], picked: &[u32]) -> usize {
        let (renderer, device, queue) = on;
        self.keyed.sort_unstable_by_key(|(key, _)| *key);
        let draws: Vec<WorldDraw> = self.keyed.into_iter().map(|(_, draw)| draw).collect();
        let count = draws.len();
        renderer.set_world(device, queue, laid, draws);
        let (instances, marks) = marks(laid, picked, &self.marked);
        renderer.set_world_picked(device, queue, &instances, marks);
        count
    }
}

/// Draw no world: the renderer lets go of the frame's instances and of the marks of a pick.
pub(super) fn hand_nothing((renderer, device, queue): On<'_>) {
    if renderer.has_world() {
        renderer.set_world(device, queue, &[], Vec::new());
    }
    renderer.set_world_picked(device, queue, &[], Vec::new());
}

/// What the overlay draws to mark a pick: each mesh of `drawn` once for each place of `picked` its run of `laid` holds, with the instances those draws place.
pub(super) fn marks(
    laid: &[WorldInstance],
    picked: &[u32],
    drawn: &[(Arc<WorldMesh>, std::ops::Range<u32>)],
) -> (Vec<WorldInstance>, Vec<WorldDraw>) {
    let (mut instances, mut draws) = (Vec::new(), Vec::new());
    for at in picked {
        let Some(instance) = laid.get(*at as usize) else {
            continue;
        };
        let place = instances.len() as u32;
        instances.push(*instance);
        for (mesh, _) in drawn.iter().filter(|(_, run)| run.contains(at)) {
            draws.push(WorldDraw {
                mesh: Arc::clone(mesh),
                instances: place..place + 1,
            });
        }
    }
    (instances, draws)
}
