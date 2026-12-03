//! A pack whose BC1 body is stored through the BCPack coder, coded here from made-up blocks.

use super::*;
use crate::gta6::bcpack::tests::{bc1_lanes, encode};
use crate::gta6::bcpack::BcPackError;

/// [`textures`] with texture 0's stored top mip coded as a body of codec kind 1 instead.
fn coded() -> (Vec<Spec>, Vec<Vec<u8>>) {
    let (mut specs, expected) = textures();
    let Body::Stored(tiled) = &specs[0].bodies[1] else {
        panic!("texture 0's second body is its stored top mip");
    };
    let packed = Body::Packed {
        kind: 1,
        stored: encode(1, &bc1_lanes(tiled)),
        decoded: tiled.len() as u64,
    };
    specs[0].bodies[1] = packed;
    (specs, expected)
}

#[test]
fn a_bc1_body_through_the_coder_reads_as_the_blocks_it_codes() {
    let (specs, expected) = coded();
    let (_dir, pack) = pack_of(&specs);
    let row = pack.rows_of(0).expect("rows").start + 1;
    assert_eq!(pack.rows[row].kind, 1);
    pack.check(0)
        .expect("a BC1 coder body is one the pack reads");
    let texture = pack.texture(0).expect("reads");
    assert_eq!(texture.levels, 7);
    assert!(
        texture.pixels == expected[0],
        "every level, the top mip decoded"
    );
}

#[test]
fn a_bc1_body_that_does_not_decode_is_refused_by_its_row_and_the_coder_says_why() {
    let (mut specs, _) = coded();
    let Body::Packed { stored, .. } = &mut specs[0].bodies[1] else {
        panic!("coded");
    };
    stored.truncate(stored.len() / 2);
    let (_dir, pack) = pack_of(&specs);
    let row = pack.rows_of(0).expect("rows").start + 1;
    let refused = pack.texture(0).expect_err("its top mip is cut short");
    assert!(
        matches!(
            refused,
            TtpfError::BcPack { row: r, kind: 1, source: BcPackError::Truncated { .. } } if r == row
        ),
        "{refused}"
    );
    assert!(pack.texture(1).is_ok(), "the other textures read");
}

#[test]
fn default_opened_pack_decodes_bc2_and_bundled_modes_via_row_image_and_texture() {
    let bc2_lanes = {
        let mut l = vec![vec![0u16; 512]; 15];
        l[2][0] = 2;
        l[10][0] = 4;
        l[13][0] = 1;
        l
    };
    let bc2_stream = encode(2, &bc2_lanes);
    let bc2_tiled = bcpack::decode(2, &bc2_stream, 4096).expect("BC2 decodes");

    let make_12_stream = |kind: u8| -> (Vec<u8>, Vec<u8>) {
        let mut l = vec![vec![0u16; 512]; 12];
        l[3][0] = 2;
        l[7][1] = 3;
        l[9][2] = 1;
        let s = encode(kind, &l);
        let b = bcpack::decode(kind, &s, 4096).expect("bundled decode");
        (s, b)
    };
    let (bc3_stream, bc3_tiled) = make_12_stream(3);
    let (bc4_stream, bc4_tiled) = make_12_stream(4);
    let (bc5_stream, bc5_tiled) = make_12_stream(5);

    // Minimal valid BC7 body encoded through the bundled tables.
    let mut bc7_block = [0u8; 16];
    bc7_block[0] = 0x40;
    let bc7_blocks = bc7_block.repeat(256);
    let bc7_stream = bcpack::encode::encode(7, &bc7_blocks, Some(bcpack::bundled_tables()))
        .expect("BC7 encodes");
    let bc7_tiled = bcpack::decode(7, &bc7_stream, 4096).expect("BC7 bundled decode");

    let specs = vec![
        spec(
            64,
            64,
            74 << 3,
            1,
            1,
            vec![Body::Packed {
                kind: 2,
                stored: bc2_stream,
                decoded: 4096,
            }],
        ),
        spec(
            64,
            64,
            77 << 3,
            1,
            1,
            vec![Body::Packed {
                kind: 3,
                stored: bc3_stream,
                decoded: 4096,
            }],
        ),
        spec(
            128,
            64,
            80 << 3,
            1,
            1,
            vec![Body::Packed {
                kind: 4,
                stored: bc4_stream,
                decoded: 4096,
            }],
        ),
        spec(
            64,
            64,
            83 << 3,
            1,
            1,
            vec![Body::Packed {
                kind: 5,
                stored: bc5_stream,
                decoded: 4096,
            }],
        ),
        spec(
            64,
            64,
            98 << 3,
            1,
            1,
            vec![Body::Packed {
                kind: 7,
                stored: bc7_stream,
                decoded: 4096,
            }],
        ),
    ];
    let (_dir, pack) = pack_of(&specs);
    let expected_bodies = [bc2_tiled, bc3_tiled, bc4_tiled, bc5_tiled, bc7_tiled];
    let mut file = File::open(pack.path()).expect("opens");
    for (idx, body) in expected_bodies.iter().enumerate() {
        let row = pack.rows_of(idx).expect("rows").start;
        assert_eq!(&pack.decode_row(row).expect("decode_row"), body);
        assert_eq!(
            &pack
                .decode_row_with(&mut file, row)
                .expect("decode_row_with"),
            body
        );
        let va = pack.rows[row].virtual_address;
        assert_eq!(&pack.image(va, 4096).expect("image"), body);
        let tex = pack.texture(idx).expect("texture");
        assert_eq!(tex.levels, 1);
        assert_eq!(tex.pixels.len(), 4096);
    }
    assert!(matches!(pack.decode_row(0), Err(TtpfError::Malformed(_))));
    assert!(matches!(
        pack.decode_row(pack.rows.len() - 1),
        Err(TtpfError::Malformed(_))
    ));
}

#[test]
fn texture_raw_keeps_signed_bc6h_blocks_without_float_expansion() {
    // 64x64 Bc6hSf16 (DXGI 96 -> code 96 << 3) lone 4 KiB tile of valid mode-11 blocks.
    let mut block = [0u8; 16];
    block[0] = 0x03;
    let linear = block.repeat(256);
    let tiled = tile(&linear, 16, 16, 16, TILES_4K_16);
    let (_dir, pack) = pack_of(&[spec(64, 64, 96 << 3, 1, 1, vec![Body::Stored(tiled)])]);

    let raw = pack.texture_raw(0).expect("texture_raw succeeds");
    assert_eq!(raw.levels, 1);
    assert_eq!(raw.pixels, linear);

    let expanded = pack.texture(0).expect("texture succeeds");
    assert_eq!(expanded.levels, 1);
    assert_eq!(expanded.pixels.len(), 64 * 64 * 16);
}
