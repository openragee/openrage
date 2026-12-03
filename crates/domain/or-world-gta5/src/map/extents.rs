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

pub use or_world::aabb::agreement;
use or_world::Aabb;

use crate::archetypes::ArchetypeIndex;
use crate::map_data::MapData;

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

/// Recompute both extents for a map, using `index` for archetype bounds.
pub fn compute(map: &MapData<'_>, index: &ArchetypeIndex) -> Extents {
    let mut entities = Aabb::default();
    let mut streaming = Aabb::default();
    let mut unresolved = 0;
    let mut resolved = 0;

    for entity in map.entities() {
        let Some(bounds) = index.bounds_of(entity.archetype()) else {
            unresolved += 1;
            continue;
        };
        resolved += 1;

        let mut lod_dist = entity.lod_dist();
        if lod_dist <= 0.0 {
            lod_dist = index.lod_dist_of(entity.archetype()).unwrap_or(0.0);
        }

        for corner in entity.place(bounds.min, bounds.max) {
            entities.add_point(corner);
        }
        // ⚠ By the size of the scale: an entity mirrored by a scale below nought is drawn as far as one that is not.
        let spread = lod_dist / entity.scale().abs().max_element().max(f32::MIN_POSITIVE);
        for corner in entity.place(bounds.min - spread, bounds.max + spread) {
            streaming.add_point(corner);
        }
    }

    for batch in map.grass_batches() {
        if let Some((min, max)) = batch.bounds() {
            entities.add_box(min, max);
            let lod = batch.lod_dist();
            streaming.add_box(min - lod, max + lod);
        }
    }

    for generator in map.car_generators() {
        let Some(position) = generator.position() else {
            continue;
        };
        let length = generator.perpendicular_length();
        entities.add_box(position - length, position + length);
        streaming.add_box(position - length * 2.0, position + length * 2.0);
    }

    for occluder in map.box_occluders() {
        let half = occluder.size.length() * 0.5;
        entities.add_box(occluder.centre - half, occluder.centre + half);
        streaming.add_box(occluder.centre - half, occluder.centre + half);
    }

    for (min, max) in map.occlude_model_bounds() {
        entities.add_box(min, max);
        streaming.add_box(min, max);
    }

    Extents {
        entities,
        streaming,
        unresolved,
        resolved,
    }
}
