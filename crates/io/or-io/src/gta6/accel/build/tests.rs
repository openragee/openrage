use std::collections::HashMap;

use super::super::scenes::{scene_by, Scene};
use super::super::word;
use super::*;

type Bounds = ([f32; 3], [f32; 3]);

/// What a walk of every node of one structure met.
#[derive(Default)]
struct Met {
    /// Each triangle's corners in the model's own order, with its geometry and primitive.
    triangles: Vec<([[u32; 3]; 3], u32, u32)>,
    /// Each instance node's number.
    instances: Vec<u32>,
    /// The instance nodes that state their rotation is the identity.
    unturned: usize,
    boxes: usize,
}

fn floats(words: &[u32], at: u32, field: u32) -> [f32; 3] {
    std::array::from_fn(|k| f32::from_bits(word(words, at, field + 4 * k as u32)))
}

fn hull(points: &[[f32; 3]]) -> Bounds {
    let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for point in points {
        for k in 0..3 {
            min[k] = min[k].min(point[k]);
            max[k] = max[k].max(point[k]);
        }
    }
    (min, max)
}

/// The bounds of the node `pointer` after every invariant of its subtree held; an instance's
/// are its corners' own, which its parent states wider.
fn check(scene: &Scene, s: &Structure, pointer: u32, parent: u32, met: &mut Met) -> Bounds {
    let words = scene.arena.words();
    let table = word(words, s.base, HEADER_PARENTS);
    let (at, ty) = (s.base + offset(pointer), pointer & 7);
    let bytes = if ty == 0 { TRIANGLE_BYTES } else { BOX_BYTES };
    assert!(offset(pointer) >= HEADER_BYTES && offset(pointer) + bytes <= table);
    assert!(pointer < 1 << 29, "a pointer keeps 29 bits");
    let entry = (pointer >> 3) - (word(words, s.base, HEADER_FIRST_NODE) >> 6);
    assert_eq!(
        word(words, s.base, table + 4 * entry),
        parent,
        "the parent table"
    );
    match ty {
        TYPE_BOX32 => {
            met.boxes += 1;
            let mut inside = Vec::new();
            for i in 0..4 {
                let child = word(words, at, BOX_CHILDREN + 4 * i);
                if child == INVALID {
                    continue;
                }
                let stated = BOX_BOUNDS + BOX_BOUNDS_STRIDE * i;
                let (min, max) = (floats(words, at, stated), floats(words, at, stated + 12));
                let (low, high) = check(scene, s, child, pointer, met);
                if child & 7 == TYPE_INSTANCE {
                    let wider = (0..3).all(|k| min[k] < low[k] && max[k] > high[k]);
                    assert!(wider, "a box holds its instance's corners with room");
                } else {
                    assert_eq!(
                        (min.map(f32::to_bits), max.map(f32::to_bits)),
                        (low.map(f32::to_bits), high.map(f32::to_bits)),
                        "a box states its child's bounds to the bit"
                    );
                }
                inside.extend([min, max]);
            }
            assert!(inside.len() >= 4, "a box has two children or more");
            hull(&inside)
        }
        0 => {
            let tail = word(words, at, TRIANGLE_WORD);
            let pair = tail & TRIANGLE_PAIR != 0;
            let vertices: Vec<[f32; 3]> = (0..if pair { 4 } else { 3 })
                .map(|n| floats(words, at, TRIANGLE_VERTEX_STRIDE * n))
                .collect();
            for k in 0..if pair { 2 } else { 1 } {
                let id = word(words, at, TRIANGLE_ID) >> (8 * k);
                // The id byte names the places of the model's second and third corner; the
                // first is the one left.
                let (second, third) = ((id & 3) as usize, ((id >> 2) & 3) as usize);
                let first = 3 - second - third;
                let corner = |place: usize| vertices[CORNERS[k as usize][place] as usize];
                let corners = [first, second, third].map(|place| corner(place).map(f32::to_bits));
                let primitive = word(words, at, TRIANGLE_PRIMITIVE + 4 * k);
                met.triangles.push((corners, tail >> 8, primitive));
            }
            hull(&vertices)
        }
        TYPE_INSTANCE => {
            let number = word(words, at, INSTANCE_INDEX);
            met.instances.push(number);
            assert_eq!(word(words, at, INSTANCE_PARENT), parent);
            let instance = &scene.instances[number as usize];
            let rows: [u32; 12] =
                std::array::from_fn(|n| word(words, at, INSTANCE_OBJECT_TO_WORLD + 4 * n as u32));
            let stated = instance.object_to_world.as_flattened();
            assert!(rows.iter().zip(stated).all(|(row, x)| *row == x.to_bits()));
            assert_eq!(word(words, at, INSTANCE_BOTTOM) << 8, instance.bottom.base);
            assert_eq!(
                word(words, at, INSTANCE_ROOT) & INSTANCE_NO_ROOT,
                instance.bottom.root
            );
            let rows = instance.object_to_world;
            let unturned = (0..3).all(|r| (0..3).all(|c| rows[r][c] == f32::from(r == c)));
            let stated = word(words, at, INSTANCE_ROOT) & INSTANCE_IDENTITY != 0;
            assert_eq!(stated, unturned, "the identity bit of instance {number}");
            met.unturned += usize::from(stated);
            // Every corner of the bottom level's box, turned and moved.
            let m = instance.object_to_world;
            let corners: Vec<[f32; 3]> = (0..8)
                .map(|c| {
                    let p: [f32; 3] = std::array::from_fn(|k| match (c >> k) & 1 {
                        0 => instance.bottom.min[k],
                        _ => instance.bottom.max[k],
                    });
                    std::array::from_fn(|k| {
                        m[k][0] * p[0] + m[k][1] * p[1] + m[k][2] * p[2] + m[k][3]
                    })
                })
                .collect();
            hull(&corners)
        }
        other => panic!("a node of type {other} was built"),
    }
}

