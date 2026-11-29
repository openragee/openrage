//! The 32-bit name hash run backwards. Each byte's step and the final mix are invertible, so a
//! name32 is undone a byte at a time from its end, and a name of a known head, a short middle and
//! a known tail is found by meeting in the middle: the heads hashed forward, the targets undone
//! through the tails, and the two met over every short middle.

use std::collections::HashMap;

/// The characters a middle is spelled with.
const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";

/// The inverse of the odd `x` modulo 2^32; each Newton step doubles the bits that are right.
const fn inverse(x: u32) -> u32 {
    let mut y = x;
    let mut i = 0;
    while i < 5 {
        y = y.wrapping_mul(2u32.wrapping_sub(x.wrapping_mul(y)));
        i += 1;
    }
    y
}

const INV_1025: u32 = inverse(1025);
const INV_9: u32 = inverse(9);
const INV_32769: u32 = inverse(32769);

/// A byte as the hash reads it: `A` to `Z` folded, `\` as `/`.
fn fold(byte: u8) -> u32 {
    u32::from(match byte {
        b'\\' => b'/',
        other => other.to_ascii_lowercase(),
    })
}

/// The state after `text` from `state`.
pub(super) fn forward(state: u32, text: &[u8]) -> u32 {
    text.iter().fold(state, |h, &byte| {
        let k = h.wrapping_add(fold(byte));
        let k = k.wrapping_add(k << 10);
        k ^ (k >> 6)
    })
}

/// The state before `text` that leads to `state`.
pub(super) fn backward(state: u32, text: &[u8]) -> u32 {
    text.iter().rev().fold(state, |h, &byte| {
        let k = h ^ (h >> 6) ^ (h >> 12) ^ (h >> 18) ^ (h >> 24) ^ (h >> 30);
        k.wrapping_mul(INV_1025).wrapping_sub(fold(byte))
    })
}

/// The state whose final mix is `hash`.
pub(super) fn unfinal(hash: u32) -> u32 {
    let k = hash.wrapping_mul(INV_32769);
    let k = k ^ (k >> 11) ^ (k >> 22);
    k.wrapping_mul(INV_9)
}

/// Every string of at most `most` characters of [`ALPHABET`], the empty one first.
fn spans(most: usize) -> Vec<String> {
    let (mut all, mut last) = (vec![String::new()], vec![String::new()]);
    for _ in 0..most {
        last = (last.iter())
            .flat_map(|head| {
                ALPHABET
                    .iter()
                    .map(move |&b| format!("{head}{}", char::from(b)))
            })
            .collect();
        all.extend(last.iter().cloned());
    }
    all
}

/// Hands `each` every `head + middle + tail` whose name32 is one of `targets`, `middle` of at most
/// `ahead + behind` characters of [`ALPHABET`]: `ahead` of them hashed forward from each head,
/// `behind` undone from each target and tail. A match is a name32's, so `each` confirms it; it
/// says whether to go on, as `alive` does once a target. False where either stopped it or the
/// forward states would pass `cap`.
pub(super) fn meet(
    heads: &[String],
    tails: &[String],
    (ahead, behind): (usize, usize),
    targets: &[u32],
    cap: usize,
    alive: &dyn Fn() -> bool,
    each: &mut impl FnMut(String) -> bool,
) -> bool {
    let (front, back) = (spans(ahead), spans(behind));
    if heads.len().saturating_mul(front.len()) > cap {
        return false;
    }
    let mut met: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
    for (h, head) in heads.iter().enumerate() {
        let at = forward(0, head.as_bytes());
        for (m, middle) in front.iter().enumerate() {
            let state = forward(at, middle.as_bytes());
            met.entry(state).or_default().push((h as u32, m as u32));
        }
    }
    for &target in targets {
        if !alive() {
            return false;
        }
        let undone = unfinal(target);
        for tail in tails {
            let before = backward(undone, tail.as_bytes());
            for end in &back {
                let Some(found) = met.get(&backward(before, end.as_bytes())) else {
                    continue;
                };
                for &(h, m) in found {
                    let name = format!("{}{}{end}{tail}", heads[h as usize], front[m as usize]);
                    if !each(name) {
                        return false;
                    }
                }
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use or_io::finalize_hash;
    use or_io::gta6::hash::name_hash32;

    fn name32(text: &[u8]) -> u32 {
        finalize_hash(forward(0, text))
    }

    #[test]
    fn the_hash_run_forward_is_the_name32_and_runs_back_to_where_it_began() {
        for text in ["zq_some_name_01", "ZQ\\Mixed/Case", ""] {
            assert_eq!(
                name32(text.as_bytes()),
                name_hash32(text.as_bytes()),
                "{text}"
            );
            let state = forward(0, text.as_bytes());
            assert_eq!(unfinal(finalize_hash(state)), state);
            let (head, tail) = text.split_at(text.len() / 2);
            let mid = forward(0, head.as_bytes());
            assert_eq!(backward(state, tail.as_bytes()), mid, "{text}");
        }
        assert_eq!(1025u32.wrapping_mul(INV_1025), 1);
        assert_eq!(spans(2).len(), 1 + 36 + 36 * 36);
    }

    #[test]
    fn a_name_of_a_known_head_a_short_middle_and_a_known_tail_is_met() {
        let heads = vec!["zq_".to_string(), "qx_".to_string()];
        let tails = vec!["_m_01".to_string(), "_f_02".to_string()];
        let want = "qx_a7z_f_02";
        let targets = [name_hash32(want.as_bytes()), name_hash32(b"never_said")];
        let mut met = Vec::new();
        assert!(meet(
            &heads,
            &tails,
            (2, 2),
            &targets,
            1 << 20,
            &|| true,
            &mut |name| {
                met.push(name);
                true
            }
        ));
        assert!(met.iter().any(|name| name == want), "{met:?}");
        assert!(
            met.iter()
                .all(|name| targets.contains(&name_hash32(name.as_bytes()))),
            "every match is a target's"
        );
        assert!(
            !meet(&heads, &tails, (2, 2), &targets, 10, &|| true, &mut |_| {
                true
            }),
            "past the cap"
        );
        assert!(
            !meet(
                &heads,
                &tails,
                (2, 2),
                &targets,
                1 << 20,
                &|| false,
                &mut |_| true
            ),
            "stopped before the first target"
        );
    }
}
