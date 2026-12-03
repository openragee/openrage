use super::super::query::{handed_over, shuffled, Query};
use super::super::reference::{every_triangle, met, world, Met, Verdict};
use super::super::scenes::{chain, ray, scene, Scene, Sequence, RAY_MASK};
use super::*;

/// The wave's walk answered from the arena's bytes, each lane's own flags `flags`, with
/// `candidate` as the walk's candidate code.
fn walked(
    words: &[u32],
    top: u32,
    rays: &[Option<Ray>],
    flags: &[u32],
    wave: &Wave,
    candidate: &mut dyn FnMut(usize, &Hit) -> bool,
) -> WaveOutcome {
    let mut code = Code {
        body: &mut |_, probe| probe.software(words),
        candidate,
    };
    walk_wave(words, top, rays, flags, wave, &mut code)
}

/// A walk of `wave` to each lane's first hit with no triangle opaque, so that its candidate code
/// is asked of every hit a lane could commit: the outcome, and what each lane was offered in the
/// order it walked, each taken.
fn first_offered(
    words: &[u32],
    top: u32,
    rays: &[Option<Ray>],
    wave: &Wave,
) -> (WaveOutcome, Vec<Vec<Met>>) {
    let wave = Wave {
        flags: wave.flags | RAY_FORCE_NON_OPAQUE,
        first_hit: true,
        ..*wave
    };
    let mut offered = vec![Vec::new(); rays.len()];
    let out = walked(words, top, rays, &[], &wave, &mut |lane, hit| {
        offered[lane].push(met(words, top, hit));
        true
    });
    (out, offered)
}

/// The rays of wave `number`, one a lane. An even wave's are the scene's own, each from anywhere
/// to anywhere; an odd wave's leave one point for places about one instance, each with its own
/// far end, as a tile of shadow rays does. Every eighth wave leaves a quarter of its lanes out.
fn rays_of(
    scene: &Scene,
    sequence: &mut Sequence,
    lanes: usize,
    number: usize,
) -> Vec<Option<Ray>> {
    let origin: [f32; 3] = std::array::from_fn(|_| sequence.within(60.0));
    let aimed = (sequence.next() * scene.instances.len() as f32) as usize;
    let about = scene.instances[aimed].object_to_world.map(|row| row[3]);
    (0..lanes)
        .map(|_| {
            if number % 8 == 7 && sequence.next() < 0.25 {
                return None;
            }
            if number.is_multiple_of(2) {
                return Some(ray(sequence));
            }
            let direction = std::array::from_fn(|k| {
                let to = about[k] + sequence.within(12.0) - origin[k];
                if to == 0.0 {
                    1e-9
                } else {
                    to
                }
            });
            Some(Ray {
                origin,
                direction,
                t_min: 0.0,
                t_max: 0.6 + sequence.next(),
            })
        })
        .collect()
}

/// What the lanes of some waves gave.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// The lanes that traced, and those of them every triangle says hit beyond doubt.
    pub rays: usize,
    pub hits: usize,
    /// For the closest hit and the first hit, against the test of every triangle that shares
    /// nothing with the walk: the lanes that are the same beyond doubt, and those an unsure
    /// triangle could answer where the walk gave a possible answer. A first hit is one only
    /// where it is the first the lane was offered in the order it walked.
    pub same: [usize; 2],
    pub possible: [usize; 2],
    /// The lanes whose first hit lies farther than their closest: where a walk that ends on its
    /// first hit shows itself.
    pub sooner: usize,
    /// The lanes whose closest hit under the query's answers is the arena's own to every bit of
    /// it, and those whose first hit is one where the arena's is.
    pub query: [usize; 2],
    /// The lanes a query hands a candidate at all, and those it hands more than one.
    pub offered: [usize; 2],
    /// The most pairs on a wave's stack, the pushes dropped, the lanes' climbs, and the query's
    /// tests of a box off its candidate's way: under the arena's answers, then under the query's.
    pub deepest: [u32; 2],
    pub dropped: [u32; 2],
    pub climbs: [u32; 2],
    pub astray: u32,
}

