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
