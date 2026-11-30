use super::write_filters::{bones, filters_and_record, read_back, tracks};
use super::*;
use crate::container::rpf::{Rpf9Form, Rpf9Sections};
use crate::gta6::hash::name_hash32;

/// `img` with a block map of one virtual block at its end, which root 0x08 points at.
pub(super) fn mapped(img: Image) -> Rpf9Sections {
    let mut bytes = img.bytes;
    let map = bytes.len().next_multiple_of(16);
    bytes.resize(map + 24, 0);
    bytes[map + 8] = 1;
    bytes[0x08..0x10].copy_from_slice(&(0x5000_0000 + map as u64).to_le_bytes());
    Rpf9Sections {
        form: Rpf9Form::BlockMapped,
        virtual_section: bytes,
        physical: Vec::new(),
    }
}

/// The word at 0x08 of each of the filter's elements, which no reader names.
fn unnamed(sections: &Rpf9Sections) -> Vec<u32> {
    let v = &sections.virtual_section;
    // The filter is the entry after the 0x40-byte root; its elements' pointer is at +0x28.
    let count = usize::from(u16::from_le_bytes([v[0x70], v[0x71]]));
    let first = (u64_at(v, 0x68) & 0x0FFF_FFFF) as usize;
    (0..count).map(|i| u32_at(v, first + 48 * i + 8)).collect()
}

#[test]
fn a_filter_track_removed_or_copied_moves_what_follows_it_and_reads_back() {
    let (tracks, bones) = (tracks(), bones());
    let sections = mapped(filters_and_record(&tracks, &bones));
    let code = name_hash32(b"edit_filter");
    let len = sections.virtual_section.len();

    let mut same = sections.clone();
    write_filter_tracks(&mut same, code, &tracks).expect("written");
    assert_eq!(same, sections);

    // One fewer: the record after the tracks moves back and still reads.
    let mut fewer = sections.clone();
    let kept = vec![tracks[0], tracks[2]];
    write_filter_tracks(&mut fewer, code, &kept).expect("written");
    assert_eq!(fewer.virtual_section.len(), len - 48);
    assert_eq!(read_back(&fewer.virtual_section), (kept, bones.clone()));
    assert_eq!(unnamed(&fewer), vec![0xA0, 0xA2]);

    // A copy of a track, its weight edited, carries every byte of the track it copies.
    let mut more = sections.clone();
    let mut copy = tracks[1];
    copy.weight = 4.0;
    let grown = vec![tracks[0], tracks[1], copy, tracks[2]];
    write_filter_tracks(&mut more, code, &grown).expect("written");
    assert_eq!(more.virtual_section.len(), len + 48);
    assert_eq!(read_back(&more.virtual_section), (grown, bones.clone()));
    assert_eq!(unnamed(&more), vec![0xA0, 0xA1, 0xA1, 0xA2]);

    // None: the filter holds a null array, as every empty filter read does.
    let mut none = sections.clone();
    write_filter_tracks(&mut none, code, &[]).expect("written");
    assert_eq!(none.virtual_section.len(), len - 3 * 48);
    assert_eq!(u64_at(&none.virtual_section, 0x68), 0);
    assert_eq!(read_back(&none.virtual_section), (Vec::new(), bones));
}

#[test]
fn a_bad_element_or_a_body_with_no_block_map_is_refused_unchanged() {
    let (tracks, bones) = (tracks(), bones());
    let sections = mapped(filters_and_record(&tracks, &bones));
    let mut refused = sections.clone();
    let code = name_hash32(b"edit_filter");
    let mut stranger = tracks[0];
    stranger.group ^= 1;
    let err = write_filter_tracks(&mut refused, code, &[stranger])
        .expect_err("refused")
        .to_string();
    assert!(err.contains("mode at 0x2C"), "{err}");
    let mut infinite = tracks.clone();
    infinite[0].weight = f32::INFINITY;
    let err = write_filter_tracks(&mut refused, code, &infinite)
        .expect_err("refused")
        .to_string();
    assert!(err.contains("finite"), "{err}");
    let err = write_record_bones(&mut refused, name_hash32(b"edit_set"), &[])
        .expect_err("refused")
        .to_string();
    assert!(err.contains("keeps a bone"), "{err}");
    assert_eq!(refused, sections);
    let err = write_record_bones(&mut refused, name_hash32(b"edit_filter"), &bones)
        .expect_err("refused")
        .to_string();
    assert!(err.contains("not of the kind edited"), "{err}");

    let mut stored = sections.clone();
    stored.form = Rpf9Form::StoredRsc8 { config: 0 };
    let err = write_filter_tracks(&mut stored, name_hash32(b"edit_filter"), &tracks[..1])
        .expect_err("refused")
        .to_string();
    assert!(err.contains("stored RSC8"), "{err}");
}
