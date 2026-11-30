//! Pack textures given a new size, format or mip count, the textures after them moved, then saved
//! and read back.

use super::*;

/// Linear elements for `mips` levels of a `width` by `height` texture of `format`, differing in every position, level and seed.
fn chain_elements(width: u32, height: u32, format: Format, mips: u32, seed: usize) -> Vec<Vec<u8>> {
    (0..mips)
        .map(|level| {
            let side = |pixels: u32| (pixels >> level).max(1).div_ceil(format.element_side());
            let count = (side(width) * side(height)) as usize * format.element_bytes();
            (0..count)
                .map(|i| (1 + (i * 13 + seed * 7 + level as usize * 31) % 251) as u8)
                .collect()
        })
        .collect()
}

fn shape(width: u32, height: u32, format: Format, mips: u32) -> Shape {
    Shape {
        width,
        height,
        format,
        mips: Some(mips),
    }
}

fn save(pack: &TexturePack) -> Vec<u8> {
    let mut bytes = Vec::new();
    pack.save_to(&mut bytes).expect("the pack saves");
    bytes
}

/// The 4 KiB pages each row of texture `index` decodes to.
fn row_pages(pack: &TexturePack, index: usize) -> Vec<u64> {
    (pack.rows_of(index).expect("rows"))
        .map(|row| pack.size(row) >> 12)
        .collect()
}

/// The 4 KiB tiles of 32x16 8-byte elements a level of `width` by `height` elements takes.
fn tiles_8(width: u32, height: u32) -> u64 {
    u64::from(width.div_ceil(32) * height.div_ceil(16))
}

/// The row-size code of a row of `pages` pages.
fn code_of(pages: u64) -> u8 {
    (1..32)
        .find(|&code| row_code_pages(code).map(u64::from) == Some(pages))
        .expect("a code states the row")
}

/// The directory's file offset, from row 0 of the table.
fn directory_of(bytes: &[u8]) -> usize {
    (u32::from_le_bytes(bytes[16..20].try_into().expect("a row")) & 0xFF_FFFF) as usize * 0x100
}

/// Word `word` of texture `k`'s directory entry.
fn entry_word(bytes: &[u8], k: usize, word: usize) -> u32 {
    let at = directory_of(bytes) + 16 + 16 * k + 4 * word;
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("a word"))
}

/// Every entry starts on the page the one before it ends on, the first after the directory.
fn assert_packed(pack: &TexturePack) {
    for (k, entry) in pack.entries.iter().enumerate() {
        let rows = pack.rows_of(k).expect("rows");
        let start = pack.rows[rows.start].virtual_address;
        assert_eq!(u64::from(entry.page) << 12, start, "texture {k}'s page");
        let before = if k == 0 {
            pack.rows[1].virtual_address
        } else {
            pack.rows[pack.rows_of(k - 1).expect("rows").end].virtual_address
        };
        assert_eq!(start, before, "texture {k} follows the one before it");
    }
    let sentinel = pack.rows[pack.rows.len() - 1];
    assert_eq!(pack.header.virtual_size, sentinel.virtual_address);
    assert_eq!(pack.header.row_count as usize, pack.rows.len());
}

/// Saved and opened again: the same entries, table and textures, and a save of that byte-identical.
fn saved_and_read_back(pack: &TexturePack) -> (tempfile::TempDir, TexturePack) {
    let once = save(pack);
    let (dir, again) = open(&once);
    let again = again.expect("the saved pack opens");
    assert!(!again.is_relaid());
    assert_eq!(again.entries, pack.entries, "entries and keys");
    assert_eq!(
        again.rows, pack.rows,
        "the table the plan holds is the one written"
    );
    assert_eq!(again.header, pack.header);
    for index in 0..pack.entries.len() {
        match (pack.texture(index), again.texture(index)) {
            (Ok(was), Ok(now)) => assert_eq!(was, now, "texture {index}"),
            (Err(was), Err(now)) => assert_eq!(was.to_string(), now.to_string()),
            _ => panic!("texture {index} reads in one pack only"),
        }
    }
    assert_eq!(again.save_layout().expect("plans").rows, again.rows);
    assert!(
        save(&again) == once,
        "saving the saved pack is byte-identical"
    );
    (dir, again)
}

#[test]
fn a_texture_given_a_larger_size_reads_back_and_every_texture_after_it_moves_with_its_rows() {
    let (specs, expected) = textures();
    let (_dir, mut pack) = pack_of(&specs);
    let rows_before = pack.rows.len();
    let old_rows = pack.rows_of(0).expect("rows").len();
    let bc1 = format(0x238);
    let mips = u32::BITS - 1024u32.leading_zeros();
    let levels = chain_elements(1024, 512, bc1, mips, 1);
    (pack.reshape_levels(0, shape(1024, 512, bc1, mips), &levels)).expect("reshapes");
    assert!(pack.is_relaid());

    let read = pack.texture(0).expect("the new texture reads");
    assert_eq!(
        (read.width, read.height, read.format, read.levels),
        (1024, 512, bc1, mips)
    );
    assert!(
        read.pixels == levels.concat(),
        "every mip where it was written"
    );
    for (k, want) in expected.iter().enumerate().skip(1) {
        let texture = pack.texture(k).expect("a moved texture reads");
        assert!(texture.pixels == *want, "texture {k} moved with its rows");
    }
    assert_packed(&pack);

    // A top mip of 128 KiB or more takes flags 3: the tail tile and mip 3 in row 0, then one row
    // for each larger mip.
    let pages = [
        tiles_8(256, 128),
        tiles_8(128, 64),
        tiles_8(64, 32),
        tiles_8(32, 16),
    ];
    let want = [1 + pages[3], pages[2], pages[1], pages[0]];
    assert_eq!(row_pages(&pack, 0), want);
    assert_eq!(pack.rows.len(), rows_before - old_rows + want.len());
    let entry = pack.entries[0];
    assert_eq!(entry.format_code, 71 << 3 | 3);
    assert_eq!(u32::from(entry.mip_count), mips - (want.len() as u32 - 1));
    assert_eq!(entry.row_codes, want.map(code_of));
    assert_eq!(
        entry.tile_mode, 2,
        "four rows whose top row is over 32 pages"
    );
    assert_eq!(entry.key, key_of(0));
    saved_and_read_back(&pack);
}

