use super::super::{read, Resource};
use super::*;
use crate::container::rpf::{Rpf9Role, Rpf9Signature};

fn put(v: &mut [u8], at: usize, bytes: &[u8]) {
    v[at..at + bytes.len()].copy_from_slice(bytes);
}

fn word(v: &mut [u8], at: usize, w: u64) {
    put(v, at, &w.to_le_bytes());
}

fn half(v: &mut [u8], at: usize, w: u32) {
    put(v, at, &w.to_le_bytes());
}

fn ptr(v: &mut [u8], at: usize, to: usize) {
    word(v, at, 0x5000_0000 + to as u64);
}

fn signature(v: &[u8]) -> Rpf9Signature {
    Rpf9Signature::of(v, v.len() as u64).expect("a signature")
}

fn is_layout<T>(read: Result<T>) -> bool {
    matches!(read, Err(HeaderlessError::Layout { .. }))
}

const KEY: u64 = 0x0F1E_2D3C_4B5A_6978;
const WORDS: [u32; 6] = [0x11, 0x2345, 0x67, 0x70, 0x1A0, 0x1B0];

/// A descriptor whose stream is `len` bytes and whose u16 pair is 7 and `second`: its root, the
/// stream, the block map and 16 zero bytes.
fn descriptor(len: u32, second: u16) -> Vec<u8> {
    let map = (0x60 + len as usize).next_multiple_of(16);
    let mut v = vec![0u8; map + 0x20];
    ptr(&mut v, 0x08, map);
    half(&mut v, 0x10, len);
    half(&mut v, 0x14, len);
    ptr(&mut v, 0x18, 0x60);
    for (k, w) in WORDS.iter().enumerate() {
        half(&mut v, 0x30 + 4 * k, *w);
    }
    word(&mut v, 0x48, KEY);
    put(&mut v, 0x50, &7u16.to_le_bytes());
    put(&mut v, 0x52, &second.to_le_bytes());
    for (i, b) in v[0x60..0x60 + len as usize].iter_mut().enumerate() {
        *b = (i % 251) as u8 + 1;
    }
    v[map + 8] = 1;
    v
}

#[test]
fn a_descriptor_reads_its_key_words_and_stream_and_refuses_a_field_off_its_rules() {
    let v = descriptor(76, 8);
    let s = signature(&v);
    assert_eq!(s.to_string(), "0PhP00hh");
    assert_eq!(s.role(), Some(Rpf9Role::KeyedBlobDescriptor));
    let Ok(Resource::KeyedBlobDescriptor(d)) = read(s, &v, Some(&[])) else {
        panic!("{s} reads as a keyed-blob descriptor");
    };
    assert_eq!(d.key, KEY);
    assert_eq!(d.words, WORDS);
    assert_eq!(d.pair, [7, 8]);
    assert_eq!(d.stream, v[0x60..0x60 + 76]);

    assert!(read_keyed_blob_descriptor(&descriptor(28, 7), None).is_ok());
    // The pair 7 and 8 is held only over a stream of 76 bytes.
    assert!(is_layout(read_keyed_blob_descriptor(
        &descriptor(28, 8),
        None
    )));
    let refused = |edit: &dyn Fn(&mut Vec<u8>)| {
        let mut v = descriptor(28, 7);
        edit(&mut v);
        is_layout(read_keyed_blob_descriptor(&v, None))
    };
    assert!(refused(&|v| half(v, 0x44, 0x190)), "0x44 below 0x40");
    assert!(refused(&|v| half(v, 0x44, 0x1A8)), "0x44 not 16-aligned");
    assert!(
        refused(&|v| half(v, 0x3C, 0x80)),
        "0x3C not 0x38 rounded up"
    );
    assert!(refused(&|v| word(v, 0x48, 0)), "no key");
    assert!(
        refused(&|v| half(v, 0x14, 29)),
        "a capacity other than the length"
    );
    assert!(
        refused(&|v| put(v, 0x50, &6u16.to_le_bytes())),
        "a pair not 7 first"
    );
    assert!(refused(&|v| v[0x25] = 1), "a byte set at 0x20 to 0x2F");
    assert!(refused(&|v| v[0x5F] = 1), "a byte set at 0x54 to 0x5F");
    assert!(
        refused(&|v| v.extend([0; 16])),
        "a section past the block map's 32 bytes"
    );
    let v = descriptor(28, 7);
    assert!(is_layout(read_keyed_blob_descriptor(&v, Some(&[0; 16]))));
}

/// A body of `len` bytes whose offset table holds `offsets`.
fn offset_table(offsets: &[u64], len: usize) -> Vec<u8> {
    let mut body = vec![0u8; len];
    half(&mut body, 0x14, offsets.len() as u32);
    for (i, o) in offsets.iter().enumerate() {
        word(&mut body, 0x28 + 8 * i, *o);
    }
    body
}

#[test]
fn an_offset_table_reads_its_items_offsets_and_refuses_ones_out_of_order_or_past_the_body() {
    let table = read_offset_table(&offset_table(&[0x40, 0x60, 0x90], 0xA0)).expect("a table");
    assert_eq!(table.offsets, [0x40, 0x60, 0x90]);
    assert_eq!(table.len, 0xA0);
    for offsets in [
        &[0x50, 0x60, 0x90][..],
        &[0x40, 0x90, 0x60][..],
        &[0x40, 0x68, 0x90][..],
        &[0x40, 0x60, 0xA0][..],
        &[][..],
    ] {
        let body = offset_table(offsets, 0xA0);
        assert!(is_layout(read_offset_table(&body)), "{offsets:X?}");
    }
    let mut stray = offset_table(&[0x40, 0x60, 0x90], 0xA0);
    stray[0x20] = 1;
    assert!(is_layout(read_offset_table(&stray)));
}
