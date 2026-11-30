use std::io::Cursor;

use or_io::container::{RpfEncryption, RpfHeader};

const RPF_HEADER_SIZE: usize = 16;

fn header_roundtrip(h: RpfHeader) -> RpfHeader {
    let mut buf = Vec::new();
    h.write(&mut buf).expect("write");
    assert_eq!(buf.len(), RPF_HEADER_SIZE);
    RpfHeader::read(&mut Cursor::new(&buf)).expect("read")
}

#[test]
fn header_preserves_unknown_encryption_key() {
    let h = RpfHeader {
        entry_count: 1,
        name_heap_size: 16,
        name_shift: 0,
        xcompress: false,
        encryption: RpfEncryption::Other(0xCAFE_BABE),
        platform: None,
    };
    assert_eq!(header_roundtrip(h), h);
}
