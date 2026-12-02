//! The pick every title's world is clicked through: a ray against the instances of a selection,
//! each by the triangles of its model where they are in hand and by its sphere where they are
//! not, and what the world says of the instance the ray meets first.
//!
//! ⚠ A model in hand is found by its own box and never by its instance's sphere: a title may
//! state a sphere about where the instance stands, which does not hold a model drawn off its origin.

use std::collections::HashMap;

use glam::{Affine3A, Quat, Vec3, Vec3A};

use crate::contract::{NodeName, WorldError};
use crate::driver::Driver;
use crate::model::{interior_of_key, AssetKey, Instances, MapId};
use crate::streaming::{Level, NodeId};

/// The radius an instance that states a smaller one is taken to have where its level is chosen, in metres.
// ⚠ The plain pass's: with another, the triangles tested are not those of the level drawn.
const LEAST_RADIUS: f32 = 1.0;
/// The shortest direction, along one axis, a ray is taken to move along that axis by.
const LEVEL: f32 = 1e-12;

/// A ray from a point along a unit vector.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    pub direction: Vec3,
}

impl Ray {
    /// The ray from `origin` along `along`; `None` where either is no number or `along` has no length.
    pub fn along(origin: Vec3, along: Vec3) -> Option<Self> {
        let direction = along.try_normalize().filter(|_| origin.is_finite())?;
        Some(Self { origin, direction })
    }
}

/// One level of a model as triangles in the model's own space, its meshes one after another.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShapeLod {
    /// It draws while the camera is nearer than this, in metres.
    pub until: f32,
    positions: Vec<Vec3>,
    /// Three a triangle.
    indices: Vec<u32>,
    /// The lowest corner and the highest of its positions; `None` while it holds none.
    bounds: Option<(Vec3, Vec3)>,
}

impl ShapeLod {
    /// No mesh yet, drawn while the camera is nearer than `until` metres.
    pub fn until(until: f32) -> Self {
        Self {
            until,
            ..Self::default()
        }
    }

    /// Add one mesh: a triangle that names a vertex the mesh does not hold is left out, as is one of a position that is no number.
    pub fn push(&mut self, positions: impl IntoIterator<Item = Vec3>, indices: &[u32]) {
        let first = self.positions.len();
        self.positions.extend(positions);
        let Ok(base) = u32::try_from(first) else {
            self.positions.truncate(first);
            return;
        };
        let own = &self.positions[first..];
        for triangle in indices.as_chunks::<3>().0 {
            let corners = triangle.map(|at| own.get(at as usize).filter(|p| p.is_finite()));
            let [Some(a), Some(b), Some(c)] = corners else {
                continue;
            };
            let (low, high) = (a.min(*b).min(*c), a.max(*b).max(*c));
            self.bounds = Some(match self.bounds {
                Some((min, max)) => (min.min(low), max.max(high)),
                None => (low, high),
            });
            self.indices.extend(triangle.map(|at| base + at));
        }
    }

    /// How many triangles it holds.
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }

    /// How far along the ray from `origin` along `direction`, both in the model's space, its nearest triangle is met.
    fn meet(&self, origin: Vec3, direction: Vec3) -> Option<f32> {
        let mut nearest: Option<f32> = None;
        for triangle in self.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|at| self.positions[at as usize]);
            let Some(at) = triangle_met(origin, direction, a, b, c) else {
                continue;
            };
            if nearest.is_none_or(|best| at < best) {
                nearest = Some(at);
            }
        }
        nearest
    }
}

/// A model as the triangles a pick tests, the most detailed level first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shape {
    pub lods: Vec<ShapeLod>,
}

impl Shape {
    /// The level drawn `away` metres from the camera: the first that draws that far, and past the last, the last.
    fn drawn_at(&self, away: f32) -> Option<&ShapeLod> {
        let drawn = self.lods.iter().find(|lod| away < lod.until);
        drawn.or(self.lods.last())
    }

    /// The bytes its positions and indices take.
    pub fn bytes(&self) -> u64 {
        let of = |lod: &ShapeLod| {
            lod.positions.len() * std::mem::size_of::<Vec3>()
                + lod.indices.len() * std::mem::size_of::<u32>()
        };
        self.lods.iter().map(of).sum::<usize>() as u64
    }
}

/// What a pick tests an instance of a model by.
#[derive(Debug, Clone, Copy)]
pub enum PickShape<'a> {
    /// The model's triangles, which are in hand.
    Mesh(&'a Shape),
    /// The sphere the instance states.
    Sphere,
    /// Nothing: the model is not drawn, so a click cannot mean it.
    Unseen,
}