fn whole(scene: &Scene, s: &Structure) -> Met {
    let words = scene.arena.words();
    assert!(s.base != 0 && s.base.is_multiple_of(STRUCTURE_ALIGN));
    assert_eq!(word(words, s.base, HEADER_ROOT), s.root);
    assert_eq!(word(words, s.base, HEADER_SPACE), 0);
    let mut met = Met::default();
    check(scene, s, s.root, INVALID, &mut met);
    met
}

/// Holds every structure of `scene` to the arena's invariants and its triangles and instances to
/// the scene's own: the instances that state no rotation, of how many.
pub fn invariants(scene: &Scene) -> (usize, usize) {
    for (bottom, triangles) in scene.bottoms.iter().zip(&scene.triangles) {
        let met = whole(scene, bottom);
        assert!(met.instances.is_empty());
        let mut count: HashMap<_, i32> = HashMap::new();
        for t in triangles {
            let corners = t.corners.map(|c| c.map(f32::to_bits));
            *count.entry((corners, t.geometry, t.primitive)).or_default() += 1;
        }
        for found in &met.triangles {
            *count.entry(*found).or_default() -= 1;
        }
        let lost = count.values().filter(|n| **n != 0).count();
        assert_eq!(
            lost, 0,
            "every triangle is in one node, in the model's own corner order"
        );
    }
    let met = whole(scene, &scene.top);
    let mut numbers = met.instances.clone();
    numbers.sort_unstable();
    assert_eq!(
        numbers,
        (0..scene.instances.len() as u32).collect::<Vec<_>>()
    );
    assert!(met.triangles.is_empty() && met.boxes > 0);
    (met.unturned, met.instances.len())
}

#[test]
fn what_cannot_be_built_is_refused() {
    let mut arena = Arena::new();
    assert_eq!(arena.bottom_level(&[]), Err(AccelError::Empty));
    assert_eq!(arena.top_level(&[]), Err(AccelError::Empty));
    let mut triangle = Triangle {
        corners: [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        geometry: 1 << 24,
        primitive: 0,
        opaque: true,
    };
    assert_eq!(
        arena.bottom_level(&[triangle]),
        Err(AccelError::Geometry(0))
    );
    triangle.geometry = 0;
    triangle.corners[2][1] = f32::NAN;
    assert_eq!(
        arena.bottom_level(&[triangle]),
        Err(AccelError::NotFinite(0))
    );
    triangle.corners[2][1] = 1.0;
    let bottom = arena.bottom_level(&[triangle]).expect("a bottom level");
    let flat = Instance {
        bottom,
        object_to_world: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0; 4]],
        id: 0,
        mask: 0xFF,
        flags: 0,
        contribution: 0,
    };
    assert_eq!(arena.top_level(&[flat]), Err(AccelError::Singular(0)));
}

#[test]
fn a_tree_of_either_split_holds_the_arena_invariants() {
    let scenes = [Split::Median, Split::SurfaceArea].map(scene_by);
    for scene in &scenes {
        let (unturned, instances) = invariants(scene);
        assert!(unturned > 0 && unturned < instances);
    }
    assert!(
        scenes[0].arena.words() != scenes[1].arena.words(),
        "the two splits built one tree"
    );
    // What names no split of its own takes the one a ray walks fewer nodes of, and so does an
    // arena that is given none, where the tests' own variable names none.
    assert_eq!(Split::default(), Split::SurfaceArea);
    if std::env::var_os("OPENRAGE_ACCEL_SPLIT").is_none() {
        let given_none = [Arena::new().split(), Arena::default().split()];
        assert_eq!(given_none, [Split::default(); 2]);
    }
}
