use super::super::{Arena, Triangle};
use super::*;

const INFINITE: f32 = f32::INFINITY;

/// A box node at byte 0 whose child `i` is the pointer `8 * (i + 1)` over `boxes[i]`.
fn box_words(boxes: &[Option<([f32; 3], [f32; 3])>; 4]) -> Vec<u32> {
    let mut words = vec![0u32; 32];
    for (i, bounds) in boxes.iter().enumerate() {
        words[i] = INVALID;
        if let Some((min, max)) = bounds {
            words[i] = 8 * (i as u32 + 1);
            for k in 0..3 {
                words[4 + 6 * i + k] = min[k].to_bits();
                words[4 + 6 * i + 3 + k] = max[k].to_bits();
            }
        }
    }
    words
}

#[test]
fn a_ray_in_the_plane_two_boxes_share_meets_both() {
    let boxes = [
        Some(([0.0, 0.0, 0.0], [1.0, 1.0, 1.0])),
        Some(([1.0, 0.0, 0.0], [2.0, 1.0, 1.0])),
        None,
        None,
    ];
    let words = box_words(&boxes);
    let down = |x: f32, zero: f32| {
        let direction = [zero, zero, -1.0];
        let inverse = direction.map(|d: f32| 1.0 / d);
        intersect_ray(
            &words,
            0,
            TYPE_BOX32,
            INFINITE,
            [x, 0.5, 5.0],
            direction,
            inverse,
        )
    };
    for zero in [0.0, -0.0, 1e-40] {
        assert_eq!(down(1.0, zero), [8, 16, INVALID, INVALID]);
        assert_eq!(down(1.5, zero), [16, INVALID, INVALID, INVALID]);
        assert_eq!(down(0.0, zero), [8, INVALID, INVALID, INVALID]);
        assert_eq!(down(2.5, zero), [INVALID; 4]);
    }
    // A ray along the very skin of a widened box is inside it. The box is widened by 2^-20 of
    // its greatest distance, 2^20 here, so by one: its side at nought in x reaches the origin's.
    let far = 1_048_576.0;
    let skin = Some(([-1.0, far - 1.0, -1.0], [0.0, far + 1.0, 1.0]));
    let words = box_words(&[skin, None, None, None]);
    let down = |x: f32| {
        let (direction, inverse) = ([0.0, 0.0, -1.0], [INFINITE, INFINITE, -1.0]);
        intersect_ray(
            &words,
            0,
            TYPE_BOX32,
            INFINITE,
            [x, far, 5.0],
            direction,
            inverse,
        )
    };
    assert_eq!(down(1.0), [8, INVALID, INVALID, INVALID]);
    assert_eq!(down(1.5), [INVALID; 4]);
}

fn lone(corners: [[f32; 3]; 3]) -> (Arena, u32, u32) {
    let mut arena = Arena::new();
    let triangle = Triangle {
        corners,
        geometry: 0,
        primitive: 0,
        opaque: true,
    };
    let bottom = arena.bottom_level(&[triangle]).expect("a bottom level");
    (arena, bottom.base, bottom.root)
}

fn shoot(arena: &Arena, base: u32, node: u32, origin: [f32; 3], direction: [f32; 3]) -> [f32; 4] {
    let inverse = direction.map(|x| 1.0 / x);
    intersect_ray(
        arena.words(),
        base,
        node,
        INFINITE,
        origin,
        direction,
        inverse,
    )
    .map(f32::from_bits)
}

/// A result's distance, as the programs make it: a reciprocal, then a product.
fn distance(result: [f32; 4]) -> f32 {
    (1.0 / result[1]) * result[0]
}

#[test]
fn a_triangle_gives_its_distance_its_side_and_two_weights() {
    let (arena, base, root) = lone([[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
    // From the side its corners run counter-clockwise on, the denominator is positive.
    let front = shoot(&arena, base, root, [0.25, 0.5, 1.0], [0.0, 0.0, -2.0]);
    assert_eq!(front, [0.5, 1.0, 0.25, 0.5]);
    let back = shoot(&arena, base, root, [0.25, 0.5, -1.0], [0.0, 0.0, 2.0]);
    assert_eq!(back, [-0.5, -1.0, -0.25, -0.5]);
    // An edge and a corner are the triangle's; past them is a miss, and so is a ray in its plane.
    assert_eq!(
        distance(shoot(&arena, base, root, [0.0, 0.5, 1.0], [0.0, 0.0, -2.0])),
        0.5
    );
    assert_eq!(
        distance(shoot(&arena, base, root, [0.0, 0.0, 1.0], [0.0, 0.0, -2.0])),
        0.5
    );
    let miss = MISS.map(f32::from_bits);
    assert_eq!(
        shoot(&arena, base, root, [0.75, 0.5, 1.0], [0.0, 0.0, -2.0]),
        miss
    );
    assert_eq!(
        shoot(&arena, base, root, [-1.0, 0.25, 0.0], [1.0, 0.0, 0.0]),
        miss
    );
    assert_eq!(shoot(&arena, base, root, [0.25, 0.5, 1.0], [0.0; 3]), miss);
    // A hit at the origin is one, at no distance, and one behind it is one at a distance below
    // nought: the walk is what holds a distance to an extent.
    assert_eq!(
        distance(shoot(
            &arena,
            base,
            root,
            [0.25, 0.5, 0.0],
            [0.0, 0.0, -2.0]
        )),
        0.0
    );
    assert_eq!(
        distance(shoot(
            &arena,
            base,
            root,
            [0.25, 0.5, -1.0],
            [0.0, 0.0, -2.0]
        )),
        -0.5
    );
    assert_eq!(distance(miss), INFINITE);
}
