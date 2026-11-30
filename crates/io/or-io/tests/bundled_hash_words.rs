use or_io::names::bundled_words;
use std::collections::HashSet;

#[test]
fn bundled_words_are_unique_plain_candidates_without_paths_hashes_or_extensions() {
    let mut seen = HashSet::new();
    for word in bundled_words() {
        assert!(
            word.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_+-@".contains(&b)),
            "not a word: {word}"
        );
        assert!(word.bytes().any(|b| b.is_ascii_alphabetic()));
        assert!(!word.starts_with("0x"), "hash rather than word: {word}");
        assert!(seen.insert(word), "repeated word: {word}");
    }
    assert!(!seen.is_empty());
}
