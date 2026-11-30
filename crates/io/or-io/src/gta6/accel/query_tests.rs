use super::super::reference::met;
use super::super::scenes::{placed, ray, scene, stack, Sequence, IDENTITY, RAY_MASK};
use super::super::walk::{walk_lane, walk_lane_with, Cull, Hit, Walk};
use super::super::{Arena, Structure, Triangle};
use super::*;

/// What `rays` rays of the scene gave under the per-lane walk, answered from the arena and from
/// a query.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// The rays the walk answered from the arena hits.
    pub hits: usize,
    /// The rays whose closest hit is the same to every bit of it, and those whose first hit is
    /// one where the arena's is and is a triangle the query handed over, in two orders of the
    /// candidates each.
    pub closest: usize,
    pub first: usize,
    /// The turns of every walk answered from the arena, and of the two a ray answered from the
    /// query.
    pub turns: [u32; 2],
    /// Under the query: the walks' climbs, their deepest stack, the candidates handed over and
    /// confirmed, and the tests of a box off the candidate's way.
    pub climbs: u32,
    pub deepest: u32,
    pub handed: [u32; 2],
    pub astray: u32,
    /// The rays handed a candidate at all, and those handed more than one: only on the last can
    /// two orders of the candidates differ.
    pub offered: [usize; 2],
}

/// The per-lane walk over the scene, back faces left out, at a ring of 16 and of 4.
///
/// A ring of two is not held here: the walk from the arena loses a child at it, and which rays
/// that costs a hit is the tree's affair, not the query's.
pub fn tally(rays: usize) -> [Tally; 2] {
    let scene = scene();
    let top = scene.top.base;
    let words = scene.arena.words();
    let mut asking = scene.arena.clone();
    assert!(asking.state_query_root(&scene.top, true));
    let asked = asking.words();
    assert_eq!(stated_boxes(words, top), None);
    let nodes = instance_nodes(asked, top);
    let mut sequence = Sequence(777);
    let mut tallies = [Tally::default(), Tally::default()];
    for number in 0..rays as u32 {
        let ray = ray(&mut sequence);
        let handed = handed_over(asked, top, &ray, Form::Lane);
        for tally in &mut tallies {
            tally.offered[0] += usize::from(!handed.is_empty());
            tally.offered[1] += usize::from(handed.len() > 1);
        }
        let cases = [(16, false), (16, true), (4, false), (4, true)];
        for (slot, (ring, first_hit)) in cases.into_iter().enumerate() {
            let tally = &mut tallies[slot / 2];
            let walk = Walk {
                ring,
                mask: RAY_MASK,
                cull: Cull::Back,
                first_hit,
                ..Walk::default()
            };
            let software = walk_lane(words, top, &ray, &walk, &mut |_| true);
            tally.hits += usize::from(!first_hit && software.hit.is_some());
            tally.turns[0] += software.turns;
            // Two orders of the same candidates give the same walk's answer.
            let mut equal = true;
            for seed in [number, !number] {
                let mut query = Query::new(shuffled(handed.clone(), seed));
                let mut body = |probe: &Probe| query.answer(asked, top, probe);
                let queried = walk_lane_with(asked, top, &ray, &walk, &mut body, &mut |_| true);
                tally.turns[1] += queried.turns;
                tally.climbs += queried.climbs;
                tally.deepest = tally.deepest.max(queried.deepest);
                tally.handed[0] += query.counts[1];
                tally.handed[1] += query.counts[2];
                tally.astray += query.astray;
                equal &= match (first_hit, queried.hit) {
                    (false, hit) => hit == software.hit,
                    (true, None) => software.hit.is_none(),
                    (true, Some(hit)) => {
                        let it = |s: &Shown| {
                            let shown = (s.leaf(), nodes[s.instance as usize], s.t);
                            shown == (hit.leaf, hit.instance, hit.t)
                        };
                        software.hit.is_some() && handed.iter().any(it)
                    }
                };
            }
            match first_hit {
                false => tally.closest += usize::from(equal),
                true => tally.first += usize::from(equal),
            }
        }
    }
    println!("{rays} rays at a ring of 16 and of 4: {tallies:?}");
    tallies
}

