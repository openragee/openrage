//! Rules, events, behaviours and keys taken out in place, and events bound to other rules, over
//! the body the parent lays out and copies of its rules appended to it.

use super::*;

const SECOND_EMITTER: &str = "test_spray_emit_two";
const SECOND_PARTICLE: &str = "test_spray_two";

/// A copy of the `len`-byte rule at `from` appended under `name`, pointed at from `name_at`.
fn copy_rule(b: &mut Body, from: usize, len: usize, name: &str, name_at: usize) -> usize {
    let at = b.alloc(len);
    let bytes = b.v[from..from + len].to_vec();
    b.put(at, &bytes);
    let text = b.text(name);
    b.ptr(at + name_at, text);
    b.u32(at + 0x10, 1);
    at
}

/// The dictionary the root points at from `slot` made to hold the two rules given, by code.
fn two(b: &mut Body, slot: usize, rules: [(&str, usize); 2]) {
    let mut coded = rules.map(|(name, at)| (hash(name), at));
    coded.sort_unstable();
    let codes = b.alloc(8);
    let entries = b.alloc(16);
    for (i, (code, at)) in coded.into_iter().enumerate() {
        b.u32(codes + 4 * i, code);
        b.ptr(entries + 8 * i, at);
    }
    let d = (u64_at(&b.v, slot) & 0x0FFF_FFFF) as usize;
    b.array(d + 0x20, codes, 2, 2);
    b.array(d + 0x30, entries, 2, 2);
}

/// The body with a second emitter and a second particle rule, copies of the first under names of
/// their own that no event names.
fn two_of_each() -> Vec<u8> {
    let (v, at) = body();
    let mut b = Body { v };
    let emitter = copy_rule(&mut b, at.emitter, 0x300, SECOND_EMITTER, 0x20);
    b.u32(emitter + 0x1C, hash(SECOND_EMITTER));
    let kfps: Vec<usize> = (0..10).map(|i| emitter + 0x48 + 0x40 * i).collect();
    b.kfp_list(emitter + 0x2C8, &kfps, 10);
    let particle = copy_rule(&mut b, at.particle, 0x430, SECOND_PARTICLE, 0x178);
    two(
        &mut b,
        0x30,
        [(EMITTER, at.emitter), (SECOND_EMITTER, emitter)],
    );
    two(
        &mut b,
        0x38,
        [(PARTICLE, at.particle), (SECOND_PARTICLE, particle)],
    );
    b.v
}

#[test]
fn taking_nothing_out_leaves_the_body_byte_identical() {
    let mut v = two_of_each();
    let before = v.clone();
    remove_from_particle_effects(&mut v, &ParticleRemovals::default()).expect("nothing to remove");
    assert_eq!(v, before);
}

#[test]
fn a_removal_of_what_the_list_does_not_hold_is_refused() {
    let (mut v, _) = body();
    let before = v.clone();
    for removals in [
        ParticleRemovals {
            particles: BTreeSet::from([3]),
            ..Default::default()
        },
        ParticleRemovals {
            events: BTreeSet::from([(0, 4)]),
            ..Default::default()
        },
        ParticleRemovals {
            behaviours: BTreeSet::from([(0, 9)]),
            ..Default::default()
        },
    ] {
        let refused = remove_from_particle_effects(&mut v, &removals);
        assert!(matches!(refused, Err(HeaderlessError::Particles(_))));
        assert_eq!(v, before);
    }
}
