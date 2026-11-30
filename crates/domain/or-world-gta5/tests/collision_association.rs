//! Which polygons of the bounds under an object are proposed as the object's own, on bounds built by
//! hand: a box building on a flat floor, one with a floor of its own, one that shares a wall, a fence
//! post, a building turned forty-five degrees, a bound placed by a transform, and the ground asked for.

use std::sync::Arc;

use glam::{Affine3A, Vec3};
use or_io::gta5::{PhBoundAny, PhPolygon};
use or_world::collision::{
    associate, Association, AssociationOptions, BoundCollider, CollisionSet, LeafAssociation,
    OrientedBox, Reason, BOX_SLACK, GROUND_STEP, SHARED_CORNER,
};
use or_world_gta5::collision::OfBound;

#[path = "support/bounds.rs"]
mod bounds;

/// The floor reaches this far either way, in cells of [`CELL`].
const FLOOR_REACH: f32 = 30.0;
const CELL: f32 = 5.0;
/// The building's box in its own space: ten metres by eight, four tall, standing on its origin.
const BB_MIN: Vec3 = Vec3::ZERO;
const BB_MAX: Vec3 = Vec3::new(10.0, 8.0, 4.0);

/// A mesh under construction: polygons are numbered in the order they are added.
#[derive(Default)]
struct Town {
    positions: Vec<Vec3>,
    triangles: Vec<[u16; 3]>,
    primitives: Vec<PhPolygon>,
}

impl Town {
    fn vertex(&mut self, p: Vec3) -> u16 {
        self.positions.push(p);
        (self.positions.len() - 1) as u16
    }

    /// Adds a triangle and says which polygon it is.
    fn triangle(&mut self, corners: [Vec3; 3]) -> u32 {
        let named = corners.map(|p| self.vertex(p));
        self.triangles.push(named);
        (self.triangles.len() - 1) as u32
    }

    /// Adds the two triangles of a rectangle, `a b c d` around it.
    fn quad(&mut self, [a, b, c, d]: [Vec3; 4]) -> [u32; 2] {
        [self.triangle([a, b, c]), self.triangle([a, c, d])]
    }

    /// A level floor at `z` in cells, as far as [`FLOOR_REACH`], each cell the triangle `a b c` and then `a c d`; the polygons it added.
    fn floor(&mut self, z: f32) -> Vec<u32> {
        self.slope(z, 0.0)
    }

    /// [`Town::floor`] that rises `rise` for each metre along x, from `z` over the origin.
    fn slope(&mut self, z: f32, rise: f32) -> Vec<u32> {
        let cells = (2.0 * FLOOR_REACH / CELL) as i32;
        let mut added = Vec::new();
        for i in 0..cells {
            for j in 0..cells {
                let (x, y) = (
                    -FLOOR_REACH + i as f32 * CELL,
                    -FLOOR_REACH + j as f32 * CELL,
                );
                let at = |x: f32, y: f32| Vec3::new(x, y, z + rise * x);
                let [a, b, c, d] = [
                    at(x, y),
                    at(x + CELL, y),
                    at(x + CELL, y + CELL),
                    at(x, y + CELL),
                ];
                // ⚠ Every other cell is wound to face down: which way a triangle is wound is not which way is up.
                if (i + j) % 2 == 0 {
                    added.extend(self.quad([a, b, c, d]));
                } else {
                    added.extend([self.triangle([a, c, b]), self.triangle([a, d, c])]);
                }
            }
        }
        added
    }

    /// The upright wall from `from` to `to` on the ground, `foot` to `top` high, placed by `place`.
    fn wall(
        &mut self,
        place: Affine3A,
        from: [f32; 2],
        to: [f32; 2],
        foot: f32,
        top: f32,
    ) -> [u32; 2] {
        let at = |p: [f32; 2], z: f32| place.transform_point3(Vec3::new(p[0], p[1], z));
        self.quad([at(from, foot), at(to, foot), at(to, top), at(from, top)])
    }

    /// The level rectangle of the building's plan at `z`, placed by `place`.
    fn slab(&mut self, place: Affine3A, z: f32) -> [u32; 2] {
        let at = |x: f32, y: f32| place.transform_point3(Vec3::new(x, y, z));
        self.quad([
            at(BB_MIN.x, BB_MIN.y),
            at(BB_MAX.x, BB_MIN.y),
            at(BB_MAX.x, BB_MAX.y),
            at(BB_MIN.x, BB_MAX.y),
        ])
    }

    /// The four walls and the roof of the building, placed by `place`; the polygons they are.
    fn building(&mut self, place: Affine3A) -> Vec<u32> {
        let (lo, hi) = (BB_MIN, BB_MAX);
        let mut own = Vec::new();
        for (from, to) in [
            ([lo.x, lo.y], [hi.x, lo.y]),
            ([hi.x, lo.y], [hi.x, hi.y]),
            ([hi.x, hi.y], [lo.x, hi.y]),
            ([lo.x, hi.y], [lo.x, lo.y]),
        ] {
            own.extend(self.wall(place, from, to, lo.z, hi.z));
        }
        own.extend(self.slab(place, hi.z));
        own
    }

