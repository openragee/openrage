//! The story blocks' tests: each view read from a block laid out by hand, and each edit leaving every other byte.

use super::*;
use crate::gta6::save::Jsav;

/// A story save of the one block `text` of id `hash`, laid out by hand.
fn story(hash: u32, text: &str) -> Jsav {
    let mut bytes = b"JSAV".to_vec();
    for word in [3u32, 1, 0, hash, 1, 0, 0x30, text.len() as u32] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes.resize(0x30, 0);
    bytes.extend_from_slice(text.as_bytes());
    bytes.resize(bytes.len().next_multiple_of(16), 0);
    Jsav::open(&bytes).expect("opens")
}

const ROOT: u64 = 0x0000_0001_0000_0001;
const WALLET_ID: u64 = 0x0000_0001_0000_0002;
const POCKET_ID: u64 = 0x0000_0001_0000_0003;
const CASH_ID: u64 = 0x0000_0001_0000_0004;
const POCKET: u32 = 0xED7F_9A66;
const WALLET_CASH: u32 = 0xF824_8DC6;

/// An inventory of one record: a root that names itself, a wallet, its pocket and 120 dollars
/// in it; a second record whose columns are empty, one of them without its `$data`.
fn inventory() -> Jsav {
    let signed = |hashes: &[u32]| {
        (hashes.iter().map(|h| (*h as i32).to_string()))
            .collect::<Vec<_>>()
            .join(",")
    };
    let keys = signed(&[0x4F31_C2D3, WALLET, POCKET, CASH]);
    let slots = signed(&[0xA121_2100, 0xC83A_E766, POCKET_SLOT, WALLET_CASH]);
    let text = format!(
        "{{\"{CODE_GROUP}\":{{\"$0xd3f59a5e\":{{\"{RECORDS}\":[\
         {{\"{PARENTS}\":{{\"$content\":\"int64_array\",\"$data\":[{ROOT},{WALLET_ID},{POCKET_ID}]}},\
         \"{CODES}\":{{\"$data\":[1,17,33,49]}},\
         \"{MAIN_GROUP}\":{{\"{IDS}\":{{\"$data\":[{ROOT},{WALLET_ID},{POCKET_ID},{CASH_ID}]}},\
         \"{PARENT_INDEX}\":{{\"$data\":[0,0,1,2]}},\"{KEYS}\":{{\"$data\":[{keys}]}},\
         \"{SLOTS}\":{{\"$data\":[{slots}]}},\"{COUNTS}\":{{\"$data\":[1,1,1, 120]}},\
         \"{MARKS}\":[false,false,false,false]}}}},\
         {{\"{PARENTS}\":{{\"$content\":\"int64_array\"}},\"{CODES}\":{{\"$data\":[]}},\
         \"{MAIN_GROUP}\":{{\"{IDS}\":{{}},\"{PARENT_INDEX}\":{{\"$data\":[]}},\
         \"{KEYS}\":{{\"$data\":[]}},\"{SLOTS}\":{{\"$data\":[]}},\"{COUNTS}\":{{\"$data\":[]}},\
         \"{MARKS}\":[]}}}}]}}}}}}"
    );
    story(INVENTORY_BLOCK, &text)
}

#[test]
fn an_inventory_reads_each_item_with_its_holders_and_the_cash_under_a_container() {
    let story = inventory();
    let read = Inventory::read(&story.code[0]).expect("reads");
    assert_eq!(read.items.len(), 4);
    let cash: Vec<&Item> = read.cash().collect();
    assert_eq!(cash.len(), 1);
    assert_eq!(
        (cash[0].id, cash[0].slot, cash[0].count),
        (CASH_ID, WALLET_CASH, 120)
    );
    // The root names itself as its parent, and the walk stops there.
    let holders: Vec<u32> = read.holders(cash[0]).iter().map(|item| item.key).collect();
    assert_eq!(holders, [POCKET, WALLET, 0x4F31_C2D3]);
    assert_eq!(read.cash_under(0, WALLET), 120);
    assert_eq!(read.cash_under(0, BUCKME_ACCOUNT), 0);
    assert_eq!(read.cash_under(1, WALLET), 0);
}

