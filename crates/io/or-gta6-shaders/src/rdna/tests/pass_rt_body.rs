//! The module's test of a ray against a node, run here against the function it is written
//! from: every answer equal to the bit, over nodes and rays made up here.

use or_io::gta6::accel::layout::{
    offset, pointer, BOX_BOUNDS, BOX_BOUNDS_STRIDE, BOX_CHILDREN, INVALID, TYPE_BOX32,
};
use or_io::gta6::accel::{intersect_ray, word, MISS};

use super::interp::{Calls, Value};
use super::pass_rt::{test_words, traced, MODES, WIDE};
use super::*;

/// A module that holds the test: a program of one test of a node.
fn module() -> naga::Module {
    let mut words: Vec<u32> = (0..12).map(|v| vop1(V_MOV, v, F_ONE)).collect();
    words.extend(test_words(WIDE, I_ZERO, MODES));
    words.push(S_ENDPGM);
    traced(words).unwrap().module
}

/// A fixed sequence of dwords.
struct Sequence(u64);

impl Sequence {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 24) as u32
    }

    fn below(&mut self, count: u32) -> u32 {
        self.next() % count
    }

    /// A float in `[-size / 2, size / 2)`.
    fn within(&mut self, size: f32) -> f32 {
        ((self.next() >> 8) as f32 / (1 << 24) as f32 - 0.5) * size
    }

    fn point(&mut self, size: f32) -> [f32; 3] {
        std::array::from_fn(|_| self.within(size))
    }
}

/// A ray as the test takes it: its origin, its direction and what a program passes as the
/// direction's inverse.
type Ray = [[f32; 3]; 3];

fn ray(origin: [f32; 3], direction: [f32; 3]) -> Ray {
    [origin, direction, direction.map(|part| 1.0 / part)]
}

/// The ray from `origin` to `target`, stretched by a made-up factor.
fn aimed(sequence: &mut Sequence, origin: [f32; 3], target: [f32; 3]) -> Ray {
    let stretch = [0.25, 1.0, 3.0, 1024.0][sequence.below(4) as usize];
    ray(
        origin,
        std::array::from_fn(|k| (target[k] - origin[k]) * stretch),
    )
}

/// The module's answer for one node and ray, held equal to the reference's.
fn answer(calls: &Calls, words: &[u32], (base, node): (u32, u32), far: f32, ray: Ray) -> [u32; 4] {
    let floats = |part: [f32; 3]| Value::List(part.map(Value::F).to_vec());
    let arguments = vec![
        Value::U(base),
        Value::U(node),
        Value::F(far),
        floats(ray[0]),
        floats(ray[1]),
        floats(ray[2]),
    ];
    let Value::List(got) = calls.call("bvh_intersect", arguments) else {
        panic!("the test answered no four dwords");
    };
    let got: Vec<u32> = got.iter().map(Value::word).collect();
    let want = intersect_ray(words, base << 8, node, far, ray[0], ray[1], ray[2]);
    assert_eq!(
        got,
        want,
        "node {node:#x} at {base:#x}, far {:#x}, ray {:x?}",
        far.to_bits(),
        ray.map(|part| part.map(f32::to_bits))
    );
    want
}

/// A far distance: none, an ordinary one, one that cuts, and ones no extent has.
fn far(sequence: &mut Sequence) -> f32 {
    match sequence.below(8) {
        0 => f32::INFINITY,
        1 => 0.0,
        2 => -1.0,
        3 => f32::NAN,
        4 => sequence.within(2.0).abs() * 1e-3,
        _ => sequence.within(8.0).abs(),
    }
}

/// The structure the made-up nodes are in: the second 256 bytes of the buffer.
const BASE: u32 = 1;