/// `waves` waves of `lanes` lanes over the scene, back faces left out: each lane against every
/// triangle, and the walk answered from a query against the walk answered from the arena.
pub fn tally(lanes: u32, waves: usize) -> Tally {
    let scene = scene();
    let world = scene.world();
    let top = scene.top.base;
    let words = scene.arena.words();
    let mut asking = scene.arena.clone();
    assert!(asking.state_query_root(&scene.top, true));
    let asked = asking.words();
    let mut sequence = Sequence(4242);
    let mut tally = Tally::default();
    for number in 0..waves {
        let rays = rays_of(&scene, &mut sequence, lanes as usize, number);
        // What a device hands each lane's query, in an order of its own.
        let handed: Vec<_> = (rays.iter().zip(0u32..))
            .map(|(ray, lane)| {
                let of = |ray: &Ray| handed_over(asked, top, ray, Form::Wave);
                shuffled(
                    ray.as_ref().map_or(Vec::new(), of),
                    97 * number as u32 + lane,
                )
            })
            .collect();
        tally.offered[0] += handed.iter().filter(|list| !list.is_empty()).count();
        tally.offered[1] += handed.iter().filter(|list| list.len() > 1).count();
        let mut closest: Vec<Option<Hit>> = Vec::new();
        for (slot, first_hit) in [false, true].into_iter().enumerate() {
            let wave = Wave {
                lanes,
                mask: RAY_MASK,
                flags: RAY_CULL_BACK,
                first_hit,
                ..Wave::default()
            };
            let (software, offered) = match first_hit {
                false => (
                    walked(words, top, &rays, &[], &wave, &mut |_, _| true),
                    Vec::new(),
                ),
                true => first_offered(words, top, &rays, &wave),
            };
            let mut queries: Vec<Query> = handed.iter().cloned().map(Query::new).collect();
            let mut code = Code {
                body: &mut |lane, probe| queries[lane].answer(asked, top, probe),
                candidate: &mut |_, _| true,
            };
            let queried = walk_wave(asked, top, &rays, &[], &wave, &mut code);
            tally.astray += queries.iter().map(|query| query.astray).sum::<u32>();
            for (body, out) in [&software, &queried].into_iter().enumerate() {
                tally.deepest[body] = tally.deepest[body].max(out.deepest);
                tally.dropped[body] += out.dropped;
                tally.climbs[body] += out.climbs;
            }
            for (lane, ray) in rays.iter().enumerate() {
                let Some(ray) = ray else { continue };
                let answer = every_triangle(&world, ray, RAY_MASK, Cull::Back);
                let found = software.hits[lane].map(|hit| met(words, top, &hit));
                let verdict = match first_hit {
                    false => answer.closest(found),
                    true => answer.first(found, &offered[lane]),
                };
                tally.same[slot] += usize::from(verdict == Verdict::Same);
                tally.possible[slot] += usize::from(verdict == Verdict::Possible);
                let equal = match first_hit {
                    false => queried.hits[lane] == software.hits[lane],
                    true => queried.hits[lane].is_some() == software.hits[lane].is_some(),
                };
                tally.query[slot] += usize::from(equal);
                if !first_hit {
                    tally.rays += 1;
                    tally.hits += usize::from(!answer.sure.is_empty());
                } else if let (Some(first), Some(Some(closest))) =
                    (software.hits[lane], closest.get(lane))
                {
                    tally.sooner += usize::from(first.t > closest.t);
                }
            }
            if !first_hit {
                closest = software.hits;
            }
        }
    }
    println!("{lanes} lanes, {waves} waves: {tally:?}");
    tally
}

/// Whether no lane differs from every triangle, no more than one in twenty is one an unsure
/// triangle could answer, the query's answers gave what the arena's did, and no push was lost.
pub fn holds(tally: &Tally) -> bool {
    let rays = tally.rays;
    let apart = |slot: usize| tally.same[slot] + tally.possible[slot] == rays;
    (0..2).all(|slot| apart(slot) && 20 * tally.possible[slot] <= rays)
        && tally.query == [rays; 2]
        && tally.dropped == [0; 2]
        && tally.astray == 0
        && 20 * tally.hits > rays
        && tally.offered[1] > 0
}

#[test]
fn every_lane_of_a_wave_finds_what_every_triangle_finds_and_the_same_from_a_query() {
    let narrow = tally(32, 2);
    assert!(narrow.rays > 60 && holds(&narrow), "{narrow:?}");
    let wide = tally(64, 1);
    assert!(wide.rays > 60 && holds(&wide), "{wide:?}");
    // The query's answers name one child a box, so no lane's own stack holds anything.
    assert_eq!((narrow.climbs[1], wide.climbs[1]), (0, 0));
}

#[test]
fn the_wave_s_stack_holds_128_pairs_and_a_push_past_them_is_lost() {
    // 43 boxes leave three pairs waiting each but the last, which leaves two: 128 pairs, the
    // stack's whole size, before the first instance is walked.
    let chain = chain(43);
    let (words, top, instances) = (&chain.words[..], chain.top, &chain.instances);
    let models: Vec<_> = (instances.iter())
        .map(|i| (&chain.triangles[..], i))
        .collect();
    let world = world(&models);
    // The second instance of the last box is the last pair pushed. A lane aims at it, and the
    // other lanes at instances all along the chain.
    let last = instances.len() - 2;
    let aims: Vec<usize> = (0..64)
        .map(|lane| (last + 2 * lane) % instances.len())
        .collect();
    let rays: Vec<Option<Ray>> = (aims.iter())
        .map(|aim| {
            let at = instances[*aim].object_to_world.map(|row| row[3]);
            Some(Ray {
                origin: [at[0] + 0.125, at[1] + 0.125, -5.0],
                direction: [0.0, 0.0, 450.0],
                t_min: 0.0,
                t_max: 1.0,
            })
        })
        .collect();
    // The lanes that find what every triangle finds, by their numbers.
    let found = |stack: u32| {
        let wave = Wave {
            lanes: 64,
            stack,
            ..Wave::default()
        };
        let out = walked(words, top, &rays, &[], &wave, &mut |_, _| true);
        let right = |lane: &usize| {
            let ray = rays[*lane].as_ref().expect("a ray a lane");
            let answer = every_triangle(&world, ray, 0xFF, Cull::None);
            let named = out.hits[*lane].map(|hit| met(words, top, &hit));
            assert_eq!(
                answer.sure.len(),
                1,
                "a lane's ray meets its own instance alone"
            );
            assert_eq!(answer.sure[0].instance as usize, aims[*lane]);
            answer.closest(named) == Verdict::Same
        };
        let lanes: Vec<usize> = (0..64).filter(right).collect();
        (lanes, out.deepest, out.dropped)
    };
    assert_eq!(Wave::default().stack, 256);
    assert_eq!(found(256), ((0..64).collect(), 128, 0));
    // One pair fewer, and the lane whose instance was the last pair pushed finds nothing.
    assert_eq!(found(254), ((1..64).collect(), 127, 1));
}
