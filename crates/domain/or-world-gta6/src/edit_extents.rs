//! A scanned GTA VI map's stored extents grown to hold an entity placed, as GTA V's placement grows
//! its map's: `entitiesExtents` over the archetype's box as placed, `streamingExtents` over the
//! origin give or take the stream distance. Neither shrinks. Where the box or the distance is not
//! known, its extents grow to hold the entity's position only.

use glam::Vec3;
use or_io::gta6::map::{Aabb, Archetype, Entity};
use or_io::hash::literal_string_hash as lit;
use or_io::meta::binary::hash_index::default_hash_index;
use or_io::meta::{MetaInstance, Value};
use or_world::transform::Pose;

const ENTITIES_MIN: u32 = lit(b"entitiesExtentsMin");
const ENTITIES_MAX: u32 = lit(b"entitiesExtentsMax");
const STREAMING_MIN: u32 = lit(b"streamingExtentsMin");
const STREAMING_MAX: u32 = lit(b"streamingExtentsMax");

fn get(tree: &MetaInstance, member: u32) -> Option<[f32; 3]> {
    let _names = or_io::meta::binary::hash_index::title_names();
    match tree.get(&default_hash_index().name_or_literal(member))? {
        Value::Vec3(v) => Some(*v),
        _ => None,
    }
}

/// The `entitiesExtents` and `streamingExtents` a map's tree holds; `None` where it lacks one.
pub fn extents_of(tree: &MetaInstance) -> Option<(Aabb, Aabb)> {
    let entities = Aabb {
        min: get(tree, ENTITIES_MIN)?,
        max: get(tree, ENTITIES_MAX)?,
    };
    let streaming = Aabb {
        min: get(tree, STREAMING_MIN)?,
        max: get(tree, STREAMING_MAX)?,
    };
    Some((entities, streaming))
}

/// The root members that change, with their values, for `entities` and `streaming` to hold `e` of archetype `a` placed at `pose`, and whether one grew to hold the position only because the archetype's box or the stream distance is not known.
pub fn grown(
    (entities, streaming): (Aabb, Aabb),
    e: &Entity,
    a: Option<&Archetype>,
    pose: Pose,
) -> (Vec<(u32, Value)>, bool) {
    let mut out = Vec::new();
    let mut position_only = false;
    let at = [pose.position];
    match a {
        Some(a) => {
            let scale = or_world::transform::scale_of(pose.scale_xy, pose.scale_z);
            let corners = or_world::transform::placed_corners(
                Vec3::from(a.bb_min) * scale,
                Vec3::from(a.bb_max) * scale,
                pose.rotation.normalize(),
                pose.position,
            );
            hold(&mut out, entities, &corners, [ENTITIES_MIN, ENTITIES_MAX]);
        }
        None => position_only |= hold(&mut out, entities, &at, [ENTITIES_MIN, ENTITIES_MAX]),
    }
    // −1 is where the archetype's distance applies.
    let reach = match (e.lod_dist < 0.0, a) {
        (false, _) => Some(e.lod_dist),
        (true, Some(a)) => Some(a.lod_dist),
        (true, None) => None,
    };
    match reach.filter(|d| d.is_finite() && *d >= 0.0) {
        Some(d) => {
            let d = Vec3::splat(d);
            let points = [pose.position - d, pose.position + d];
            hold(&mut out, streaming, &points, [STREAMING_MIN, STREAMING_MAX]);
        }
        None => position_only |= hold(&mut out, streaming, &at, [STREAMING_MIN, STREAMING_MAX]),
    }
    (out, position_only)
}

/// `held` grown over `points`, each corner that moves pushed as the member it is; whether one moved.
fn hold(out: &mut Vec<(u32, Value)>, held: Aabb, points: &[Vec3], [min, max]: [u32; 2]) -> bool {
    let (was_lo, was_hi) = (Vec3::from(held.min), Vec3::from(held.max));
    let (lo, hi) = (points.iter()).fold((was_lo, was_hi), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
    if lo != was_lo {
        out.push((min, Value::Vec3(lo.to_array())));
    }
    if hi != was_hi {
        out.push((max, Value::Vec3(hi.to_array())));
    }
    lo != was_lo || hi != was_hi
}
