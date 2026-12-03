use super::*;
use crate::gta6::headerless::write::bound_runs::runs_encoded;

/// Two keys whose low halves ascend.
const KEYS: [u64; 2] = [0x3F80_0000_0000_0010, 0x4000_0000_0000_0020];

fn u16_at(v: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([v[at], v[at + 1]])
}

/// `bytes` laid out past the end of `s`'s virtual section, 16-aligned and zero to the next 16.
fn appended(s: &mut Rpf9Sections, bytes: &[u8]) -> usize {
    let v = &mut s.virtual_section;
    let at = v.len().next_multiple_of(16);
    v.resize(at + bytes.len().next_multiple_of(16), 0);
    v[at..at + bytes.len()].copy_from_slice(bytes);
    at
}

/// [`two_triangles`] whose child holds `keys` and the runs `pairs`; the sections, where the child
/// lies and where its runs lie.
fn keyed(keys: &[u64], pairs: &[(u16, u16)]) -> (Rpf9Sections, usize, usize) {
    let (mut s, child, _) = two_triangles();
    let table: Vec<u8> = keys.iter().flat_map(|k| k.to_le_bytes()).collect();
    let runs: Vec<u8> = (pairs.iter())
        .flat_map(|(k, n)| [*k, *n])
        .flat_map(u16::to_le_bytes)
        .collect();
    let t = appended(&mut s, &table);
    let r = appended(&mut s, &runs);
    let v = &mut s.virtual_section;
    v[child + 0x138..child + 0x140].copy_from_slice(&(0x5000_0000 + t as u64).to_le_bytes());
    v[child + 0x140..child + 0x142].copy_from_slice(&(keys.len() as u16).to_le_bytes());
    v[child + 0x144..child + 0x148].copy_from_slice(&(2 * pairs.len() as u32).to_le_bytes());
    v[child + 0x148..child + 0x150].copy_from_slice(&(0x5000_0000 + r as u64).to_le_bytes());
    (s, child, r)
}

/// The (key index, run) pairs the geometry at `child` holds.
fn pairs_of(s: &Rpf9Sections, child: usize) -> Vec<(u16, u16)> {
    let v = &s.virtual_section;
    let words = u32_at(v, child + 0x144) as usize;
    let at = target(v, child + 0x148);
    (0..words / 2)
        .map(|k| (u16_at(v, at + 4 * k), u16_at(v, at + 4 * k + 2)))
        .collect()
}

/// The keys the geometry at `child` holds.
fn keys_of(s: &Rpf9Sections, child: usize) -> Vec<u64> {
    let v = &s.virtual_section;
    let count = usize::from(u16_at(v, child + 0x140));
    let at = target(v, child + 0x138);
    (0..count).map(|k| u64_at(v, at + 8 * k)).collect()
}

#[test]
fn runs_are_maximal_and_a_run_past_a_pair_s_count_is_split() {
    let pairs = |b: Vec<u8>| -> Vec<(u16, u16)> {
        (b.as_chunks::<4>().0.iter())
            .map(|p| {
                (
                    u16::from_le_bytes([p[0], p[1]]),
                    u16::from_le_bytes([p[2], p[3]]),
                )
            })
            .collect()
    };
    assert_eq!(pairs(runs_encoded(&[1, 1, 2, 1])), [(1, 2), (2, 1), (1, 1)]);
    let long: Vec<u16> = std::iter::repeat_n(7, 0x1_0001).collect();
    assert_eq!(pairs(runs_encoded(&long)), [(7, 0xFFFF), (7, 2)]);
    assert!(runs_encoded(&[]).is_empty());
}

#[test]
fn a_copied_geometry_child_holds_arrays_of_its_own() {
    let (mut s, child, _) = keyed(&KEYS, &[(0, 1), (1, 1)]);
    let mut edited = read_bound(&s.virtual_section).expect("the bound reads");
    assert_eq!(
        copy_bound_child(&mut edited, 0).expect("a geometry with a BVH"),
        1
    );
    let op = BoundReshape::CopyChild { child: 0 };
    reshape_bound_body(&mut s, BoundHolder::Bound, &op).expect("laid out past the end");
    let read = read_bound(&s.virtual_section).expect("it reads back");
    assert_eq!(read.children.len(), 2);
    let geometry = |i: usize| match &read.children[i].bound {
        Some(Ok(ChildBound::Geometry(g))) => (g.vertices.clone(), g.primitives.clone()),
        other => panic!("a geometry child, not {other:?}"),
    };
    assert_eq!(geometry(1), geometry(0));
    let v = &s.virtual_section;
    let copy = target(v, target(v, 0x70) + 8);
    assert_ne!(copy, child);
    for (word, len) in [(0x88, 32), (0xB0, 24), (0x138, 16), (0x148, 8)] {
        let (a, b) = (target(v, child + word), target(v, copy + word));
        assert_ne!(a, b, "+{word:#X} names an array of the copy's own");
        assert_eq!(
            v[a..a + len],
            v[b..b + len],
            "+{word:#X} holds the same bytes"
        );
    }
    let (a, b) = (target(v, child + 0x130), target(v, copy + 0x130));
    assert_ne!(a, b);
    let (na, nb) = (target(v, a + 0x50), target(v, b + 0x50));
    assert_ne!(na, nb);
    assert_eq!(v[na..na + 48], v[nb..nb + 48], "the BVH's three nodes");

    // An edit of the copy leaves its source.
    let op = BoundReshape::DeletePrimitive {
        child: 1,
        primitive: 0,
    };
    reshape_bound_body(&mut s, BoundHolder::Bound, &op).expect("taken out where it stands");
    let v = &s.virtual_section;
    let copy = target(v, target(v, 0x70) + 8);
    assert_eq!((u32_at(v, child + 0xD4), u32_at(v, copy + 0xD4)), (2, 1));
    assert_eq!(pairs_of(&s, child), [(0, 1), (1, 1)]);
    assert_eq!(keys_of(&s, child), KEYS);
    assert_eq!(pairs_of(&s, copy), [(0, 1)]);
    assert_eq!(keys_of(&s, copy), [KEYS[1]]);
}
