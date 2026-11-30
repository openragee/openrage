use super::super::reference::{every_triangle, met, Verdict};
use super::super::scenes::{ray, scene_by, stacked, Scene, Sequence, RAY_MASK};
use super::super::{Arena, Split};
use super::*;

/// A candidate's distance by the walk's own quotient.
fn distance(candidate: &Candidate) -> f32 {
    (1.0 / f32::from_bits(candidate.result[1])) * f32::from_bits(candidate.result[0])
}

/// The closest distance inside the ray's extent among `found`, by the walk's own two compares.
fn closest(found: &[Candidate], ray: &Ray) -> Option<f32> {
    let mut best = None;
    for t in found.iter().map(distance) {
        let outside = t < ray.t_min || t >= best.unwrap_or(ray.t_max);
        if !outside {
            best = Some(t);
        }
    }
    best
}

fn walked(scene: &Scene, ray: &Ray, walk: Walk) -> Outcome {
    walk_lane(scene.arena.words(), scene.top.base, ray, &walk, &mut |_| {
        true
    })
}

/// What `rays` rays of the scene gave.
#[derive(Debug, Default, PartialEq, Eq)]
struct Agreement {
    /// At a ring of 16 and of 4: the rays whose closest hit is the instruction's own closest to
    /// the distance's bits, and those whose first hit is one where the instruction finds any.
    bits: [(usize, usize); 2],
    /// Against the test of every triangle that shares nothing with the walk, for the closest
    /// hit, the first hit and the closest front face: the rays that are the same beyond doubt.
    same: [usize; 3],
    /// The rays an unsure triangle could answer, where the walk gave a possible answer.
    possible: [usize; 3],
}

/// The walk at a ring of 16 and of 4 against the instruction run on every triangle, and at 16
/// against the models' own triangles in double precision.
///
/// A ring of two is not held here: it loses a box's fourth child where the first three are
/// triangles, which `a_ring_of_two_loses_the_fourth_child_of_a_box_of_triangles` shows.
fn agreement(rays: usize) -> Agreement {
    agreement_by(Arena::new().split(), rays)
}

/// [`agreement`] over the scene built by `split`.
fn agreement_by(split: Split, rays: usize) -> Agreement {
    let scene = scene_by(split);
    let world = scene.world();
    let (words, top) = (scene.arena.words(), scene.top.base);
    let mut sequence = Sequence(777);
    let mut agree = Agreement::default();
    let mut hits = 0;
    let masked = Walk {
        mask: RAY_MASK,
        ..Walk::default()
    };
    for _ in 0..rays {
        let ray = ray(&mut sequence);
        let found = candidates(words, top, &ray, RAY_MASK);
        let want = closest(&found, &ray).map(f32::to_bits);
        hits += usize::from(want.is_some());
        for (slot, ring) in [16, 4].into_iter().enumerate() {
            let near = walked(&scene, &ray, Walk { ring, ..masked });
            agree.bits[slot].0 += usize::from(near.hit.map(|h| h.t.to_bits()) == want);
            let first_hit = true;
            let any = walked(
                &scene,
                &ray,
                Walk {
                    ring,
                    first_hit,
                    ..masked
                },
            );
            let stated = any
                .hit
                .is_none_or(|h| found.iter().any(|c| distance(c) == h.t));
            agree.bits[slot].1 += usize::from(any.hit.is_some() == want.is_some() && stated);
        }
        let named = |out: Outcome| out.hit.map(|hit| met(words, top, &hit));
        let all = every_triangle(&world, &ray, RAY_MASK, Cull::None);
        let front = every_triangle(&world, &ray, RAY_MASK, Cull::Back);
        let cull = Cull::Back;
        // To the first hit with no triangle opaque, so that the candidate code is asked of every
        // hit the walk could commit, in the order it walked.
        let unforced = Walk {
            first_hit: true,
            opacity: Opacity::NonOpaque,
            ..masked
        };
        let mut offered = Vec::new();
        let first = walk_lane(words, top, &ray, &unforced, &mut |hit| {
            offered.push(met(words, top, hit));
            true
        });
        let verdicts = [
            all.closest(named(walked(&scene, &ray, masked))),
            all.first(named(first), &offered),
            front.closest(named(walked(&scene, &ray, Walk { cull, ..masked }))),
        ];
        for (slot, verdict) in verdicts.into_iter().enumerate() {
            agree.same[slot] += usize::from(verdict == Verdict::Same);
            agree.possible[slot] += usize::from(verdict == Verdict::Possible);
        }
    }
    assert!(hits > rays / 10 && hits < rays, "{hits} of {rays} rays hit");
    println!("{rays} rays, {hits} hit: {agree:?}");
    agree
}

/// Whether every ray agrees to the bit, none differs from every triangle, and no more than one
/// ray in twenty is one an unsure triangle could answer.
fn holds(agree: &Agreement, rays: usize) -> bool {
    let apart = |slot: usize| agree.same[slot] + agree.possible[slot] == rays;
    agree.bits == [(rays, rays); 2]
        && (0..3).all(|slot| apart(slot) && 20 * agree.possible[slot] <= rays)
}

/// The same at the counts the plan states, which a default run has no time for.
mod slow {
    #[test]
    fn the_walk_finds_what_every_triangle_finds_over_four_thousand_rays() {
        let agree = super::agreement(4000);
        assert!(super::holds(&agree, 4000), "{agree:?}");
    }
}

#[test]
fn a_ring_of_two_loses_the_fourth_child_of_a_box_of_triangles() {
    // Four triangles under one box, and an extent that holds the farthest alone. The three that
    // wait are pushed onto two entries, the third over the first, and nothing is left to climb
    // back from: the walk never comes to the fourth.
    let (arena, top) = stacked(4, 4.0);
    let top = top.base;
    let ray = Ray {
        origin: [0.0, 0.0, -4.0],
        direction: [0.0, 0.0, 20.0],
        t_min: 0.7,
        t_max: 1.0,
    };
    let hit = |ring: u32| {
        let walk = Walk {
            ring,
            ..Walk::default()
        };
        let out = walk_lane(arena.words(), top, &ray, &walk, &mut |_| true);
        let named = out.hit.map(|hit| met(arena.words(), top, &hit).primitive);
        (named, out.climbs > 0)
    };
    assert_eq!(hit(16), (Some(3), false));
    assert_eq!(hit(4), (Some(3), false));
    assert_eq!(hit(2), (None, true));
}
