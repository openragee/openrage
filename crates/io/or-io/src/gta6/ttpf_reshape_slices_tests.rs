//! Pack cubes and arrays given a new size, format or mip count, and a 16-byte array tail of eight
//! levels, read back.

use super::*;

/// `slices` chains of `mips` levels each, slice after slice.
fn slices_of(width: u32, height: u32, format: Format, mips: u32, slices: usize) -> Vec<Vec<u8>> {
    (0..slices)
        .flat_map(|s| chain_elements(width, height, format, mips, 40 + s))
        .collect()
}

/// A 16x16 BC7 cube of one row, flags 0: face f's five levels in the slots of tail tile f.
fn small_cube() -> Spec {
    let faces: Vec<u8> = (0..6)
        .flat_map(|face| {
            let levels = chain_of(5, 4, 4, |w, h, level| {
                blocks(w, h, 16, (0x20 * face + level + 1) as u8)
            });
            tail(&levels, &SLOTS_4K_16, 16, TILES_4K_16)
        })
        .collect();
    let mut cube = spec(16, 16, 0x310, 1, 5, vec![Body::Zlib(faces)]);
    (cube.dimension, cube.slices) = (2, 6);
    cube
}

/// A 1024x1024 BC1 array of two slices in 64 KiB tiles, each holding nine levels.
fn small_array() -> Spec {
    let slices: Vec<_> = (0..2)
        .map(|s| {
            chain_of(11, 256, 256, |w, h, level| {
                blocks(w, h, 8, (0x40 * s + level + 1) as u8)
            })
        })
        .collect();
    let piece = |s: usize, j: usize| match j {
        0 => tail(&slices[s][2..], &SLOTS_64K_8, 8, TILES_64K_8),
        1 => tile(&slices[s][1].0, 128, 128, 8, TILES_64K_8),
        _ => tile(&slices[s][0].0, 256, 256, 8, TILES_64K_8),
    };
    let bodies = (0..3)
        .flat_map(|j| (0..2).map(move |s| (s, j)))
        .map(|(s, j)| Body::Zlib(piece(s, j)))
        .collect();
    let mut array = spec(1024, 1024, 0x239, 0, 11, bodies);
    (array.dimension, array.slices) = (5, 2);
    array
}

/// [`textures`] with `extra` put in as texture 1, and what each other texture reads as.
fn with(extra: Spec) -> (Vec<Spec>, Vec<(usize, Vec<u8>)>) {
    let (mut specs, expected) = textures();
    specs.insert(1, extra);
    let others = (expected.into_iter().enumerate())
        .map(|(k, pixels)| (if k == 0 { 0 } else { k + 1 }, pixels))
        .collect();
    (specs, others)
}

#[test]
fn an_array_given_another_size_and_format_lays_each_piece_of_every_slice_in_turn() {
    let (specs, others) = with(small_array());
    let bc7 = format(0x310);
    // 512x512 BC7 in 64 KiB tiles: mips 0 and 1 explicit, mips 2 to 9 in the tail's eight slots.
    let (_dir, mut pack) = pack_of(&specs);
    let levels = slices_of(512, 512, bc7, 10, 2);
    (pack.reshape_levels(1, shape(512, 512, bc7, 10), &levels)).expect("reshapes");
    let entry = pack.entries[1];
    assert_eq!(entry.format_code, 98 << 3 | 2, "flags the explicit levels");
    assert_eq!(
        (entry.mip_count, entry.tile_mode),
        (8, 0),
        "the tail levels held"
    );
    assert_eq!(entry.row_codes, [0; 4]);
    assert_eq!(row_pages(&pack, 1), [16, 16, 16, 16, 64, 64]);
    let read = pack.texture(1).expect("the array reads");
    assert_eq!((read.faces, read.levels), (2, 10));
    assert!(
        read.pixels == levels.concat(),
        "every slice where it was written"
    );
    for (k, want) in &others {
        assert!(
            pack.texture(*k).expect("reads").pixels == *want,
            "texture {k}"
        );
    }
    assert_packed(&pack);
    saved_and_read_back(&pack);

    // Two mips stop above the tail: no tail tile, a row for each of them in each slice.
    let (_dir, mut pack) = pack_of(&specs);
    let levels = slices_of(512, 512, bc7, 2, 2);
    (pack.reshape_levels(1, shape(512, 512, bc7, 2), &levels)).expect("reshapes");
    let entry = pack.entries[1];
    assert_eq!((entry.format_code, entry.mip_count), (98 << 3 | 2, 0));
    assert_eq!(row_pages(&pack, 1), [16, 16, 64, 64]);
    assert!(pack.texture(1).expect("reads").pixels == levels.concat());
    saved_and_read_back(&pack);
}

#[test]
fn a_cube_or_array_shape_the_planner_does_not_cover_is_refused_by_name() {
    let (specs, _) = with(small_cube());
    let (_dir, pack) = pack_of(&specs);
    let refused = |shape: Shape| {
        let mut pack = pack.clone();
        let refusal = pack.reshape_levels(1, shape, &[]).expect_err("refused");
        assert!(!pack.is_relaid(), "a refused reshape moves nothing");
        refusal
    };
    // A cube of 8-byte pixels, and a nibble of 1 that would read as a lone level.
    assert!(matches!(
        refused(shape(16, 16, format(0x050), 1)),
        TtpfError::CubeNotMeasured { index: 1, bytes: 8 }
    ));
    assert!(matches!(
        refused(shape(128, 128, format(0x238), 2)),
        TtpfError::NibbleCannotState { index: 1, mips: 2 }
    ));
    assert!(matches!(
        refused(shape(128, 128, format(0x238), 9)),
        TtpfError::MipsNotPlaced {
            index: 1,
            mips: 9,
            most: 8
        }
    ));
    // Six faces of 1024x1024 BC7 pass the largest row a code states.
    assert!(matches!(
        refused(shape(1024, 1024, format(0x310), 1)),
        TtpfError::RowNotCoded { index: 1 }
    ));
    // Levels for one face where six are planned.
    let mut pack = pack.clone();
    let one = chain_elements(16, 16, format(0x310), 1, 3);
    assert!(matches!(
        pack.reshape_levels(1, shape(16, 16, format(0x310), 1), &one),
        Err(TtpfError::Malformed(_))
    ));
}