#[test]
fn a_box_s_answer_is_the_reference_s_to_the_bit() {
    const NODES: u32 = 160;
    const RAYS: u32 = 48;
    let mut sequence = Sequence(0x9E37_79B9_7F4A_7C15);
    let mut words = vec![0u32; 64 + 32 * NODES as usize];
    let mut boxes = Vec::new();
    for n in 0..NODES {
        let at = 64 + 32 * n as usize;
        let mut bounds: Vec<([f32; 3], [f32; 3])> = Vec::new();
        // Children spread apart, or one over another so a ray meets several.
        let spread = [1.5, 6.0][sequence.below(2) as usize];
        for i in 0..4 {
            let child = match sequence.below(8) {
                0 => INVALID,
                _ => sequence.next() & !0x8000_0000,
            };
            words[at + (BOX_CHILDREN / 4) as usize + i] = child;
            let centre = sequence.point(spread);
            let half = sequence.point(3.0).map(f32::abs);
            let mut least: [f32; 3] = std::array::from_fn(|k| centre[k] - half[k]);
            let mut greatest: [f32; 3] = std::array::from_fn(|k| centre[k] + half[k]);
            let axis = sequence.below(3) as usize;
            match sequence.below(16) {
                // The bounds of the child before: as near, so their places in the node decide.
                0 | 1 if i > 0 => (least, greatest) = bounds[i - 1],
                2 => least[axis] = greatest[axis],
                3 => std::mem::swap(&mut least[axis], &mut greatest[axis]),
                4 => greatest[axis] = f32::NAN,
                5 => greatest[axis] = f32::INFINITY,
                6 => (least[axis], greatest[axis]) = (f32::NEG_INFINITY, f32::INFINITY),
                _ => {}
            }
            bounds.push((least, greatest));
            let first = at + ((BOX_BOUNDS + BOX_BOUNDS_STRIDE * i as u32) / 4) as usize;
            for k in 0..3 {
                words[first + k] = least[k].to_bits();
                words[first + 3 + k] = greatest[k].to_bits();
            }
        }
        boxes.push((pointer(2 * n, TYPE_BOX32), bounds));
    }
    let module = module();
    let calls = Calls::new(&module, &[("arena", &words)]);
    // How many cases met each count of children, and how many answered two in the node's order
    // for being as near.
    let (mut met, mut level, mut cases) = ([0u32; 5], 0u32, 0u32);
    for (node, bounds) in &boxes {
        for _ in 0..RAYS {
            let (least, greatest) = bounds[sequence.below(4) as usize];
            let inside: [f32; 3] = std::array::from_fn(|k| {
                let share = sequence.within(1.0) + 0.5;
                least[k] + (greatest[k] - least[k]) * share
            });
            let mut origin = sequence.point(14.0);
            let axis = sequence.below(3) as usize;
            let other = (axis + 1) % 3;
            let mut ray = match sequence.below(8) {
                0 => ray(origin, sequence.point(2.0)),
                // Along one axis, or in one plane, at a coordinate inside the box or on its face.
                1 | 2 => {
                    origin[other] =
                        [inside[other], least[other], greatest[other]][sequence.below(3) as usize];
                    let mut direction = sequence.point(2.0);
                    direction[other] = [0.0, -0.0, 1e-40][sequence.below(3) as usize];
                    if sequence.below(2) == 0 {
                        let third = (axis + 2) % 3;
                        origin[third] = inside[third];
                        direction[third] = 0.0;
                    }
                    ray(origin, direction)
                }
                // From a point of the box itself.
                3 => {
                    let target = sequence.point(14.0);
                    aimed(&mut sequence, inside, target)
                }
                _ => aimed(&mut sequence, origin, inside),
            };
            if sequence.below(16) == 0 {
                // The inverse is an operand: whatever the program passes is what is used.
                ray[2] = sequence.point(4.0);
            }
            let far = far(&mut sequence);
            let found = answer(&calls, &words, (BASE, *node), far, ray);
            let count = found.iter().filter(|child| **child != INVALID).count();
            met[count] += 1;
            cases += 1;
            let key = |child: u32| {
                let at = (BASE << 8) + offset(*node);
                let place = (0..4).find(|i| word(&words, at, BOX_CHILDREN + 4 * i) == child);
                place.map(|i| bounds[i as usize])
            };
            level += u32::from(
                (found.windows(2)).any(|pair| pair[1] != INVALID && key(pair[0]) == key(pair[1])),
            );
        }
    }
    assert_eq!(cases, NODES * RAYS);
    assert_eq!((met, level), ([3851, 2158, 1140, 432, 99], 621));
}

