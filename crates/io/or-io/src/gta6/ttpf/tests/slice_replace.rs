//! One slice of a cube, an array or a one-level volume replaced alone, in packs built here.

use super::*;

/// Made-up bytes, none zero, `n` of them, from `seed`.
fn bytes(n: usize, seed: usize) -> Vec<u8> {
    (0..n)
        .map(|i| (1 + (i * 11 + seed * 37) % 251) as u8)
        .collect()
}

fn saved(pack: &TexturePack) -> Vec<u8> {
    let mut out = Vec::new();
    pack.save_to(&mut out).expect("the pack saves");
    out
}

/// `pack`'s texture `index` with slice `slice` replaced by `levels`: every other slice reads as
/// before, that slice reads as `levels`, and a save reopens to the same texture and saves again
/// byte for byte.
fn replaces_alone(pack: &mut TexturePack, index: usize, slice: u32, levels: &[Vec<u8>]) {
    let before = pack.texture(index).expect("it reads");
    pack.replace_slice_levels(index, slice, levels)
        .expect("the slice is replaced");
    let after = pack.texture(index).expect("it reads after");
    for face in 0..before.faces {
        let (was, now) = (before.face(face), after.face(face));
        match face == slice {
            true => assert_eq!(now.expect("the slice").pixels, levels.concat()),
            false => assert_eq!(now, was, "slice {face} is kept"),
        }
    }
    let once = saved(pack);
    let (_dir, again) = open(&once);
    let again = again.expect("the saved pack opens");
    assert_eq!(again.texture(index).expect("it reads saved"), after);
    assert!(
        saved(&again) == once,
        "saving a saved pack is byte-identical"
    );
}

#[test]
fn an_array_s_slice_is_replaced_alone_in_its_64_kib_tiles() {
    // BC7 512×256 of one level, two slices of one 128 KiB chain each, piece by piece.
    let mut array = spec(512, 256, 0x310, 0, 1, vec![Body::Zlib(bytes(0x40000, 1))]);
    (array.dimension, array.slices) = (5, 2);
    let (_dir, mut pack) = pack_of(&[array]);
    replaces_alone(&mut pack, 0, 1, &[bytes(128 * 64 * 16, 2)]);
    assert!(matches!(
        pack.replace_slice_levels(0, 2, &[]),
        Err(TtpfError::NoSuchSlice {
            index: 0,
            slice: 2,
            slices: 2
        })
    ));
}

#[test]
fn a_one_level_volume_s_z_plane_is_replaced_and_one_of_two_levels_is_refused() {
    // RGBA8 8×16×8: one 4 KiB tile, one z-slab.
    let mut volume = spec(8, 16, 0x0E0, 1, 1, vec![Body::Zlib(bytes(0x1000, 5))]);
    (volume.dimension, volume.slices) = (3, 8);
    let (_dir, mut pack) = pack_of(&[volume]);
    replaces_alone(&mut pack, 0, 3, &[bytes(8 * 16 * 4, 6)]);

    // Two levels: level 0's tile, then the tail tile holding level 1.
    let mut volume = spec(8, 16, 0x0E0, 1, 2, vec![Body::Zlib(bytes(0x2000, 7))]);
    (volume.dimension, volume.slices) = (3, 8);
    let (_dir, mut pack) = pack_of(&[volume]);
    assert!(pack.texture(0).is_ok(), "the volume reads");
    assert!(matches!(
        pack.replace_slice_levels(0, 0, &[]),
        Err(TtpfError::VolumeLevels { index: 0, mips: 2 })
    ));
}