#[test]
fn a_count_is_stated_in_place_and_cash_goes_to_the_cap_of_its_slot() {
    let mut story = inventory();
    let before = story.code[0].text.clone();
    let block = &mut story.code[0];
    let cash = Inventory::read(block)
        .expect("reads")
        .cash()
        .next()
        .cloned()
        .expect("cash");
    set_count(block, &cash, 250).expect("sets");
    assert_eq!(block.text, before.replace("[1,1,1, 120]", "[1,1,1, 250]"));
    assert_eq!(max_cash(block), Ok(1));
    assert_eq!(block.text, before.replace("[1,1,1, 120]", "[1,1,1, 20000]"));
    assert_eq!(max_cash(block), Ok(0), "cash at its cap is left alone");
    assert_eq!(
        cash_cap(0xCE54_8CF5),
        None,
        "the uncapped slot has no cap to state"
    );
}

#[test]
fn an_added_item_names_its_parent_takes_the_next_id_and_lists_its_row() {
    let mut story = inventory();
    let block = &mut story.code[0];
    let id = add_item(block, 0, POCKET_ID, CASH, WALLET_CASH, 7).expect("adds");
    assert_eq!(id, CASH_ID + 1);
    let read = Inventory::read(block).expect("reads");
    let added = read.item(0, id).expect("the new item");
    assert_eq!(
        (added.row, added.parent, added.count),
        (4, Some(POCKET_ID), 7)
    );
    assert_eq!(read.cash_under(0, WALLET), 127);
    // The pocket was a parent already, so the list of parents is as it was; the code is row 4 of group 1.
    assert!(block
        .text
        .contains(&format!("\"$data\":[{ROOT},{WALLET_ID},{POCKET_ID}]")));
    assert!(block.text.contains("\"$data\":[1,17,33,49,65]"));
    assert!(block.text.contains("[false,false,false,false,false]"));

    // A parent the record does not list yet is listed, and an empty column gets its `$data`.
    let first = add_item(block, 1, 0x0000_0002_0000_0009, WALLET, 0xC83A_E766, 1).expect("adds");
    assert_eq!(first, 0x0000_0002_0000_000A);
    let read = Inventory::read(block).expect("reads");
    let added = read.item(1, first).expect("the new item");
    assert_eq!(
        (added.row, added.parent, added.key),
        (0, Some(0x0000_0002_0000_0009), WALLET)
    );
    assert!(block
        .text
        .contains("\"$content\":\"int64_array\",\"$data\":[8589934601]"));
}

#[test]
fn cash_at_a_place_is_stated_where_it_lies_and_added_with_its_pocket_where_it_does_not() {
    let mut story = inventory();
    let block = &mut story.code[0];
    let wallet = CASH_PLACES[0];
    assert_eq!((wallet.container, wallet.slot), (WALLET, WALLET_CASH));
    // A wallet pocket of another key holds the cash here, so the place's own slot is found under the wallet.
    set_place_cash(block, 0, &wallet, 300).expect("states");
    assert_eq!(
        Inventory::read(block).expect("reads").cash_under(0, WALLET),
        300
    );

    // A container with no pocket gets the pocket, then the cash in it.
    let account = add_item(block, 0, ROOT, BUCKME_ACCOUNT, 0xC83A_E766, 1).expect("a container");
    let place = CASH_PLACES[1];
    set_place_cash(block, 0, &place, 5_000).expect("adds");
    let read = Inventory::read(block).expect("reads");
    assert_eq!(read.cash_under(0, BUCKME_ACCOUNT), 5_000);
    let pocket = (read.items.iter())
        .find(|item| item.key == place.pocket)
        .expect("the pocket");
    assert_eq!((pocket.parent, pocket.slot), (Some(account), POCKET_SLOT));
    // A second time, the cash is stated in place and nothing is added.
    let items = read.items.len();
    set_place_cash(block, 0, &place, 85_000).expect("states");
    let read = Inventory::read(block).expect("reads");
    assert_eq!(
        (read.items.len(), read.cash_under(0, BUCKME_ACCOUNT)),
        (items, 85_000)
    );
    // A record that lacks the container is refused.
    assert!(set_place_cash(block, 1, &place, 1).is_err());
}

