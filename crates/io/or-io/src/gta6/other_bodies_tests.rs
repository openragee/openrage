use super::*;

fn le16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn le32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn floats(out: &mut Vec<u8>, v: [f32; 6]) {
    v.iter()
        .for_each(|f| out.extend_from_slice(&f.to_le_bytes()));
}

const CARRIED: [u8; 7] = [0x41, 0x07, 0xC3, 0x00, 0x5A, 0x19, 0xE2];
// Tile 3 of 36 along X and 5 of 41 along Y.
const TILE_BOUNDS: [f32; 6] = [1_024.0, 2_560.0, -120.0, 1_536.0, 3_072.0, 333.0];

/// A 3 x 2 little-endian height map, built byte by byte.
fn pamh() -> Vec<u8> {
    let mut out = b"PAMH\x01".to_vec();
    out.extend_from_slice(&CARRIED);
    le16(&mut out, 3);
    le16(&mut out, 2);
    floats(&mut out, TILE_BOUNDS);
    le32(&mut out, 2 * 8 + 2 * 6);
    for row in 0..2u32 {
        le16(&mut out, 0);
        le16(&mut out, 3);
        le32(&mut out, row * 3);
    }
    out.extend_from_slice(&[9, 8, 7, 6, 5, 4]);
    out.extend_from_slice(&[1, 2, 3, 0, 1, 2]);
    out
}

#[test]
fn a_little_endian_height_map_reads_carries_its_seven_bytes_and_saves_identical() {
    let bytes = pamh();
    let map = Gta6HeightMap::open(&bytes).expect("opens");
    assert_eq!(map.carried, CARRIED);
    assert_eq!((map.grid.num_cols, map.grid.num_rows), (3, 2));
    assert_eq!(map.grid.max, [9, 8, 7, 6, 5, 4]);
    assert_eq!(map.grid.min, [1, 2, 3, 0, 1, 2]);
    assert_eq!(map.grid.bounds_max, [1_536.0, 3_072.0, 333.0]);
    assert_eq!(map.grid.flags, HeightMap::RLE_DATA);
    assert_eq!(map.tile(), Some((512.0, [2, 5])));
    assert_eq!(map.save().expect("saves"), bytes);
}

/// A span grid over rows 5 and 6: three live spans and an empty one, four cells a plane.
fn span_grid(kind: u32, a: u32, b: u32) -> Vec<u8> {
    let mut out = vec![1, 0, 1, 2];
    [128, 128].iter().for_each(|v| le16(&mut out, *v));
    le32(&mut out, kind);
    [128, 128, 5, 7].iter().for_each(|v| le16(&mut out, *v));
    [a, b, 4].iter().for_each(|v| le32(&mut out, *v));
    for (start, end, offset) in [(2u16, 4u16, -2i32), (10, 11, -8), (0, 1, 3), (5, 5, 0)] {
        le16(&mut out, start);
        le16(&mut out, end);
        le32(&mut out, offset as u32);
    }
    out.extend_from_slice(&[11, 12, 13, 14, 21, 22, 23, 24]);
    out
}

/// A word whose low half is its high half's low byte with bit 7 set.
const WORD: u32 = 0x3B40_00C0;

#[test]
fn a_span_grid_reads_its_two_planes_and_saves_identical() {
    let bytes = span_grid(1, 0, WORD);
    assert_eq!(
        OtherBody::of(&bytes, bytes.len() as u64),
        Some(OtherBody::SpanGrid)
    );
    let grid = SpanGrid::open(&bytes).expect("opens");
    assert_eq!((grid.kind, grid.first_row, grid.a, grid.b), (1, 5, 0, WORD));
    assert_eq!(grid.word(), WORD);
    assert_eq!(grid.spans.len(), 2);
    assert_eq!(
        grid.spans[0][1],
        GridSpan {
            start: 10,
            end: 11,
            offset: -8
        }
    );
    assert_eq!(grid.planes, [vec![11, 12, 13, 14], vec![21, 22, 23, 24]]);
    assert_eq!(grid.save().expect("saves"), bytes);
    let mut uneven = grid;
    uneven.planes[1].pop();
    assert!(uneven.save().is_err());
}

/// A MoVE network head with two A hashes, one B hash, two D entries and five bytes after the root.
fn move_network() -> Vec<u8> {
    let mut out = b"MoVE".to_vec();
    out.push(0x13);
    out.extend_from_slice(&[0; 15]);
    le32(&mut out, 0x1234_5678);
    le32(&mut out, 0);
    le32(&mut out, 0);
    [2, 0xA1, 0xA2, 1, 0xB1, 1, 2]
        .iter()
        .for_each(|v| le32(&mut out, *v));
    for (hash, byte) in [(0xD1u32, 0u8), (0xD2, 2)] {
        le32(&mut out, hash);
        out.push(byte);
    }
    out.extend_from_slice(&[0; 10]);
    le16(&mut out, 22);
    le16(&mut out, 0);
    le32(&mut out, 0x0BAD_F00D);
    out.extend_from_slice(&[1, 2, 3, 4, 5]);
    let length = (out.len() - 0x2E - 5 * 2) as u32;
    out[0x18..0x1C].copy_from_slice(&length.to_le_bytes());
    out
}

#[test]
fn a_move_network_head_reads_its_lists_and_root_and_saves_identical() {
    let bytes = move_network();
    let head = MoveNetworkHead::open(&bytes).expect("opens");
    assert_eq!(head.name_hash, 0x1234_5678);
    assert_eq!((head.list_a, head.list_b), (vec![0xA1, 0xA2], vec![0xB1]));
    assert_eq!(head.word_after_b, 1);
    assert_eq!(head.list_d, [(0xD1, 0), (0xD2, 2)]);
    assert_eq!(
        (head.root_type, head.root_index, head.root_id),
        (22, 0, 0x0BAD_F00D)
    );
    assert_eq!(head.rest, [1, 2, 3, 4, 5]);
    assert_eq!(
        MoveNetworkHead::open(&bytes).unwrap().save().unwrap(),
        bytes
    );
}