#[test]
fn a_relaid_save_restates_each_entry_and_keeps_the_bits_no_field_reads() {
    let (specs, expected) = textures();
    let mut bytes = build(&specs);
    let at = directory_of(&bytes) + 16 + 16 * 3;
    for (word, bit) in [(1, 28), (3, 12)] {
        let at = at + 4 * word;
        let value = u32::from_le_bytes(bytes[at..at + 4].try_into().expect("a word")) | 1 << bit;
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    let (_dir, pack) = open(&bytes);
    let mut pack = pack.expect("opens");
    let bc1 = format(0x238);
    let levels = chain_elements(1024, 512, bc1, 4, 7);
    (pack.reshape_levels(0, shape(1024, 512, bc1, 4), &levels)).expect("reshapes");
    let saved = save(&pack);
    assert!(
        entry_word(&saved, 3, 1) & 1 << 28 != 0,
        "layout bit 28 is copied"
    );
    assert!(
        entry_word(&saved, 3, 3) & 1 << 12 != 0,
        "an unread bit is kept"
    );
    assert_eq!(entry_word(&saved, 3, 2) & 0x1F_FFFF, pack.entries[3].page);
    let (_dir, again) = open(&saved);
    let again = again.expect("opens");
    assert_eq!(again.entries, pack.entries);
    assert!(again.texture(3).expect("reads").pixels == expected[3]);
    assert!(again.texture(0).expect("reads").pixels == levels.concat());
}

#[test]
fn each_shape_the_planner_does_not_cover_is_refused_by_name_and_changes_nothing() {
    let (specs, _) = textures();
    let (_dir, pack) = pack_of(&specs);
    let refused = |index: usize, shape: Shape| {
        let mut pack = pack.clone();
        let refusal = pack.reshape_levels(index, shape, &[]).expect_err("refused");
        assert!(!pack.is_relaid(), "a refused reshape moves nothing");
        refusal
    };
    let bc1 = format(0x238);

    // R16F's 4 KiB tail has no measured slot: mip 2 of 128x64 would lie in it.
    assert!(matches!(
        refused(0, shape(128, 64, format(0x1B0), 3)),
        TtpfError::MipsNotPlaced {
            index: 0,
            mips: 3,
            most: 2
        }
    ));
    assert!(matches!(
        refused(0, shape(128, 64, bc1, 0)),
        TtpfError::MipsNotPlaced { mips: 0, .. }
    ));
    assert!(matches!(
        refused(0, shape(16385, 4, bc1, 1)),
        TtpfError::ShapeTooLarge {
            index: 0,
            width: 16385,
            height: 4
        }
    ));
    // A 6 MiB top mip is no whole number of 4 MiB rows.
    assert!(matches!(
        refused(0, shape(4096, 3072, bc1, 1)),
        TtpfError::RowNotCoded { index: 0 }
    ));
    assert!(matches!(
        refused(9, shape(128, 64, bc1, 1)),
        TtpfError::NoSuchTexture { index: 9, count: 4 }
    ));

    // No array in 4 KiB tiles is measured.
    let mut array = spec(16, 16, 0x311, 1, 1, vec![Body::Zlib(vec![1; 0x2000])]);
    (array.dimension, array.slices) = (5, 2);
    let (_dir, mut arrays) = pack_of(&[array]);
    assert!(matches!(
        arrays.reshape_levels(0, shape(16, 16, bc1, 1), &[]),
        Err(TtpfError::ReshapeShape { index: 0 })
    ));

    let whole = build(&specs);
    let (_dir, short) = open(&whole[..whole.len() - 0x100]);
    let mut short = short.expect("a short pack opens");
    assert!(matches!(
        short.reshape_levels(0, shape(128, 64, bc1, 1), &[]),
        Err(TtpfError::NotWhole)
    ));

    // Levels of another count than the plan places are refused after planning.
    assert!(matches!(
        refused(1, shape(512, 256, format(0x310), 1)),
        TtpfError::Malformed(_)
    ));

    assert_eq!(
        Format::of_grc(GrcTextureFormat::DXT1, true),
        Format::of_dxgi(72)
    );
    assert_eq!(
        Format::of_grc(GrcTextureFormat::BC7, false),
        Format::of_dxgi(98)
    );
    assert_eq!(Format::of_grc(GrcTextureFormat::A1R5G5B5, false), None);
}

#[path = "ttpf_reshape_slices_tests.rs"]
mod slices;
#[path = "ttpf_reshape_volume_tests.rs"]
mod volume;