fn unlocks() -> Jsav {
    let text = format!(
        "{{\"{CODE_GROUP}\":{{\"$0x7f587594\":{{\"{UNLOCK_KEYS}\":{{\"$content\":\"int_array\",\
         \"$data\":[7,{},9]}},\"{UNLOCK_STATES}\":{{\"$content\":\"char_array\",\"$data\":[1, 15,9]}},\
         \"$0x56585b94\":1}}}}}}",
        BUCKME_FROZEN
    );
    story(UNLOCKS_BLOCK, &text)
}

#[test]
fn an_unlock_is_found_by_its_hash_and_only_its_state_is_written() {
    let mut story = unlocks();
    let before = story.code[0].text.clone();
    let block = &mut story.code[0];
    assert_eq!(
        unlock_state(block, BUCKME_FROZEN),
        Ok(Some(i64::from(UNLOCKED)))
    );
    assert_eq!(unlock_state(block, 8), Ok(None));
    assert_eq!(
        super::unlocks(block),
        Ok(vec![(7, 1), (BUCKME_FROZEN, 15), (9, 9)])
    );
    set_unlock_state(block, BUCKME_FROZEN, LOCKED).expect("sets");
    assert_eq!(block.text, before.replace("[1, 15,9]", "[1, 9,9]"));
    assert!(
        set_unlock_state(block, 8, LOCKED).is_err(),
        "an unlock the block does not list"
    );
}

#[test]
fn a_character_s_flags_are_read_and_stated_beside_its_reasons() {
    let text = format!(
        "{{\"{SCRIPT_GROUP}\":{{\"$0x96f1a1c3\":{{\"{SCRIPT_DATA}\":{{\"{CHARACTER_LIST}\":[\
         {{\"{CHARACTER}\":{{\"$data\":\"0x87435872\"}},\"{CHARACTER_FLAGS}\":3629,\"{CHARACTER_REASONS}\":10}},\
         {{\"{CHARACTER}\":{{\"$data\":\"0x1786051b\"}},\"{CHARACTER_FLAGS}\":0,\"{CHARACTER_REASONS}\":26}}]}}}}}}}}"
    );
    let mut story = story(CHARACTERS_BLOCK, &text);
    let block = &mut story.code[0];
    let states = character_states(block).expect("reads");
    assert_eq!(states.len(), 2);
    assert_eq!(
        (states[0].character, states[0].flags, states[0].reasons),
        (0x8743_5872, 3629, 10)
    );
    set_character_flags(block, 0x8743_5872, 3629 | PREMIUM_CARD).expect("sets");
    assert_eq!(block.text, text.replace(":3629,", ":3631,"));
    assert!(set_character_flags(block, 1, 0).is_err());
}

#[test]
fn every_physique_level_goes_to_the_most_its_character_states() {
    let entry = |levels: [u8; 3], most: u8| {
        format!(
            "{{\"{}\":{},\"{}\":{},\"{}\":{},\"{PHYSIQUE_MOST}\":{most}}}",
            PHYSIQUE_LEVELS[0],
            levels[0],
            PHYSIQUE_LEVELS[1],
            levels[1],
            PHYSIQUE_LEVELS[2],
            levels[2]
        )
    };
    let text = |a: [u8; 3], b: [u8; 3]| {
        format!(
            "{{\"{SCRIPT_GROUP}\":{{\"$0x46f14889\":{{\"{SCRIPT_DATA}\":{{\"$0x149f1b42\":{},\
             \"$0x6e3c5198\":{},\"$0x00000001\":7}}}}}}}}",
            entry(a, 4),
            entry(b, 4)
        )
    };
    let mut story = story(PHYSIQUE_BLOCK, &text([1, 4, 2], [0, 0, 4]));
    let block = &mut story.code[0];
    let read = physiques(block).expect("reads");
    assert_eq!(read.len(), 2, "a member that is no physique is passed over");
    assert_eq!(
        (read[0].character.as_str(), read[0].levels, read[0].most),
        ("$0x149f1b42", [1, 4, 2], 4)
    );
    set_physique_level(block, "$0x149f1b42", 0, 3).expect("sets");
    assert_eq!(physiques(block).expect("reads")[0].levels, [3, 4, 2]);
    assert!(set_physique_level(block, "$0x149f1b42", 3, 1).is_err());
    set_physique_level(block, "$0x149f1b42", 0, 1).expect("sets");
    assert_eq!(max_physique(block), Ok(4));
    assert_eq!(block.text, text([4, 4, 4], [4, 4, 4]));
    assert_eq!(max_physique(block), Ok(0));
}

