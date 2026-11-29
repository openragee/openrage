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
         \"$0x0d49085d\":{{{},\"$0x450ce2f0\":{{\"$data\":[12.5,0.0,3.0,7.5]}}}},\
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
fn each_stat_is_found_by_its_key_and_a_value_edit_leaves_every_key() {
    let mut jsav = story(&block_text());
    let stats = Stats::read(&jsav.code[0]).expect("the block reads");
    let rob = StatKey::new("RobUniqueHold", Some("BankRobbery"), STORY);
    assert_eq!(stats.get(rob), Some(&Value::from(5)));
    let progress = |sub, context| StatKey::new(PROGRESS, sub, context);
    assert_eq!(
        stats.get(progress(Some("Story"), STORY)),
        Some(&Value::from(12.5))
    );
    assert_eq!(stats.get(progress(None, STORY)), Some(&Value::from(3.0)));
    // The same name and sub in another context is another stat.
    let lucia = progress(Some("Story"), "CharLucia");
    assert_eq!(stats.get(lucia), Some(&Value::from(7.5)));
    assert_eq!(stats.get(StatKey::new("Nothing", None, STORY)), None);
    let completions: Vec<_> = (stats.entries())
        .filter(|(container, ..)| *container == COMPLETIONS)
        .map(|(.., value)| value.clone())
        .collect();
    assert_eq!(completions, [0, 2, 0].map(Value::from));

    // A value replaced through the block's text: the keys stay byte for byte, the stat moves with them.
    let keys = key_texts(&jsav.code[0]);
    let at = [ROOT[0], ROOT[1], "$0x085ee24c", VALUES, "$data", "0"];
    jsav.code[0].set(&at, "22").expect("the value is replaced");
    assert_eq!(
        key_texts(&jsav.code[0]),
        keys,
        "no table and no index array changes"
    );
    let after = Stats::read(&jsav.code[0]).expect("the edited block reads");
    assert_eq!(after.get(rob), Some(&Value::from(22)));
}
