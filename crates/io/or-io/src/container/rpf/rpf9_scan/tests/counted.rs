//! Names placed by counting the entries a nested archive's header states.

use super::*;

/// What the count places over what a scan of `bytes` lists.
fn placed(bytes: &[u8]) -> Vec<Rpf9ScanFind> {
    let mut count = Rpf9NamesByCount::default();
    scan_all(bytes).0.iter().for_each(|find| count.push(find));
    count.place(Cursor::new(bytes)).expect("placed")
}

#[test]
fn a_header_whose_entries_hold_a_first_entry_of_no_stated_end_is_not_counted() {
    let mut l = Layout::default();
    l.archive(2, TABLE, 1);
    l.page();
    l.archive(2, TABLE, 2);
    let entry = noise(0x300, 113);
    let head = <[u8; 4]>::try_from(&entry[..4]).expect("four bytes");
    let find = Rpf9ScanFind {
        offset: l.at(),
        kind: Rpf9BodyKind::FirstEntry { head },
        span: RPF9_SLOT,
        stored_len: None,
        inflated_len: None,
        container: None,
    };
    l.claim(find, &entry[..16]);
    l.unclaimed(&entry[16..]);
    l.zlib(Rpf9Content::Xml, &xml(0x700), &[], true);
    l.unclaimed(&noise(NAMES as usize, 109));
    l.zlib(Rpf9Content::Xml, &xml(0x500), &[], true);
    assert_eq!(scan_all(&l.bytes).0, l.finds);
    assert!(placed(&l.bytes).is_empty());
}
