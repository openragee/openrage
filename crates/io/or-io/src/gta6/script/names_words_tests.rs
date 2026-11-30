use std::collections::{BTreeSet, HashMap};

use super::*;
use crate::gta6::hash::name_hash64;

fn folded32(word: &str) -> u32 {
    literal_string_hash(word.to_ascii_lowercase().as_bytes())
}

fn kept32(word: &str) -> u32 {
    literal_string_hash(word.as_bytes())
}

fn held(words: &[&str]) -> Words {
    let mut held = Words::default();
    for word in words {
        assert!(held.add(word), "{word}");
    }
    held
}

#[test]
fn two_spellings_of_one_word_fold_to_one_text_and_two_words_of_one_hash_name_nothing_by_it() {
    let words = held(&["Thimble", "thimble"]);
    assert_eq!(
        words.folded32(folded32("thimble")),
        Some("Thimble"),
        "the first spelling read is the text"
    );
    assert_eq!(words.folded64(name_hash64(b"thimble")), Some("Thimble"));
    assert_eq!(words.method(kept32("thimble")), Some("thimble"));
    assert_eq!(words.kept64(literal_hash64(b"Thimble")), Some("Thimble"));

    // Two names of one 32-bit hash, found by trying: eighty thousand hold such a pair as often as not.
    let mut seen: HashMap<u32, String> = HashMap::new();
    let pair = (0..1_000_000).find_map(|n| {
        let name = format!("name{n}");
        let first = seen.insert(kept32(&name), name.clone())?;
        Some((first, name))
    });
    let (first, second) = pair.expect("a million names hold two of one hash");
    let words = held(&[first.as_str(), second.as_str()]);
    assert_eq!(words.method(kept32(&first)), None);
    assert_eq!(words.folded32(folded32(&second)), None);
    // By 64 bits each is still itself.
    assert_eq!(
        words.kept64(literal_hash64(first.as_bytes())),
        Some(first.as_str())
    );
    assert_eq!(
        words.kept64(literal_hash64(second.as_bytes())),
        Some(second.as_str())
    );
}

#[test]
fn the_words_a_search_may_be_handed_are_plain_ordered_and_each_once() {
    let words: Vec<&str> = bundled().collect();
    assert!((1_000..=5_000).contains(&words.len()), "{}", words.len());
    for word in &words {
        assert!(
            word.bytes().all(|b| b.is_ascii_lowercase()),
            "not a plain word: {word}"
        );
    }
    let once: BTreeSet<&str> = words.iter().copied().collect();
    assert_eq!(once.len(), words.len(), "a word stands twice");
    assert!(
        words.windows(2).all(|pair| pair[0] < pair[1]),
        "out of order"
    );
    for held in ["get", "is", "update", "vehicle", "index"] {
        assert!(once.contains(held), "{held}");
    }
}