    fn bound(self) -> PhBoundAny {
        let mut g = bounds::geometry(&self.positions, &self.triangles, Vec::new(), &[], &[]);
        g.polygons.extend(self.primitives);
        PhBoundAny::PhBoundGeometry(g)
    }
}

fn set_of(bound: PhBoundAny, place: Affine3A) -> CollisionSet<&'static str> {
    let collider = BoundCollider::new(&bound).expect("a bound built by hand is whole");
    let mut set = CollisionSet::new();
    set.add("area", Arc::new(collider), place)
        .expect("a placement");
    set
}

/// The building's box under `place`.
fn object(place: Affine3A) -> OrientedBox {
    let (_, rotation, position) = place.to_scale_rotation_translation();
    OrientedBox::placed(BB_MIN, BB_MAX, position, rotation, Vec3::ONE)
}

const AS_THE_RULE_HAS_IT: AssociationOptions = AssociationOptions { take_ground: false };

/// The one leaf of the one bound of an answer.
fn leaf<'a>(answer: &'a Association<&'static str>) -> &'a LeafAssociation {
    assert!(answer.not_judged.is_none(), "{:?}", answer.not_judged);
    let [bound] = answer.bounds.as_slice() else {
        panic!(
            "one bound was placed, and {} are answered",
            answer.bounds.len()
        );
    };
    assert_eq!(bound.key, "area");
    let [leaf] = bound.leaves.as_slice() else {
        panic!("the bound is one geometry");
    };
    assert_eq!(leaf.leaf, 0);
    leaf
}

fn proposed(leaf: &LeafAssociation) -> Vec<u32> {
    leaf.proposed.iter().filter_map(|p| p.polygon).collect()
}

fn left_as_ground(leaf: &LeafAssociation) -> Vec<u32> {
    leaf.left
        .iter()
        .filter(|left| left.reason == Reason::Ground)
        .filter_map(|left| left.polygon)
        .collect()
}

