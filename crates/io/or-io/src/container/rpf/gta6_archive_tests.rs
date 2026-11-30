//! Unit tests for the index decode and the name resolver, on hand-built tables with no game bytes.

use super::*;

/// Write the `[A, B, C]` of a 24-byte entry row from a start (bytes), class, stored (bytes) and real.
fn row24(start: u64, class: u8, stored: u64, real: u64) -> [u8; 24] {
    let a = (u64::from(class) << 40) | (start / 16);
    let b = stored / 16;
    let mut row = [0u8; 24];
    row[0..8].copy_from_slice(&a.to_le_bytes());
    row[8..16].copy_from_slice(&b.to_le_bytes());
    row[16..24].copy_from_slice(&real.to_le_bytes());
    row
}

/// A hand-built decrypted TOC of three entries whose name64 column has two rows (deduplicated) and
/// whose per-entry index is not the identity: entry 1 shares entry 0's name64 row, and takes the
/// second entry row. A reader that paired column row `i` with entry `i` would give entry 1 the wrong
/// name and the wrong row; the index array is the only way to join them.
///
/// Layout: header `[0,0x40)`, an unused group directory `[0x40,0x70)`, the main index array at 0x70
/// (2 columns per entry, 1 byte each), the name64 rows at 0x80 and the 24-byte rows at 0x90.
fn deduplicated_toc(hash_a: u64, hash_b: u64) -> Rpf9Toc {
    let mut bytes = vec![0u8; 0x100];
    let len = bytes.len() as u32;
    // Header fields the index arrays are placed by: no metadata descriptors (n=0, m=0), two columns,
    // no external column, three entries, a one-byte index.
    bytes[0x08..0x0C].copy_from_slice(&len.to_le_bytes()); // split (unused here)
    bytes[0x1A..0x1C].copy_from_slice(&0u16.to_le_bytes()); // n
    bytes[0x1C..0x20].copy_from_slice(&0u32.to_le_bytes()); // m
    bytes[0x20..0x22].copy_from_slice(&2u16.to_le_bytes()); // group_count
    bytes[0x22..0x24].copy_from_slice(&0u16.to_le_bytes()); // external_count
    bytes[0x24..0x28].copy_from_slice(&3u32.to_le_bytes()); // entries
    bytes[0x2C] = 1; // index_width

    // Main index array at 0x70: per entry, [name64 row, row24 row].
    bytes[0x70..0x76].copy_from_slice(&[0, 0, 0, 1, 1, 2]);

    // name64 column rows at 0x80.
    bytes[0x80..0x88].copy_from_slice(&hash_a.to_le_bytes());
    bytes[0x88..0x90].copy_from_slice(&hash_b.to_le_bytes());

    // 24-byte entry rows at 0x90.
    bytes[0x90..0xA8].copy_from_slice(&row24(0x200, 0x0B, 0x100, 0x155));
    bytes[0xA8..0xC0].copy_from_slice(&row24(0x400, 0x00, 0x20, 0x20));
    bytes[0xC0..0xD8].copy_from_slice(&row24(0x800, 0xFF, 0x30, 0x2A));

    Rpf9Toc {
        bytes,
        key_id: 0,
        registry_id: 0,
        entry_count: 3,
        groups: vec![
            Rpf9Group {
                name_hash: GROUP_NAME64,
                count: 2,
                width: 8,
                external: false,
                data: 0x80..0x90,
            },
            Rpf9Group {
                name_hash: GROUP_ENTRY_ROW,
                count: 3,
                width: 24,
                external: false,
                data: 0x90..0xD8,
            },
        ],
    }
}

#[test]
fn the_index_array_joins_a_deduplicated_column_not_by_row_order() {
    let (a, b) = (0x1111_2222_3333_4444, 0x5555_6666_7777_8888);
    let toc = deduplicated_toc(a, b);
    let entries = read_entries(&toc);

    assert_eq!(entries.len(), 3, "one row per entry, not per column row");
    assert_eq!(entries[0].index, 0);
    // Entry 1 shares entry 0's name64 row through the index; a row-order pairing would give it `b`.
    assert_eq!(entries[0].name64, a);
    assert_eq!(
        entries[1].name64, a,
        "the deduplicated row is reached by index, not row order"
    );
    assert_eq!(entries[2].name64, b);
    // Each entry takes its own 24-byte row.
    assert_eq!(entries[0].start, Some(0x200));
    assert_eq!(entries[1].start, Some(0x400));
    assert_eq!(entries[2].start, Some(0x800));
}