/// A node of two triangles: four vertices and its last four dwords.
fn triangle_node(sequence: &mut Sequence, scale: f32) -> [u32; 16] {
    let mut node = [0u32; 16];
    for part in &mut node[..12] {
        *part = (sequence.within(4.0) * scale).to_bits();
    }
    for part in &mut node[12..] {
        *part = sequence.next();
    }
    node
}

/// The corners of triangle `kind` of a node, as floats.
fn corners_of(node: &[u32; 16], kind: u32) -> [[f32; 3]; 3] {
    use or_io::gta6::accel::layout::CORNERS;
    CORNERS[kind as usize]
        .map(|vertex| std::array::from_fn(|k| f32::from_bits(node[3 * vertex as usize + k])))
}

/// A ray at triangle `corners`: into its inside, at an edge, at a corner, along an axis, or
/// past it.
fn at_a_triangle(sequence: &mut Sequence, corners: [[f32; 3]; 3], scale: f32) -> Ray {
    let weights = match sequence.below(8) {
        0 => [0.5, 0.5, 0.0],
        1 => [0.0, 0.25, 0.75],
        2 => [1.0, 0.0, 0.0],
        3 => [1.5, -0.25, -0.25],
        _ => {
            let (a, b) = (sequence.within(1.0) + 0.5, sequence.within(1.0) + 0.5);
            match a + b > 1.0 {
                true => [1.0 - a, 1.0 - b, a + b - 1.0],
                false => [a, b, 1.0 - a - b],
            }
        }
    };
    let target: [f32; 3] = std::array::from_fn(|k| {
        corners[0][k] * weights[0] + corners[1][k] * weights[1] + corners[2][k] * weights[2]
    });
    match sequence.below(4) {
        // Along one axis: the other two components of the direction are nought.
        0 => {
            let axis = sequence.below(3) as usize;
            let mut origin = target;
            origin[axis] += [3.0, -3.0][sequence.below(2) as usize] * scale;
            let mut direction = [[0.0, -0.0][sequence.below(2) as usize]; 3];
            direction[axis] = target[axis] - origin[axis];
            ray(origin, direction)
        }
        _ => {
            let origin = sequence.point(12.0).map(|part| part * scale);
            aimed(sequence, origin, target)
        }
    }
}

#[test]
fn a_triangle_s_answer_is_the_reference_s_to_the_bit() {
    const NODES: u32 = 150;
    const RAYS: u32 = 16;
    let mut sequence = Sequence(0x2545_F491_4F6C_DD1D);
    let nodes: Vec<[u32; 16]> = (0..NODES)
        .map(|_| triangle_node(&mut sequence, 1.0))
        .collect();
    let mut words = vec![0u32; 64];
    words.extend(nodes.iter().flatten());
    let module = module();
    let calls = Calls::new(&module, &[("arena", &words)]);
    // Hits and misses of each of a node's four triangles.
    let mut found = [[0u32; 2]; 4];
    for (n, node) in nodes.iter().enumerate() {
        for kind in 0..4 {
            for _ in 0..RAYS {
                let ray = at_a_triangle(&mut sequence, corners_of(node, kind), 1.0);
                let far = far(&mut sequence);
                let place = (BASE, pointer(n as u32, kind));
                let hit = answer(&calls, &words, place, far, ray) != MISS;
                found[kind as usize][usize::from(hit)] += 1;
            }
        }
    }
    let cases: u32 = found.iter().flatten().sum();
    assert_eq!(cases, NODES * 4 * RAYS);
    // A corner past the node's fourth vertex is the node's last dwords, which are no numbers
    // here as often as not: the fourth triangle is mostly a miss.
    assert_eq!(
        found,
        [[559, 1841], [603, 1797], [1078, 1322], [1125, 1275]]
    );
}