/// The floor triangles a level rectangle from `lo` to `hi` reaches: those wholly in it and those it cuts.
///
/// By points and not by the axes the code under test parts shapes with: a triangle is in the rectangle when its corners are, and
/// reaches it when a point of a grid over the rectangle, finer than the slack, lies in the triangle.
fn floor_under(lo: [f32; 2], hi: [f32; 2]) -> (Vec<u32>, Vec<u32>) {
    const STEP: f32 = 0.02;
    const { assert!(STEP < BOX_SLACK / 2.0) };
    let cells = (2.0 * FLOOR_REACH / CELL) as i32;
    let steps = |a: usize| ((hi[a] - lo[a]) / STEP).ceil() as i32;
    let grid: Vec<[f32; 2]> = (0..=steps(0))
        .flat_map(|i| {
            (0..=steps(1)).map(move |j| {
                [
                    (lo[0] + i as f32 * STEP).min(hi[0]),
                    (lo[1] + j as f32 * STEP).min(hi[1]),
                ]
            })
        })
        .collect();
    let side = |p: [f32; 2], a: [f32; 2], b: [f32; 2]| {
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    let holds = |[a, b, c]: [[f32; 2]; 3], p: [f32; 2]| {
        let turns = [side(p, a, b), side(p, b, c), side(p, c, a)];
        turns.iter().all(|t| *t >= 0.0) || turns.iter().all(|t| *t <= 0.0)
    };
    let (mut held, mut cut) = (Vec::new(), Vec::new());
    for i in 0..cells {
        for j in 0..cells {
            let (x, y) = (
                -FLOOR_REACH + i as f32 * CELL,
                -FLOOR_REACH + j as f32 * CELL,
            );
            let [a, b, c, d] = [[x, y], [x + CELL, y], [x + CELL, y + CELL], [x, y + CELL]];
            // Before the grid is walked: most of the floor is nowhere near the rectangle.
            if x > hi[0] || x + CELL < lo[0] || y > hi[1] || y + CELL < lo[1] {
                continue;
            }
            for (k, triangle) in [[a, b, c], [a, c, d]].into_iter().enumerate() {
                let polygon = (2 * (i * cells + j)) as u32 + k as u32;
                let within = triangle
                    .iter()
                    .all(|p| (0..2).all(|a| p[a] >= lo[a] && p[a] <= hi[a]));
                if within {
                    held.push(polygon);
                } else if grid.iter().any(|p| holds(triangle, *p)) {
                    cut.push(polygon);
                }
            }
        }
    }
    (held, cut)
}

#[test]
fn a_box_building_on_a_flat_floor_gives_its_walls_and_its_roof_and_keeps_the_floor() {
    let mut town = Town::default();
    let floor = town.floor(0.0);
    let own = town.building(Affine3A::IDENTITY);
    let set = set_of(town.bound(), Affine3A::IDENTITY);

    let answer = associate(&set, &object(Affine3A::IDENTITY), &AS_THE_RULE_HAS_IT);
    assert_eq!(answer.height, BB_MAX.z - BB_MIN.z);
    let leaf = leaf(&answer);
    assert_eq!(proposed(leaf), own, "the four walls and the roof");
    assert!(
        leaf.proposed.iter().all(|p| p.share.is_none()),
        "each wholly in the box"
    );

    // The floor under the building, in cells the box holds whole and cells it cuts, is left as ground; the floor around it is not
    // reached, so nothing is said of it.
    let grown = |by: f32| {
        (
            [BB_MIN.x - by, BB_MIN.y - by],
            [BB_MAX.x + by, BB_MAX.y + by],
        )
    };
    let (lo, hi) = grown(BOX_SLACK);
    let (held, cut) = floor_under(lo, hi);
    assert!(
        !held.is_empty() && !cut.is_empty(),
        "the box holds floor and cuts floor"
    );
    let mut under: Vec<u32> = held.iter().chain(&cut).copied().collect();
    under.sort_unstable();
    assert_eq!(left_as_ground(leaf), under);
    assert_eq!(leaf.left.len(), under.len(), "and nothing else is left");
    for left in &leaf.left {
        let polygon = left.polygon.expect("a polygon of a geometry");
        assert_eq!(left.cut, cut.contains(&polygon), "polygon {polygon}");
    }
    assert!(
        under.len() < floor.len(),
        "the floor goes on around the box"
    );
    assert_eq!(answer.proposed(), own.len());
    assert_eq!(answer.left(), under.len());
}

#[test]
fn a_floor_of_the_buildings_own_goes_with_it_once_its_walls_reach_under_it_by_more_than_a_step() {
    // What the rule does of a floor raised above the ground: the walls stand on the ground, so their foot is the ground's height, and
    // a floor higher above it than the step is the building's and is proposed; one within the step is ground and stays.
    let with_floor_at = |z: f32| {
        let mut town = Town::default();
        town.floor(0.0);
        let own = town.building(Affine3A::IDENTITY);
        let raised = town.slab(Affine3A::IDENTITY, z);
        let set = set_of(town.bound(), Affine3A::IDENTITY);
        let answer = associate(&set, &object(Affine3A::IDENTITY), &AS_THE_RULE_HAS_IT);
        let leaf = leaf(&answer).clone();
        (own, raised, leaf)
    };

    let (own, raised, leaf) = with_floor_at(GROUND_STEP * 2.0);
    let mut both = own.clone();
    both.extend(raised);
    assert_eq!(proposed(&leaf), both, "the raised floor is the building's");
    assert!(raised.iter().all(|p| !left_as_ground(&leaf).contains(p)));

    let (own, raised, leaf) = with_floor_at(GROUND_STEP * 0.8);
    assert_eq!(proposed(&leaf), own, "a floor within the step stays");
    assert!(raised.iter().all(|p| left_as_ground(&leaf).contains(p)));

    // The ground under either floor stays, whichever the floor is.
    let (held, _) = floor_under([BB_MIN.x, BB_MIN.y], [BB_MAX.x, BB_MAX.y]);
    assert!(held.iter().all(|p| left_as_ground(&leaf).contains(p)));
}

#[test]
fn the_ground_uphill_of_a_building_on_a_slope_is_left_with_the_ground_downhill() {
    // Fifteen degrees: the ground is at the foot of the walls on the low side of the box and more than two metres up them on the
    // high side, where the walls go on under it.
    let rise = 15f32.to_radians().tan();
    let mut town = Town::default();
    town.slope(0.0, rise);
    let own = town.building(Affine3A::IDENTITY);
    let set = set_of(town.bound(), Affine3A::IDENTITY);
    let answer = associate(&set, &object(Affine3A::IDENTITY), &AS_THE_RULE_HAS_IT);
    let leaf = leaf(&answer);
    assert!(rise * BB_MAX.x > BB_MIN.z + 8.0 * GROUND_STEP && rise * BB_MAX.x < BB_MAX.z);
    assert_eq!(
        proposed(leaf),
        own,
        "the four walls and the roof, and no ground"
    );
    let (held, cut) = floor_under(
        [BB_MIN.x - BOX_SLACK, BB_MIN.y - BOX_SLACK],
        [BB_MAX.x + BOX_SLACK, BB_MAX.y + BOX_SLACK],
    );
    assert!(!held.is_empty() && !cut.is_empty());
    let mut under: Vec<u32> = held.iter().chain(&cut).copied().collect();
    under.sort_unstable();
    assert_eq!(
        left_as_ground(leaf),
        under,
        "the slope under the box, high and low"
    );
    assert_eq!(leaf.left.len(), under.len());
}

#[test]
fn a_level_surface_that_goes_on_past_the_box_is_left_and_one_that_ends_in_it_goes() {
    let mut town = Town::default();
    town.floor(0.0);
    let own = town.building(Affine3A::IDENTITY);
    // A deck two metres up that crosses the building from far on one side to far on the other, in cells two metres long.
    let (span, width, up) = (2.0, [3.0, 5.0], 2.0);
    let mut deck = Vec::new();
    let mut inside = Vec::new();
    for k in -10..15 {
        let x = k as f32 * span;
        // Every other cell is stored four millimetres aside, as a second bound would store it: its corners are still its neighbours'.
        let aside = if k % 2 == 0 { 0.0 } else { 0.004 };
        assert!(aside < SHARED_CORNER);
        let cell = town.quad([
            Vec3::new(x, width[0] + aside, up),
            Vec3::new(x + span, width[0] + aside, up),
            Vec3::new(x + span, width[1] + aside, up),
            Vec3::new(x, width[1] + aside, up),
        ]);
        if x >= BB_MIN.x && x + span <= BB_MAX.x {
            inside.extend(cell);
        }
        deck.extend(cell);
    }
    assert_eq!(
        inside.len(),
        10,
        "five cells of the deck are wholly in the box"
    );
    // A landing at the same height that ends inside the building, and shares no edge with the deck.
    let landing = town.quad([
        Vec3::new(1.0, 6.0, up),
        Vec3::new(3.0, 6.0, up),
        Vec3::new(3.0, 7.0, up),
        Vec3::new(1.0, 7.0, up),
    ]);
    let set = set_of(town.bound(), Affine3A::IDENTITY);
    let answer = associate(&set, &object(Affine3A::IDENTITY), &AS_THE_RULE_HAS_IT);
    let leaf = leaf(&answer);
    let mut both = own.clone();
    both.extend(landing);
    assert_eq!(proposed(leaf), both, "the building and its landing");
    let ground = left_as_ground(leaf);
    assert!(
        inside.iter().all(|p| ground.contains(p)),
        "the deck is not the building's, in the box or past it"
    );
    assert!(
        leaf.left
            .iter()
            .filter(|left| left.polygon.is_some_and(|p| deck.contains(&p)))
            .all(|left| left.reason == Reason::Ground),
        "and the cells the box cuts are left for the same reason"
    );

    // Asked for, the ground goes by its share as it did: the deck in the box with it.
    let answer = associate(
        &set,
        &object(Affine3A::IDENTITY),
        &AssociationOptions { take_ground: true },
    );
    let taken = proposed(self::leaf(&answer));
    assert!(inside.iter().all(|p| taken.contains(p)));
}

#[test]
fn a_roof_is_the_objects_at_a_shared_corner_and_ground_along_a_shared_edge() {
    let mut town = Town::default();
    town.floor(0.0);
    let own = town.building(Affine3A::IDENTITY);
    // The roof next door, as high, which touches the building's roof at the one corner the two have in common.
    let corner = BB_MAX;
    town.quad([
        corner,
        corner + Vec3::new(5.0, 0.0, 0.0),
        corner + Vec3::new(5.0, 5.0, 0.0),
        corner + Vec3::new(0.0, 5.0, 0.0),
    ]);
    let set = set_of(town.bound(), Affine3A::IDENTITY);
    let answer = associate(&set, &object(Affine3A::IDENTITY), &AS_THE_RULE_HAS_IT);
    assert_eq!(
        proposed(leaf(&answer)),
        own,
        "an edge is shared, or nothing is"
    );

    // ⚠ What the rule does of a terrace: a roof next door that is as high and shares the whole edge makes one surface of the two,
    // which goes on past the box, so the building's roof is left as ground with it.
    let mut town = Town::default();
    town.floor(0.0);
    let own = town.building(Affine3A::IDENTITY);
    town.quad([
        Vec3::new(BB_MAX.x, BB_MIN.y, BB_MAX.z),
        Vec3::new(BB_MAX.x + 5.0, BB_MIN.y, BB_MAX.z),
        Vec3::new(BB_MAX.x + 5.0, BB_MAX.y, BB_MAX.z),
        BB_MAX,
    ]);
    let set = set_of(town.bound(), Affine3A::IDENTITY);
    let answer = associate(&set, &object(Affine3A::IDENTITY), &AS_THE_RULE_HAS_IT);
    let leaf = leaf(&answer);
    assert_eq!(proposed(leaf), own[..8], "the four walls");
    assert!(own[8..].iter().all(|p| left_as_ground(leaf).contains(p)));
}