/// What a ray met an instance by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitSource {
    Triangles,
    Sphere,
}

/// The instance a ray meets first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    /// Its place among the instances.
    pub at: usize,
    pub node: NodeId,
    /// Metres from the ray's origin.
    pub distance: f32,
    pub by: HitSource,
}

/// How far along the ray from `origin` along `direction` the triangle `a`, `b`, `c` is met, from either side.
fn triangle_met(origin: Vec3, direction: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let (ab, ac) = (b - a, c - a);
    let p = direction.cross(ac);
    let det = ab.dot(p);
    // A triangle seen edge on, or one of no area, is met nowhere.
    if det.abs() <= f32::MIN_POSITIVE {
        return None;
    }
    let from = origin - a;
    let u = from.dot(p) / det;
    let q = from.cross(ab);
    let v = direction.dot(q) / det;
    if u < 0.0 || v < 0.0 || u + v > 1.0 {
        return None;
    }
    let at = ac.dot(q) / det;
    (at >= 0.0).then_some(at)
}

/// How far along the ray from `origin` along `direction` the box from `min` to `max` is entered; 0 from inside it.
fn box_entered(origin: Vec3, direction: Vec3, (min, max): (Vec3, Vec3)) -> Option<f32> {
    let (mut enter, mut leave) = (0.0f32, f32::INFINITY);
    for axis in 0..3 {
        let (o, d) = (origin[axis], direction[axis]);
        if d.abs() < LEVEL {
            if o < min[axis] || o > max[axis] {
                return None;
            }
            continue;
        }
        let (a, b) = ((min[axis] - o) / d, (max[axis] - o) / d);
        enter = enter.max(a.min(b));
        leave = leave.min(a.max(b));
    }
    (enter <= leave).then_some(enter)
}

/// How far along `ray` the sphere `sphere` is met: where the ray enters it, and from inside it, where it leaves.
// ⚠ From inside, the far side: a sphere about the eye would otherwise be met before everything.
fn sphere_met(ray: &Ray, sphere: [f32; 4]) -> Option<f32> {
    let to = Vec3::new(sphere[0], sphere[1], sphere[2]) - ray.origin;
    let along = to.dot(ray.direction);
    let off = to.length_squared() - along * along;
    let half = (sphere[3] * sphere[3] - off).max(0.0).sqrt();
    if sphere[3] <= 0.0 || off > sphere[3] * sphere[3] || along + half < 0.0 {
        return None;
    }
    Some(match along - half {
        enters if enters >= 0.0 => enters,
        _ => along + half,
    })
}

/// The rows of an instance as a transform.
fn affine_of(rows: &[[f32; 4]; 3]) -> Affine3A {
    let column = |at: usize| Vec3A::new(rows[0][at], rows[1][at], rows[2][at]);
    Affine3A::from_cols(column(0), column(1), column(2), column(3))
}

/// An instance a ray may meet: how far along the ray it may first be met, its place, and for a model in hand its level with the ray's origin and direction in the model's space.
type Near<'a> = (f32, usize, Option<(&'a ShapeLod, Vec3, Vec3)>);

/// The instance of `instances` that `ray` meets first, each tested as `shaped` says its model is; `None` where it meets none.
pub fn pick<'a>(
    ray: &Ray,
    instances: &Instances,
    shaped: impl Fn(AssetKey) -> PickShape<'a>,
) -> Option<RayHit> {
    pick_named(ray, instances, shaped, |_| true)
}

