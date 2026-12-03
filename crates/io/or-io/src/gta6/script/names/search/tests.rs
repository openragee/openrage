use super::*;
use crate::gta6::hash::name_hash64;
use crate::hash::literal_string_hash;

const WORDS: [&str; 4] = ["grommet", "Quill", "kestrel", "UQ"];

fn folded32(name: &str) -> u32 {
    literal_string_hash(name.to_ascii_lowercase().as_bytes())
}

/// Seeks the type or field named `name`, as a program's record of it would have it sought.
fn member(targets: &mut Targets, name: &str) {
    targets.member(literal_hash64(name.as_bytes()), folded32(name));
}

/// What a search over [`WORDS`] is asked for: a name of each shape and case, and three it cannot find.
fn targets() -> Targets {
    let mut targets = Targets::default();
    for name in [
        "QuillGrommet",
        "_kestrelQuill",
        "GROMMET_KESTREL",
        "IQuill",
        "m_UQGrommet",
        // No join of the words.
        "Thimble",
    ] {
        member(&mut targets, name);
    }
    let program = "kestrelgrommet";
    targets.program(folded32(program), name_hash64(program.as_bytes()));
    // The 32-bit hash of a join beside a 64-bit hash that is not its own: a hit by chance.
    targets.member(
        literal_hash64(b"QuillKestrel") ^ 1,
        folded32("QuillKestrel"),
    );
    // A program's name is in lower case both times: a spelling with a capital is not it.
    targets.program(folded32("uqquill"), literal_hash64(b"UQQuill"));
    targets
}

fn names_of(search: &Search) -> Vec<&str> {
    search
        .found
        .iter()
        .map(|found| found.name.as_str())
        .collect()
}

#[test]
fn a_join_of_words_is_found_only_where_both_hashes_are_its_own() {
    let targets = targets();
    assert_eq!(targets.len(), 9);
    let budget = Budget {
        join: 2,
        candidates: 1 << 20,
    };
    let search = search(WORDS, &targets, budget);
    assert!(search.complete);
    // Every word alone in the four shapes one word has, and every pair in the five.
    let words = WORDS.len() as u64;
    assert_eq!(search.tried, 4 * words + 5 * words * words);

    let mut found = names_of(&search);
    found.sort_unstable();
    let mut expected = [
        "QuillGrommet",
        "_kestrelQuill",
        "GROMMET_KESTREL",
        "IQuill",
        "m_UQGrommet",
        "kestrelgrommet",
    ];
    expected.sort_unstable();
    assert_eq!(found, expected);

    let program = search
        .found
        .iter()
        .find(|found| found.kind == Target::Program);
    let program = program.expect("the program is found");
    assert_eq!(program.hash32, folded32("kestrelgrommet"));
    assert_eq!(program.hash64, name_hash64(b"kestrelgrommet"));
    let ty = search
        .found
        .iter()
        .find(|found| found.name == "QuillGrommet");
    let ty = ty.expect("the type is found");
    assert_eq!(
        (ty.kind, ty.hash64, ty.hash32),
        (
            Target::Member,
            literal_hash64(b"QuillGrommet"),
            folded32("QuillGrommet")
        )
    );

    // Three words a name, each in a case of its own; a name of four is past what was asked for.
    let mut longer = Targets::default();
    member(&mut longer, "UQKestrelGrommet");
    member(&mut longer, "quill_uq_kestrel_grommet");
    let three = Budget {
        join: 3,
        candidates: 1 << 20,
    };
    let search = super::search(WORDS, &longer, three);
    assert_eq!(names_of(&search), ["UQKestrelGrommet"]);
    assert_eq!(
        search.tried,
        4 * words + 5 * words.pow(2) + 5 * words.pow(3)
    );
    let four = Budget {
        join: MAX_JOIN,
        candidates: 1 << 20,
    };
    assert_eq!(super::search(WORDS, &longer, four).found.len(), 2);
}

#[test]
fn a_search_stops_at_its_budget_and_says_so() {
    let targets = targets();
    let words = WORDS.len() as u64;
    // Enough for every word alone and for no pair.
    let budget = Budget {
        join: 2,
        candidates: 4 * words,
    };
    let search = search(WORDS, &targets, budget);
    assert!(!search.complete);
    assert_eq!(search.tried, 4 * words);
    assert_eq!(names_of(&search), ["IQuill"]);

    // One word a name is all that was asked for: that is complete.
    let alone = Budget {
        join: 1,
        candidates: 4 * words,
    };
    let search = super::search(WORDS, &targets, alone);
    assert!(search.complete);
    assert_eq!(names_of(&search), ["IQuill"]);

    // More words a name than are ever joined are no more than the most.
    let deep = Budget {
        join: MAX_JOIN + 3,
        candidates: u64::MAX,
    };
    let search = super::search(["Quill"], &targets, deep);
    assert!(search.complete);
    assert_eq!(search.tried, 4 + 5 * (MAX_JOIN as u64 - 1));

    // Nothing sought, or no word, is nothing tried.
    let none = super::search(WORDS, &Targets::default(), Budget::default());
    assert_eq!((none.tried, none.complete), (0, true));
    let wordless = super::search(["", "two words", "é"], &targets, Budget::default());
    assert_eq!((wordless.tried, wordless.complete), (0, true));
}