#[test]
fn a_completion_is_stated_or_added_and_the_list_stays_ordered_by_content() {
    let entry = |content: u32, group: i64| {
        format!("{{\"{COMPLETION_CONTENT}\":{{\"$data\":\"0x{content:08x}\"}},\"{COMPLETION_EVALUATOR}\":{group}}}")
    };
    let text = |entries: &[String]| {
        format!(
            "{{\"{SCRIPT_GROUP}\":{{\"$0x5299e475\":{{\"{SCRIPT_DATA}\":{{\"{COMPLETION_LIST}\":[{}],\"$0x00000001\":2}}}}}}}}",
            entries.join(",")
        )
    };
    let mut save = story(COMPLETION_BLOCK, &text(&[entry(0x10, 0), entry(0x30, 1)]));
    let block = &mut save.code[0];
    assert_eq!(completions(block), Ok(vec![(0x10, 0), (0x30, 1)]));
    set_completions(block, &[0x20, 0x10], 1).expect("adds and states");
    assert_eq!(
        block.text,
        text(&[entry(0x10, 1), entry(0x20, 1), entry(0x30, 1)])
    );

    // An entry that holds more than the two members is not written again from two.
    let more = text(&[entry(0x10, 0).replace(":0}", ":0,\"$0x00000002\":1}")]);
    let mut save = story(COMPLETION_BLOCK, &more);
    assert!(set_completion(&mut save.code[0], 0x20, 1).is_err());
}

#[test]
fn a_discovery_is_listed_once_with_its_level_in_its_category() {
    let text = |names: &str, levels: &str| {
        format!(
            "{{\"{CODE_GROUP}\":{{\"$0xdbf71c51\":{{\"{DISCOVERY_CATEGORIES}\":[\
             {{\"{DISCOVERY_CATEGORY}\":0,\"{DISCOVERY_NAMES}\":{{\"$content\":\"int_array\",\"$data\":[5]}},\
             \"{DISCOVERY_LEVELS}\":{{\"$content\":\"int_array\",\"$data\":[1]}}}},\
             {{\"{DISCOVERY_CATEGORY}\":1,\"{DISCOVERY_NAMES}\":{{\"$content\":\"int_array\",\"$data\":[{names}]}},\
             \"{DISCOVERY_LEVELS}\":{{\"$content\":\"int_array\",\"$data\":[{levels}]}}}}]}}}}}}"
        )
    };
    let mut story = story(DISCOVERIES_BLOCK, &text("2693774446", "1"));
    let block = &mut story.code[0];
    assert_eq!(discovery_categories(block), Ok(vec![(0, 1), (1, 1)]));
    assert_eq!(add_discovery(block, 1, 0xF000_0001, 1), Ok(true));
    assert_eq!(block.text, text("2693774446,4026531841", "1,1"));
    assert_eq!(add_discovery(block, 1, 0xF000_0001, 1), Ok(false));
    assert_eq!(add_discovery(block, 1, 2693774446, 1), Ok(false));
    assert!(
        add_discovery(block, 9, 1, 1).is_err(),
        "a category the block does not hold"
    );
}
