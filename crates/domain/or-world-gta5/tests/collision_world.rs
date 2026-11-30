//! Bounds placed in a set and asked in world space: the ground under a point, what a box holds
//! of a bound, the keys and the placing transforms, and the bounds that are refused.

use std::sync::Arc;

use glam::{Affine3A, Vec3};
use or_io::gta5::{PhBoundAny, PhBoundGeometry};
use or_world::collision::{BoundCollider, CollisionError, CollisionSet, GroundProbe};
use or_world_gta5::collision::OfBound;

#[path = "support/bounds.rs"]
mod bounds;
use bounds::Dice;

fn collider(bound: &PhBoundAny) -> Arc<BoundCollider> {
    Arc::new(BoundCollider::new(bound).expect("a bound built by hand is whole"))
}

fn set_of(bounds: Vec<(&'static str, PhBoundAny, Affine3A)>) -> CollisionSet<&'static str> {
    let mut set = CollisionSet::new();
    for (key, bound, place) in bounds {
        set.add(key, collider(&bound), place).expect("a placement");
    }
    set
}

fn refusal(bound: &PhBoundAny) -> CollisionError {
    BoundCollider::new(bound).expect_err("a bound that names what it does not hold")
}

fn floor_triangle() -> PhBoundGeometry {
    bounds::geometry(
        &[
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
            Vec3::new(0.0, 4.0, 0.0),
            Vec3::new(1.0, 1.0, 1.0),
        ],
        &[[0, 1, 2]],
        Vec::new(),
        &[0x11, 0x22],
        &[1],
    )
}

#[test]
fn a_bound_of_sizes_and_places_that_are_no_numbers_is_refused() {
    let number =
        |bound: &PhBoundAny| matches!(refusal(bound), CollisionError::Number { leaf: 0, .. });

    let mut g = floor_triangle();
    g.un_quantize_factor.x = f32::NAN;
    assert!(number(&PhBoundAny::PhBoundGeometry(g)));
    let mut g = floor_triangle();
    g.bounding_box_center.z = f32::INFINITY;
    assert!(number(&PhBoundAny::PhBoundGeometry(g)));
    // ⚠ Corners past what a number holds beside one in place: the least and the greatest of
    // the three pass over what is no number, so their box alone says nothing is wrong.
    let lost = |polygon: Option<or_io::gta5::PhPolygon>| {
        let mut g = floor_triangle();
        g.un_quantize_factor.x = f32::MAX;
        for (vertex, x) in [(0, -2), (1, 0), (2, -2), (3, 0)] {
            g.compressed_vertices[vertex].x = x;
        }
        if let Some(polygon) = polygon {
            g.polygons = vec![polygon];
        }
        PhBoundAny::PhBoundGeometry(g)
    };
    assert!(number(&lost(None)), "a triangle with two corners lost");
    assert!(
        number(&lost(Some(bounds::capsule_primitive([1, 0], 0.5)))),
        "a capsule with one end lost"
    );
    // The same vertices with the lost ones left out make a bound that is whole.
    assert!(BoundCollider::new(&lost(Some(bounds::capsule_primitive([1, 3], 0.5)))).is_ok());
    let mut g = floor_triangle();
    g.polygons.push(bounds::sphere_primitive(3, -0.5));
    g.poly_mat_index_list.push(0);
    assert!(number(&PhBoundAny::PhBoundGeometry(g)));
    let mut g = floor_triangle();
    g.polygons.push(bounds::capsule_primitive([0, 3], f32::NAN));
    g.poly_mat_index_list.push(0);
    assert!(number(&PhBoundAny::PhBoundGeometry(g)));
    // A sphere in its place and of no end: every number it states is one, and its reach is not.
    let mut g = floor_triangle();
    g.polygons.push(bounds::sphere_primitive(3, f32::INFINITY));
    g.poly_mat_index_list.push(0);
    assert!(number(&PhBoundAny::PhBoundGeometry(g)));

    assert!(number(&bounds::sphere(Vec3::ZERO, -1.0, 0)));
    assert!(number(&bounds::sphere(
        Vec3::new(f32::NAN, 0.0, 0.0),
        1.0,
        0
    )));
    // A capsule whose radius around its centroid is less than its own radius.
    assert!(number(&bounds::capsule(Vec3::ZERO, 0.5, -0.75, 0)));
    // A box whose minimum is past its maximum.
    assert!(number(&bounds::boxed(
        Vec3::splat(1.0),
        Vec3::splat(-1.0),
        0
    )));
    assert!(number(&bounds::cylinder(Vec3::ZERO, -0.5, 1.0, 0)));
    // A cylinder whose box runs backwards along its axis.
    assert!(number(&bounds::cylinder(Vec3::ZERO, 0.5, -1.0, 0)));
    // ⚠ A cylinder is as wide as the wider of its box's two widths, and one of them is no
    // number: the wider of the two would be the other.
    let mut post = bounds::cylinder(Vec3::ZERO, 0.5, 1.0, 0);
    if let PhBoundAny::PhBoundCylinder(c) = &mut post {
        c.base.bounding_box_max_xyz_margin_w.x = f32::NAN;
    }
    assert!(number(&post));
    // A disc whose margin is no number states no thickness, where one of no margin states its box's.
    let mut plate = bounds::disc(Vec3::ZERO, 2.0, 0.1, 0.1, 0);
    if let PhBoundAny::PhBoundDisc(d) = &mut plate {
        d.base.bounding_box_max_xyz_margin_w.w = f32::NAN;
    }
    assert!(number(&plate));
    assert!(number(&bounds::disc(
        Vec3::ZERO,
        f32::INFINITY,
        0.1,
        0.1,
        0
    )));
}

/// ⚠ A point the ground query answered lies a rounding either side of the plane it was found on, and the probe of a second ask
/// with no rise starts at the point itself.
#[test]
fn the_ground_asked_at_the_height_it_answered_with_no_rise_is_the_same_ground() {
    let mut dice = Dice(7);
    let (mut asked, mut missed) = (0, 0);
    let mut furthest = 0.0f32;
    for _ in 0..200 {
        // One sloped triangle, far out on the map.
        let corners = [
            Vec3::new(-30.0, -30.0, dice.between(-4.0, 4.0)),
            Vec3::new(30.0, -30.0, dice.between(-4.0, 4.0)),
            Vec3::new(0.0, 40.0, dice.between(-4.0, 4.0)),
        ];
        let far = Vec3::new(
            dice.between(-7000.0, 7000.0),
            dice.between(-7000.0, 7000.0),
            dice.between(0.0, 600.0),
        );
        let set = set_of(vec![(
            "terrain",
            PhBoundAny::PhBoundGeometry(bounds::triangles(&corners, &[[0, 1, 2]])),
            Affine3A::from_translation(far),
        )]);
        let probe = GroundProbe {
            max_rise: 0.0,
            max_drop: 50.0,
            max_slope: 60f32.to_radians(),
        };
        for _ in 0..20 {
            let over = Vec3::new(dice.between(-8.0, 8.0), dice.between(-12.0, 8.0), 20.0);
            let (_, first) = set
                .ground(far + over, &probe)
                .expect("the terrain is under the point");
            asked += 1;
            match set.ground(first.position, &probe) {
                Some((_, again)) => {
                    furthest = furthest.max((again.position.z - first.position.z).abs());
                }
                None => missed += 1,
            }
        }
    }
    assert_eq!(missed, 0, "of {asked} asks at the ground's own height");
    assert!(
        furthest < 0.02,
        "the ground moved {furthest} between two asks"
    );
}