/// Whether every ray's answer is the same from the query, and the walk never climbed, never
/// held more than the second protocol box, and never asked off a candidate's way.
pub fn holds(tally: &Tally, rays: usize) -> bool {
    (tally.closest, tally.first) == (rays, rays)
        && (tally.climbs, tally.astray) == (0, 0)
        && tally.deepest <= 1
        && 20 * tally.hits > rays
        && tally.handed[1] > 0
        && tally.offered[1] > 0
        && tally.turns[1] < 2 * tally.turns[0]
}

/// A walk of `top` answered from a query that hands over `handed`, with what the query counted.
fn asked_of(
    asked: &[u32],
    top: u32,
    ray: &Ray,
    walk: &Walk,
    handed: Vec<Shown>,
    confirms: bool,
) -> (Option<Hit>, [u32; 3]) {
    let mut query = Query::new(handed);
    query.confirms = confirms;
    let mut body = |probe: &Probe| query.answer(asked, top, probe);
    let out = walk_lane_with(asked, top, ray, walk, &mut body, &mut |_| true);
    assert_eq!(query.astray, 0);
    (out.hit, query.counts)
}

/// `arena` with the header of `top` stating the protocol's first box.
fn asking(arena: &Arena, top: &Structure) -> Arena {
    let mut asking = arena.clone();
    assert!(asking.state_query_root(top, true));
    asking
}

#[test]
fn of_two_triangles_at_one_distance_the_walk_keeps_the_one_it_is_shown_first() {
    // One opaque triangle placed twice where it is: two candidates at one distance, to the bit.
    let mut arena = Arena::new();
    let triangle = Triangle {
        opaque: true,
        ..stack(1, 1.0)[0]
    };
    let bottom = arena.bottom_level(&[triangle]).expect("a bottom level");
    let twice = [0, 1].map(|_| placed(bottom, IDENTITY, [0.0, 0.0, 3.0], 0xFF));
    let top = arena.top_level(&twice).expect("a top level");
    let asking = asking(&arena, &top);
    let (words, asked, top) = (arena.words(), asking.words(), top.base);
    let ray = Ray {
        origin: [0.0; 3],
        direction: [0.0, 0.0, 8.0],
        t_min: 0.0,
        t_max: 1.0,
    };
    let handed = handed_over(asked, top, &ray, Form::Lane);
    assert_eq!(handed.len(), 2);
    assert_eq!(handed[0].t.to_bits(), handed[1].t.to_bits());
    assert_ne!(handed[0].instance, handed[1].instance);
    for first_hit in [false, true] {
        let walk = Walk {
            first_hit,
            ..Walk::default()
        };
        let software = walk_lane(words, top, &ray, &walk, &mut |_| true);
        let taken = met(words, top, &software.hit.expect("a hit")).instance;
        for confirms in [true, false] {
            let mut verdicts = Vec::new();
            for order in [handed.clone(), vec![handed[1], handed[0]]] {
                // The last of the list is shown first.
                let shown_first = order[1].instance;
                let (hit, counts) = asked_of(asked, top, &ray, &walk, order, confirms);
                let named = met(asked, top, &hit.expect("a hit")).instance;
                assert_eq!(named, instance_index(asked, top, shown_first));
                verdicts.push(agreed(software.hit.as_ref(), hit.as_ref()));
                // A device told of the commit withholds the other; one that is not shows it,
                // and the walk's own compare refuses it. A walk that ends on its first hit
                // never comes back to be shown it.
                let shown = if confirms || first_hit { 1 } else { 2 };
                assert_eq!(counts, [1, shown, u32::from(confirms && !first_hit)]);
            }
            verdicts.sort_by_key(|verdict| *verdict == Agreed::Tied);
            assert_eq!(
                verdicts,
                [Agreed::Same, Agreed::Tied],
                "the arena took {taken}"
            );
        }
    }
}

/// The place in the list its top level was built from of the instance numbered `number`.
fn instance_index(words: &[u32], top: u32, number: u32) -> u32 {
    let node = instance_nodes(words, top)[number as usize];
    word(words, top + offset(node), INSTANCE_INDEX) & 0xFFFF
}

/// The count the plan's prototype ran, which a default run has no time for.
pub mod slow {
    #[test]
    fn four_thousand_rays_answered_from_a_query_commit_what_they_commit_from_the_arena() {
        for tally in super::tally(4000) {
            assert!(super::holds(&tally, 4000), "{tally:?}");
        }
    }
}
