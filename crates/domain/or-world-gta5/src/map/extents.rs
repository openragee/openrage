//! Recomputing the four extents a `.ymap` stores.
//!
//! The engine streams a map by its `streamingExtents` and culls it by its
//! `entitiesExtents`, so an edit that moves an entity outside them produces a
//! file that loads and renders nothing.
//!
//! ⚠ **The entity half is exact and the streaming half is not.** An
//! entity's contribution is its archetype box, scaled, rotated and
//! translated — arithmetic with one right answer. What a *streaming* box
//! adds beyond that differs per content kind and the published reference
//! marks several of its margins as guesses, so [`Extents::streaming`] is
//! offered as a proposal and [`agreement`] is how far it is from what the
//! game shipped, not a claim to have reproduced it.

use glam::{Quat, Vec3};
use or_io::meta::typed::CMapData;
pub use or_world::aabb::agreement;
use or_world::{transform, Aabb};

use crate::archetypes::ArchetypeIndex;
use crate::map_data::{self, GrassBatch, MapData};
use crate::transform::Placement;

/// What a recomputation produced, and how much of it it could see.
#[derive(Debug, Clone, Copy)]
pub struct Extents {
    pub entities: Aabb,
    pub streaming: Aabb,
    /// Entities whose archetype the index could not resolve.
    pub unresolved: usize,
    /// Entities placed using a resolved archetype box.
    pub resolved: usize,
}

impl Extents {
    /// Whether every entity contributed a real box.
    ///
    /// ⚠ A map with one unresolved archetype has extents that are a lower
    /// bound, not an answer, and nothing downstream should compare them.
    pub fn is_complete(&self) -> bool {
        self.unresolved == 0
    }
}

struct ExtentAccumulator<'a> {
    index: &'a ArchetypeIndex,
    entities: Aabb,
    streaming: Aabb,
    unresolved: usize,
    resolved: usize,
}

impl<'a> ExtentAccumulator<'a> {
    fn new(index: &'a ArchetypeIndex) -> Self {
        Self {
            index,
            entities: Aabb::default(),
            streaming: Aabb::default(),
            unresolved: 0,
            resolved: 0,
        }
    }

    fn add_entity(
        &mut self,
        archetype: u32,
        lod_dist: f32,
        position: Vec3,
        rotation: Quat,
        scale: Vec3,
    ) {
        let Some(bounds) = self.index.bounds_of(archetype) else {
            self.unresolved += 1;
            return;
        };
        self.resolved += 1;

        let mut lod_dist = lod_dist;
        if lod_dist <= 0.0 {
            lod_dist = self.index.lod_dist_of(archetype).unwrap_or(0.0);
        }

        for corner in
            transform::placed_corners(bounds.min * scale, bounds.max * scale, rotation, position)
        {
            self.entities.add_point(corner);
        }
        // ⚠ By the size of the scale: an entity mirrored by a scale below nought is drawn as far as one that is not.
        let spread = lod_dist / scale.abs().max_element().max(f32::MIN_POSITIVE);
        for corner in transform::placed_corners(
            (bounds.min - spread) * scale,
            (bounds.max + spread) * scale,
            rotation,
            position,
        ) {
            self.streaming.add_point(corner);
        }
    }

    fn add_grass_batch(&mut self, batch: GrassBatch<'_>) {
        if let Some((min, max)) = batch.bounds() {
            self.entities.add_box(min, max);
            let lod = batch.lod_dist();
            self.streaming.add_box(min - lod, max + lod);
        }
    }

    fn add_car_generator(&mut self, position: Vec3, length: f32) {
        self.entities.add_box(position - length, position + length);
        self.streaming
            .add_box(position - length * 2.0, position + length * 2.0);
    }

    fn add_box_occluder(&mut self, centre: Vec3, size: Vec3) {
        let half = size.length() * 0.5;
        self.entities.add_box(centre - half, centre + half);
        self.streaming.add_box(centre - half, centre + half);
    }

    fn add_occlude_model(&mut self, min: Vec3, max: Vec3) {
        self.entities.add_box(min, max);
        self.streaming.add_box(min, max);
    }

    fn finish(self) -> Extents {
        Extents {
            entities: self.entities,
            streaming: self.streaming,
            unresolved: self.unresolved,
            resolved: self.resolved,
        }
    }
}

/// Recompute both extents for a map, using `index` for archetype bounds.
pub fn compute(map: &MapData<'_>, index: &ArchetypeIndex) -> Extents {
    let mut acc = ExtentAccumulator::new(index);

    for entity in map.entities() {
        acc.add_entity(
            entity.archetype(),
            entity.lod_dist(),
            entity.position(),
            entity.rotation(),
            entity.scale(),
        );
    }
    for batch in map.grass_batches() {
        acc.add_grass_batch(batch);
    }
    for generator in map.car_generators() {
        if let Some(position) = generator.position() {
            acc.add_car_generator(position, generator.perpendicular_length());
        }
    }
    for occluder in map.box_occluders() {
        acc.add_box_occluder(occluder.centre, occluder.size);
    }
    for (min, max) in map.occlude_model_bounds() {
        acc.add_occlude_model(min, max);
    }

    acc.finish()
}

/// Recompute both extents for a typed [`CMapData`], using the same math as [`compute`].
pub fn compute_typed(map: &CMapData, index: &ArchetypeIndex) -> Extents {
    let vec3 = |v: or_io::decl::Vec3| Vec3::new(v.x, v.y, v.z);
    let mut acc = ExtentAccumulator::new(index);

    for entity in &map.entities {
        let placement = match entity.as_mlo_instance() {
            Some(_) => Placement::InteriorInstance,
            None => Placement::Entity,
        };
        let rotation = placement.rotation_of([
            entity.rotation.x,
            entity.rotation.y,
            entity.rotation.z,
            entity.rotation.w,
        ]);
        acc.add_entity(
            entity.archetype_name.hash,
            entity.lod_dist,
            vec3(entity.position),
            rotation,
            transform::scale_of(entity.scale_xy, entity.scale_z),
        );
    }
    for batch in map_data::grass_batches_of_typed(map) {
        acc.add_grass_batch(batch);
    }
    for generator in &map.car_generators {
        acc.add_car_generator(vec3(generator.position), generator.perpendicular_length);
    }
    for occluder in &map.box_occluders {
        let centre = Vec3::new(
            f32::from(occluder.i_center_x) * 0.25,
            f32::from(occluder.i_center_y) * 0.25,
            f32::from(occluder.i_center_z) * 0.25,
        );
        let size = Vec3::new(
            f32::from(occluder.i_length) * 0.25,
            f32::from(occluder.i_width) * 0.25,
            f32::from(occluder.i_height) * 0.25,
        );
        acc.add_box_occluder(centre, size);
    }
    for model in &map.occlude_models {
        acc.add_occlude_model(vec3(model.bmin), vec3(model.bmax));
    }

    acc.finish()
}
