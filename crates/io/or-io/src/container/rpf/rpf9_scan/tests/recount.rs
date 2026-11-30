//! Where a nested archive's names are placed, a movie's run named and a stored RSC8 refused.

use super::*;

#[test]
fn names_behind_a_body_of_unstated_end_are_found_at_the_slot_they_start() {
    let mut l = Layout::default();
    l.archive(2, TABLE, 1);
    l.page();
    l.archive(2, TABLE, 2);
    let nested = l.finds[1].offset;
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
    l.names(NAMES as usize, nested);
    l.page();
    l.archive(2, TABLE, 3);
    l.zlib(Rpf9Content::Xml, &xml(0x700), &[], true);
    assert_eq!(scan_all(&l.bytes).0, l.finds);
    assert_eq!(scan_in_slices(&l.bytes, 0x800).0, l.finds);
}

#[test]
fn a_stored_rsc8_of_config_1_read_at_its_offset_alone_is_refused_by_name() {
    let mut l = Layout::default();
    l.unclaimed(&[0; 16]);
    let at = l.at();
    l.rsc8(0x100);
    l.bytes[at as usize + 7] = 1;
    assert!(matches!(
        read_rpf9_body(Cursor::new(&l.bytes), at, u64::MAX),
        Err(Rpf9ScanError::ConfigOneOutsideContainer { offset }) if offset == at
    ));
}
