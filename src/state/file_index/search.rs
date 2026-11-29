//! What Go to File finds in the index, from the index alone: [`search_in`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use or_io::hash::string_hash;

use super::query::{holds, Query};
use super::{
    fuzzy_letters, fuzzy_score, hash64_named, hashes_named, in_overlay, leaf_of, names64_of,
    starts, Facts, FileIndex, Listing, Offer, Root, Scope,
};

/// What a search found: its best files, how many matched in all, and what was not understood.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Search {
    pub offers: Vec<Offer>,
    pub total: usize,
    pub problems: Vec<String>,
}

/// Where a file Go to File finds sorts, ascending: a file a hash names, how closely its name
/// answers the words, the recent, the best score, the shortest name, the name and the path.
type Rank<'a> = (bool, u8, usize, i32, usize, &'a str, &'a str);
/// The 32-bit hashes a word may spell, and the 64-bit one with its digit count.
type Spelt = (Vec<u32>, Option<(u64, u32)>);

impl FileIndex {
    #[cfg(test)]
    pub fn search(
        &self,
        text: &str,
        scope: Scope,
        install: Option<&Path>,
        recent: &[Offer],
        limit: usize,
    ) -> Search {
        search_in(&self.snapshot(), text, scope, install, recent, limit)
    }

    /// Each root's path and listing, which a search reads by reference count rather than a copy.
    pub(super) fn snapshot(&self) -> Vec<(PathBuf, Arc<Listing>)> {
        let shot = |root: &Root| (root.path.clone(), Arc::clone(&root.listing));
        self.roots.iter().map(shot).collect()
    }
}

/// The best `limit` files of `roots` that `text` names as a [`Query`], or the recent ones for an empty query.
pub(super) fn search_in(
    roots: &[(PathBuf, Arc<Listing>)],
    text: &str,
    scope: Scope,
    install: Option<&Path>,
    recent: &[Offer],
    limit: usize,
) -> Search {
    // A file matches when each word is held by its path or names the hash of its name, or
    // else when the words' letters are in its name in order, and it passes every filter.
    // First a file a hash names, then a name the words are, a name they start, a path that
    // holds them, a name only their letters are in.
    let in_scope = |root: &Path, path: &str| match scope {
        Scope::All => true,
        Scope::BaseGame | Scope::Overlay => {
            install == Some(root) && in_overlay(path) == (scope == Scope::Overlay)
        }
    };
    let query = Query::parse(text);
    let mut problems = query.problems.clone();
    if query.is_empty() {
        let offers: Vec<Offer> = (recent.iter())
            .filter(|offer| in_scope(&offer.root, &offer.path))
            .take(limit)
            .cloned()
            .collect();
        let total = offers.len();
        return Search {
            offers,
            total,
            problems,
        };
    }
    let kinds = query.kind_ids(&mut problems);
    let name = query.name();
    let letters = fuzzy_letters(&name);
    let spelt: Vec<Spelt> = (query.words.iter())
        .map(|word| (hashes_named(word), hash64_named(word)))
        .collect();
    let hashed = !query.hashes.is_empty()
        || (spelt.iter()).any(|(h32, h64)| !h32.is_empty() || h64.is_some());
    let recency: HashMap<(&Path, &str), usize> = recent
        .iter()
        .enumerate()
        .map(|(at, offer)| ((offer.root.as_path(), offer.path.as_str()), at))
        .collect();
    let mut found: Vec<(Rank, &Path)> = Vec::new();
    for (root_path, listing) in roots {
        for (at, path) in listing.files.iter().enumerate() {
            let path = &**path;
            let facts = listing.facts.get(at).copied().unwrap_or(Facts::UNKNOWN);
            if !in_scope(root_path, path) || !query.passes(path, facts, kinds.as_ref()) {
                continue;
            }
            let leaf = leaf_of(path);
            let stem = leaf.rsplit_once('.').map_or(leaf, |(stem, _)| stem);
            let (names32, names64) = match hashed {
                true => (
                    [string_hash(leaf.as_bytes()), string_hash(stem.as_bytes())],
                    row_hashes(&listing.rpf9, path, facts),
                ),
                false => ([0; 2], [None; 4]),
            };
            let by_start = |start: (u64, u32)| {
                names32.iter().any(|hash| starts32(start, *hash))
                    || names64.iter().flatten().any(|hash| starts(start, *hash))
            };
            if !query.hashes.is_empty() && !query.hashes.iter().any(|start| by_start(*start)) {
                continue;
            }
            let mut named = !query.hashes.is_empty();
            let mut every = true;
            for (word, (h32, h64)) in query.words.iter().zip(&spelt) {
                let by_hash = h32.iter().any(|hash| names32.contains(hash))
                    || h64.is_some_and(|start| {
                        names64.iter().flatten().any(|hash| starts(start, *hash))
                    });
                named |= by_hash;
                every &= by_hash || holds(path, word);
            }
            let score = fuzzy_score(&letters, leaf);
            let tier = match (every, score) {
                (true, _) => query.tier(&name, leaf, stem),
                (false, Some(_)) => 3,
                (false, None) => continue,
            };
            let recent = recency
                .get(&(root_path.as_path(), path))
                .copied()
                .unwrap_or(usize::MAX);
            let score = -score.unwrap_or(0);
            found.push((
                (!named, tier, recent, score, leaf.len(), leaf, path),
                root_path,
            ));
        }
    }
    let total = found.len();
    if found.len() > limit {
        found.select_nth_unstable_by(limit, |a, b| a.0.cmp(&b.0));
        found.truncate(limit);
    }
    found.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let offers = (found.into_iter())
        .map(|((.., path), root)| Offer {
            root: root.to_path_buf(),
            path: path.to_string(),
        })
        .collect();
    Search {
        offers,
        total,
        problems,
    }
}

/// Whether `hash`, written in 8 hex digits, starts with the digits `start` holds; never for more than 8.
fn starts32((value, digits): (u64, u32), hash: u32) -> bool {
    digits <= 8 && u64::from(hash >> (4 * (8 - digits))) == value
}

/// The name hashes of the GTA VI row at `path`: the one its table states, which the walk read,
/// then those [`names64_of`] works out from its path.
fn row_hashes(rpf9: &HashSet<Box<str>>, path: &str, facts: Facts) -> [Option<u64>; 4] {
    let [stated, full, bare] = names64_of(rpf9, path);
    [facts.name64(), stated, full, bare]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_32_bit_hash_is_found_by_the_start_of_its_eight_digits() {
        assert!(starts32((0x1A2B3C, 6), 0x1A2B_3C4D));
        assert!(starts32((0x1A2B_3C4D, 8), 0x1A2B_3C4D));
        assert!(!starts32((0x1A2B3D, 6), 0x1A2B_3C4D));
        assert!(
            !starts32((0x001A_2B3C_4D00, 10), 0x1A2B_3C4D),
            "ten digits are no 32-bit hash"
        );
    }
}