/// [`pick`] among the instances whose node `named` says the world names: one it names none for, an instance of a list, is passed through, so what stands behind it is met.
pub fn pick_named<'a>(
    ray: &Ray,
    instances: &Instances,
    shaped: impl Fn(AssetKey) -> PickShape<'a>,
    named: impl Fn(NodeId) -> bool,
) -> Option<RayHit> {
    // Asked once a node: a list lays out thousands of instances of one.
    let mut asked: HashMap<NodeId, bool> = HashMap::new();
    let mut near: Vec<Near<'_>> = Vec::new();
    for at in 0..instances.len() {
        // An instance wholly faded out draws nothing.
        if instances.fade[at] == 0.0 {
            continue;
        }
        let Some(model) = instances.model_of(at) else {
            continue;
        };
        let sphere = instances.sphere[at];
        match shaped(model) {
            PickShape::Unseen => {}
            PickShape::Sphere => {
                if let Some(met) = sphere_met(ray, sphere) {
                    near.push((met, at, None));
                }
            }
            PickShape::Mesh(shape) => {
                let centre = Vec3::new(sphere[0], sphere[1], sphere[2]);
                let away = (centre.distance(ray.origin) - sphere[3].max(LEAST_RADIUS)).max(0.0);
                let Some((lod, bounds)) =
                    (shape.drawn_at(away)).and_then(|lod| lod.bounds.map(|bounds| (lod, bounds)))
                else {
                    continue;
                };
                let to_model = affine_of(&instances.rows[at]).inverse();
                // An instance scaled to nothing has no way back to its model's space.
                if !to_model.is_finite() {
                    continue;
                }
                // ⚠ The direction is left as long as the transform makes it, so a distance along
                // the ray in the model's space is the distance in the world.
                let origin = to_model.transform_point3(ray.origin);
                let direction = to_model.transform_vector3(ray.direction);
                if let Some(entered) = box_entered(origin, direction, bounds) {
                    near.push((entered, at, Some((lod, origin, direction))));
                }
            }
        }
    }
    near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut best: Option<RayHit> = None;
    for (entered, at, mesh) in near {
        // Nothing entered past the nearest thing met is met before it.
        if best.is_some_and(|best| best.distance <= entered) {
            break;
        }
        let met = match mesh {
            None => Some((entered, HitSource::Sphere)),
            Some((lod, origin, direction)) => {
                (lod.meet(origin, direction)).map(|at| (at, HitSource::Triangles))
            }
        };
        let Some((distance, by)) = met else { continue };
        if best.is_none_or(|best| distance < best.distance)
            && *(asked.entry(instances.node[at])).or_insert_with(|| named(instances.node[at]))
        {
            best = Some(RayHit {
                at,
                node: instances.node[at],
                distance,
                by,
            });
        }
    }
    best
}

/// One instance a pick met, with what the world says of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Picked {
    pub node: NodeId,
    /// The map that holds it, or the one that places the interior it stands in.
    pub map: MapId,
    pub name: NodeName,
    pub model: AssetKey,
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    /// Its sphere in the world: the centre, then the radius.
    pub sphere: [f32; 4],
    pub level: Level,
    /// How opaque it draws, to 1 either side of nought: below nought it fades out for its children.
    pub fade: f32,
    /// The node that draws in its place from afar, with its name where its body is in the forest.
    pub parent: Option<(NodeId, Option<NodeName>)>,
    /// Metres from the ray's origin to where it was met.
    pub distance: f32,
    pub by: HitSource,
    /// The other instances of its model that stand exactly where it does, each by its name: a title's files may place one thing twice.
    pub twins: Vec<NodeName>,
}

/// What the world `driver` streams says of the instance `met` of `instances`; an error where its node left the forest, or where the world states no pick.
pub fn describe(
    driver: &Driver<'_>,
    instances: &Instances,
    met: &RayHit,
) -> Result<Picked, WorldError> {
    let gone = WorldError::Lacks("node of that place in the forest");
    let (node, at) = (met.node, met.at);
    let (Some(rows), Some(model), Some(stands)) = (
        instances.rows.get(at),
        instances.model_of(at),
        driver.node(node),
    ) else {
        return Err(gone);
    };
    let map = (MapId::of_key(node.0))
        .or_else(|| interior_of_key(node.0).map(|(map, _)| map))
        .ok_or(gone)?;
    let (scale, rotation, position) = affine_of(rows).to_scale_rotation_translation();
    let parent = stands.parent.map(|parent| {
        let id = (parent.map, parent.node);
        (id, driver.name(id).ok())
    });
    // ⚠ By the rows as they are stored: two files that state one placement state the same numbers.
    let same = |other: &usize| {
        *other != at
            && instances.model[*other] == instances.model[at]
            && instances.rows[*other] == *rows
    };
    let twins = (0..instances.len())
        .filter(same)
        .filter_map(|other| driver.name(instances.node[other]).ok())
        .collect();
    Ok(Picked {
        node,
        map,
        name: driver.name(node)?,
        model,
        position,
        rotation,
        scale,
        sphere: instances.sphere[at],
        level: stands.level,
        fade: instances.fade[at],
        parent,
        distance: met.distance,
        by: met.by,
        twins,
    })
}

#[cfg(test)]
#[path = "pick_tests.rs"]
mod tests;