#[test]
fn parse_hash_reads_both_widths_and_refuses_junk() {
    assert_eq!(parse_hash("0x12FD3D26"), Some(0x12FD3D26));
    assert_eq!(
        parse_hash("0x092DF78629F7833A"),
        Some(0x092D_F786_29F7_833A)
    );
    assert_eq!(parse_hash("12FD3D26"), None);
    assert_eq!(parse_hash("0xZZ"), None);
    assert_eq!(parse_hash("anim"), None);
    assert_eq!(parse_hash("0x"), None);
}

#[test]
fn entry_extras_decodes_the_full_20_byte_nested_descriptor() {
    // One entry, one 20-byte row column: the whole descriptor decodes, while the entry itself still
    // carries only its proven start (so a paged body is not read against the page-bucket `w0`).
    let mut bytes = vec![0u8; 0x100];
    bytes[0x20..0x22].copy_from_slice(&1u16.to_le_bytes()); // group_count
    bytes[0x24..0x28].copy_from_slice(&1u32.to_le_bytes()); // entries
    bytes[0x2C] = 1; // index_width
                     // main_base = 0x40 + 24*1 = 0x58; one column, one entry: index[0] = row 0.
    bytes[0x58] = 0;
    // The 20-byte row at 0x60: [w0 virtual, w4 flags, w8 stored pages, w12 start/16, w16 type].
    let row: [u32; 5] = [0x1234, 0x0004_0006, 0x11, 0x50, 0x58];
    for (i, w) in row.iter().enumerate() {
        bytes[0x60 + i * 4..0x60 + i * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    let toc = Rpf9Toc {
        bytes,
        key_id: 0,
        registry_id: 0,
        entry_count: 1,
        groups: vec![Rpf9Group {
            name_hash: GROUP_ENTRY_ROW_20,
            count: 1,
            width: 20,
            external: false,
            data: 0x60..0x74,
        }],
    };
    let archive = Gta6Archive {
        toc,
        entries: Vec::new(),
    };
    let extras = archive.entry_extras();
    assert_eq!(extras.len(), 1);
    let nested = extras[0]
        .nested
        .expect("the 20-byte row decodes to a descriptor");
    assert_eq!(nested.virtual_size, 0x1234);
    assert_eq!(nested.flags, 0x0004_0006);
    assert_eq!(nested.stored_pages, 0x11);
    assert_eq!(nested.resource_type, 0x58);
    assert_eq!(
        nested.stored_size(),
        0x11 * 16,
        "16-byte pages scaled to bytes"
    );
    assert!(extras[0].content_hash.is_none());
}

#[test]
fn the_chunk_record_decodes_its_low_half_as_the_chunk_count() {
    let mut bytes = vec![0u8; 0x80];
    bytes[0x20..0x22].copy_from_slice(&1u16.to_le_bytes()); // group_count
    bytes[0x24..0x28].copy_from_slice(&1u32.to_le_bytes()); // entries
    bytes[0x2C] = 1; // index_width
                     // main_base = 0x40 + 24 = 0x58; one column, one entry: index[0] = row 0.
    bytes[0x58] = 0;
    // The chunk record at 0x60: u32[0] is a heap coordinate, u32[1]'s low half is the chunk count.
    bytes[0x60..0x64].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
    bytes[0x64..0x68].copy_from_slice(&0xABCD_1234u32.to_le_bytes());
    let toc = Rpf9Toc {
        bytes,
        key_id: 0,
        registry_id: 0,
        entry_count: 1,
        groups: vec![Rpf9Group {
            name_hash: GROUP_CHUNK_RECORD,
            count: 1,
            width: 8,
            external: false,
            data: 0x60..0x68,
        }],
    };
    let archive = Gta6Archive {
        toc,
        entries: Vec::new(),
    };
    let extra = archive.entry_extra(0).expect("one entry's extras");
    assert_eq!(extra.chunk_count, Some(0x1234), "the second u32's low half");
    assert!(
        archive.entry_extra(1).is_none(),
        "an index past the entry count has no extras"
    );
}
