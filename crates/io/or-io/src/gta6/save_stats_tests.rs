//! The statistics block's tests: stats found by key in a block laid out by hand, and only values written.

use super::*;
use crate::gta6::save::Jsav;

fn h(name: &str) -> u32 {
    string_hash_str(name)
}

/// A story save of the one statistics block `text`, laid out by hand.
fn story(text: &str) -> Jsav {
    let mut bytes = b"JSAV".to_vec();
    for word in [3u32, 1, 0, STATS_BLOCK, 1, 0, 0x30, text.len() as u32] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes.resize(0x30, 0);
    bytes.extend_from_slice(text.as_bytes());
    bytes.resize(bytes.len().next_multiple_of(16), 0);
    Jsav::open(&bytes).expect("opens")
}

fn block_text() -> String {
    let names = [h(PROGRESS), h("RobUniqueHold"), h("UniqueRacesWon")];
    let subs = [0, h("Story"), h("BankRobbery")];
    let contexts = [h("CharLucia"), h(STORY)];
    let arrays = |n: &str, s: &str, c: &str| {
        format!(
            "\"{}\":{{\"$content\":\"int_array\",\"$data\":[{n}]}},\"{}\":{{\"$data\":[{s}]}},\"{}\":{{\"$data\":[{c}]}}",
            INDEX_ARRAYS[0], INDEX_ARRAYS[1], INDEX_ARRAYS[2]
        )
    };
    let list = |hashes: &[u32]| {
        hashes
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",")
    };
    format!(
        "{{\"$0x7a47cb05\":{{\"$0x0635cbd9\":{{\
         \"{}\":{{\"$data\":[{}]}},\"{}\":{{\"$data\":[{}]}},\"{}\":{{\"$data\":[{}]}},\
         \"{FLOATS}\":{{{},\"$0x450ce2f0\":{{\"$data\":[12.5,0.0,3.0,7.5]}}}},\
         \"{COMPLETIONS}\":{{{},\"$0x450ce2f0\":[0, 2,0]}},\
         \"$0x085ee24c\":{{{},\"$0x450ce2f0\":{{\"$data\":[5,40]}}}}}}}}}}",
        TABLES[0],
        list(&names),
        TABLES[1],
        list(&subs),
        TABLES[2],
        list(&contexts),
        arrays("0,0,0,0", "1,2,0,1", "1,1,1,0"),
        arrays("1,1,1", "0,0,0", "1,0,0"),
        arrays("1,2", "2,0", "1,1"),
    )
}

#[test]
fn a_stat_key_is_the_case_folded_joaat_the_executable_keys_stats_with() {
    assert_eq!(h("TotalProgressMade"), 0xd352_6971);
    assert_eq!(h("story000"), 0x5b5e_effe);
    assert_eq!(StatKey::new("X", None, STORY).sub, 0);
}

#[test]
fn completing_writes_values_only_and_finds_each_stat_by_its_key() {
    let mut jsav = story(&block_text());
    let block = &jsav.code[0];
    let mut stats = Stats::read(block).expect("the block reads");
    let rob = StatKey::new("RobUniqueHold", Some("BankRobbery"), STORY);
    assert_eq!(stats.get(rob), Some(&Value::from(5)));
    assert_eq!(stats.complete_missions(), 2);
    let done = stats.complete_progress();
    assert_eq!((done.categories, done.raised), (2, 1));
    assert_eq!(done.missing.len(), PROGRESS_TARGETS.len() - 2);
    assert!(stats
        .set(StatKey::new("Nothing", None, STORY), Value::from(1))
        .is_err());

    let (before, keys) = (block.text.clone(), key_texts(block));
    stats.write(&mut jsav.code[0]).expect("the values write");
    assert_eq!(
        key_texts(&jsav.code[0]),
        keys,
        "no table and no index array changes"
    );
    let after = Stats::read(&jsav.code[0]).expect("the edited block reads");
    let progress = |sub| StatKey::new(PROGRESS, sub, STORY);
    assert_eq!(
        after.get(progress(Some("Story"))),
        Some(&Value::from(100.0))
    );
    assert_eq!(
        after.get(progress(Some("BankRobbery"))),
        Some(&Value::from(100.0))
    );
    assert_eq!(after.get(progress(None)), Some(&Value::from(3.0)));
    // The same name and sub in another context is another stat, and is left.
    let lucia = StatKey::new(PROGRESS, Some("Story"), "CharLucia");
    assert_eq!(after.get(lucia), Some(&Value::from(7.5)));
    assert_eq!(after.get(rob), Some(&Value::from(22)));
    let races = StatKey::new("UniqueRacesWon", None, STORY);
    assert_eq!(after.get(races), Some(&Value::from(40)));
    let completions: Vec<_> = (after.entries())
        .filter(|(container, ..)| *container == COMPLETIONS)
        .map(|(.., value)| value.clone())
        .collect();
    assert_eq!(completions, [1, 2, 1].map(Value::from));
    assert!(
        jsav.code[0].text.contains("[1, 2,1]"),
        "the spacing is kept"
    );
    assert_ne!(jsav.code[0].text, before);
}
