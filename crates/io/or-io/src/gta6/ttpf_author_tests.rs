//! Pack textures replaced from image files written here, saved and read back.

use super::*;
use crate::authoring::TextureBuildOptions;
use crate::codec::texture::{save_png, to_dds, RgbaImage};
use crate::gta6::ttpf_author::{replace_from_image, AuthorError, Replace};

/// A 128x64 BC1 texture in one 4 KiB tile, a lone level.
fn bc1() -> Spec {
    spec(128, 64, 0x238, 1, 1, vec![Body::Stored(vec![0x77; 0x1000])])
}

fn linear() -> Replace {
    Replace {
        build: TextureBuildOptions {
            srgb: false,
            ..TextureBuildOptions::default()
        },
        ..Replace::default()
    }
}

/// A solid red PNG of `width` by `height` in `dir`.
fn red_png(dir: &Path, width: u32, height: u32) -> PathBuf {
    let path = dir.join(format!("red_{width}x{height}.png"));
    let image = RgbaImage {
        width,
        height,
        data: [0xFF, 0, 0, 0xFF].repeat((width * height) as usize),
        is_srgb: false,
    };
    save_png(&path, &image).expect("the PNG is written");
    path
}

/// The pack saved to a new file beside it, opened again.
fn saved_and_opened(pack: &TexturePack, dir: &Path) -> TexturePack {
    let path = dir.join("saved.ttpf");
    let mut bytes = Vec::new();
    pack.save_to(&mut bytes).expect("the pack saves");
    std::fs::write(&path, bytes).expect("written");
    TexturePack::open(&path).expect("the saved pack opens")
}

fn is_red(texture: &Texture) -> bool {
    let image = decode_level(texture, 0).expect("decodes");
    (image.data.chunks(4)).all(|p| p[0] > 0xF0 && p[1] < 0x10 && p[2] < 0x10)
}

#[test]
fn a_texture_replaced_from_a_png_reads_back_with_the_new_pixels_under_its_old_key() {
    let (dir, mut pack) = pack_of(&[bc1(), bc1()]);
    let before = pack.texture(0).expect("reads");
    let png = red_png(dir.path(), 128, 64);
    assert!(!is_red(&pack.texture(1).expect("reads")), "not red before");
    assert_eq!(
        replace_from_image(&mut pack, 1, 0, &png, &linear()).expect("replaced"),
        1
    );
    let saved = saved_and_opened(&pack, dir.path());
    assert_eq!(saved.entries.len(), 2);
    assert_eq!(
        saved.entries[1].key,
        key_of(1),
        "the key, the name's hash, is kept"
    );
    assert_eq!(saved.entries[1], pack.entries[1], "the entry is as it was");
    assert!(
        is_red(&saved.texture(1).expect("reads")),
        "the image's pixels"
    );
    assert_eq!(
        saved.texture(0).expect("reads"),
        before,
        "the other texture is untouched"
    );
}

#[test]
fn an_image_of_another_size_is_refused_unless_it_is_resampled_to_the_texture() {
    let (dir, mut pack) = pack_of(&[bc1(), bc1()]);
    let small = red_png(dir.path(), 64, 32);
    let refused = replace_from_image(&mut pack, 1, 0, &small, &linear());
    assert!(
        matches!(
            refused,
            Err(AuthorError::ImageSize {
                index: 1,
                width: 128,
                height: 64,
                got: (64, 32)
            })
        ),
        "{refused:?}"
    );
    let resize = Replace {
        resize: true,
        ..linear()
    };
    replace_from_image(&mut pack, 1, 0, &small, &resize).expect("resampled");
    let saved = saved_and_opened(&pack, dir.path());
    let texture = saved.texture(1).expect("reads");
    assert_eq!(
        (texture.width, texture.height),
        (128, 64),
        "the texture's size"
    );
    assert!(is_red(&texture));
}

/// A texture of format `code` in one 4 KiB tile, its one body stored through the coder's mode `kind` in a stream nothing reads.
fn coded(code: u16, kind: u8) -> Spec {
    let (width, height) = match format(code).element_bytes() {
        8 => (128, 64),
        _ => (64, 64),
    };
    let body = Body::Coded {
        kind,
        decoded: 0x1000,
    };
    spec(width, height, code, 1, 1, vec![body])
}

#[test]
fn a_bcpack_coded_texture_is_replaced_in_coded_rows_where_its_mode_encodes_else_zlib_rows() {
    let bc7 = crate::authoring::is_encodable(crate::codec::texture::GrcTextureFormat::BC7);
    // The coder's mode, the texture's format code, and the channels its blocks hold.
    for (kind, code, channels) in [
        (1, 0x238, 3),
        (3, 0x268, 3),
        (4, 0x280, 1),
        (5, 0x298, 2),
        (7, 0x310, 3),
    ] {
        let (dir, mut pack) = pack_of(&[bc1(), coded(code, kind)]);
        let (width, height) = (pack.entries[1].width, pack.entries[1].height);
        let small = red_png(dir.path(), width / 2, height / 2);
        let resize = Replace {
            resize: true,
            ..linear()
        };
        let replaced = replace_from_image(&mut pack, 1, 0, &small, &resize);
        if kind == 7 && !bc7 {
            assert!(
                matches!(
                    replaced,
                    Err(AuthorError::Ttpf(TtpfError::ReplaceFormat { index: 1, .. }))
                ),
                "{replaced:?}"
            );
            continue;
        }
        assert_eq!(replaced.expect("replaced"), 1, "BC{kind}");
        let saved = saved_and_opened(&pack, dir.path());
        assert_eq!(
            saved.entries[1], pack.entries[1],
            "BC{kind}: the entry is as it was"
        );
        // BC1 encodes with no table supplied; BC3, BC4 and BC5 have no encoder, and BC7 is coded
        // only through tables the user supplied.
        let want = if kind == 1 { 1 } else { KIND_ZLIB };
        let rows = saved.rows_of(1).expect("its rows");
        assert!(
            saved.rows[rows].iter().all(|row| row.kind == want),
            "BC{kind}: rows of codec kind {want}"
        );
        match pack.recoded(1) {
            Some(Ok(1)) => assert_eq!(kind, 1),
            Some(Err(why)) => assert!(kind != 1 && why.contains(&format!("BC{kind}")), "{why}"),
            other => panic!("BC{kind}: {other:?}"),
        }
        let texture = saved.texture(1).expect("reads with no table of the coder");
        assert_eq!((texture.width, texture.height), (width, height));
        let image = decode_level(&texture, 0).expect("decodes");
        let red = |p: &[u8]| p[0] > 0xF0 && p[1..channels].iter().all(|&c| c < 0x10);
        assert!(
            image.data.chunks(4).all(red),
            "BC{kind}: the image's pixels"
        );
    }
}

#[test]
fn a_coded_texture_replaced_by_a_picture_of_another_size_reopens_at_its_own_size_coded() {
    let shipped = crate::gta6::bcpack::encode::encode(1, &solid_bc1(32, 16, 0), None);
    let body = Body::Packed {
        kind: 1,
        stored: shipped.expect("BC1 encodes"),
        decoded: 0x1000,
    };
    let (dir, mut pack) = pack_of(&[bc1(), spec(128, 64, 0x238, 1, 1, vec![body])]);
    let wide = red_png(dir.path(), 200, 30);
    let resize = Replace {
        resize: true,
        ..linear()
    };
    assert_eq!(
        replace_from_image(&mut pack, 1, 0, &wide, &resize).expect("resampled"),
        1
    );
    assert_eq!(pack.recoded(1), Some(Ok(1)), "coded through BC1 again");
    let saved = saved_and_opened(&pack, dir.path());
    let rows = saved.rows_of(1).expect("its rows");
    assert!(saved.rows[rows].iter().all(|row| row.kind == 1), "BC1 rows");
    assert_eq!(saved.entries[1], pack.entries[1], "the entry is as it was");
    let texture = saved
        .texture(1)
        .expect("reads through BC1's built-in tables");
    assert_eq!((texture.width, texture.height), (128, 64));
    assert!(is_red(&texture), "the picture's pixels within BC1's error");
    assert!(
        texture.pixels == pack.texture(1).expect("reads").pixels,
        "the coded rows decode to the blocks written"
    );
}

#[test]
fn a_bc6h_coded_texture_takes_a_dds_of_its_blocks_and_refuses_a_picture_by_name() {
    let (dir, mut pack) = pack_of(&[bc1(), coded(0x2F8, 6)]);
    let png = red_png(dir.path(), 64, 64);
    let refused = replace_from_image(&mut pack, 1, 0, &png, &linear());
    assert!(
        matches!(
            refused,
            Err(AuthorError::Ttpf(TtpfError::ReplaceFormat { index: 1, .. }))
        ),
        "{refused:?}"
    );
    let mine = blocks(16, 16, 16, 6);
    let texture = Texture {
        width: 64,
        height: 64,
        format: format(0x2F8),
        levels: 1,
        faces: 1,
        pixels: mine.clone(),
    };
    let dds = dir.path().join("bc6h.dds");
    (to_dds(&texture).and_then(|d| d.save(&dds))).expect("the DDS is written");
    let copy = Replace {
        dds_mips: true,
        ..linear()
    };
    assert_eq!(
        replace_from_image(&mut pack, 1, 0, &dds, &copy).expect("copied"),
        1
    );
    let saved = saved_and_opened(&pack, dir.path());
    let rows = saved.rows_of(1).expect("its rows");
    assert!(saved.rows[rows].iter().all(|row| row.kind == KIND_ZLIB));
    assert!(
        saved.texture(1).expect("reads").pixels == mine,
        "block for block"
    );
}

#[test]
fn a_coded_cube_array_or_volume_is_refused_by_its_mode_s_name() {
    let mut array = coded(0x238, 3);
    (array.dimension, array.slices, array.tile_mode) = (5, 2, 0);
    let (dir, mut pack) = pack_of(&[bc1(), array]);
    let png = red_png(dir.path(), 128, 64);
    let refused = replace_from_image(&mut pack, 1, 1, &png, &linear()).expect_err("refused");
    assert!(
        matches!(refused, AuthorError::BcPackSlices { index: 1, kind: 3 }),
        "{refused:?}"
    );
    assert!(refused.to_string().contains("BC3"), "{refused}");
    replace_from_image(&mut pack, 0, 0, &png, &linear()).expect("a stored texture is replaced");
}

#[test]
fn a_dds_of_the_texture_s_format_has_its_blocks_copied_and_another_format_is_refused() {
    let (dir, mut pack) = pack_of(&[bc1(), bc1()]);
    let mine = blocks(32, 16, 8, 9);
    let dds = |code: u16, pixels: Vec<u8>, name: &str| {
        let texture = Texture {
            width: 128,
            height: 64,
            format: format(code),
            levels: 1,
            faces: 1,
            pixels,
        };
        let path = dir.path().join(name);
        to_dds(&texture)
            .and_then(|d| d.save(&path))
            .expect("the DDS is written");
        path
    };
    let copy = Replace {
        dds_mips: true,
        ..linear()
    };
    let bc1_dds = dds(0x238, mine.clone(), "bc1.dds");
    assert_eq!(
        replace_from_image(&mut pack, 1, 0, &bc1_dds, &copy).expect("copied"),
        1
    );
    let saved = saved_and_opened(&pack, dir.path());
    assert!(
        saved.texture(1).expect("reads").pixels == mine,
        "block for block"
    );

    let bc3_dds = dds(0x268, blocks(32, 16, 16, 3), "bc3.dds");
    let refused = replace_from_image(&mut pack, 1, 0, &bc3_dds, &copy);
    assert!(
        matches!(refused, Err(AuthorError::DdsMips { index: 1, .. })),
        "{refused:?}"
    );
    let png = red_png(dir.path(), 128, 64);
    let refused = replace_from_image(&mut pack, 1, 0, &png, &copy);
    assert!(
        matches!(refused, Err(AuthorError::DdsMips { index: 1, .. })),
        "{refused:?}"
    );
}

/// A few coded 2D textures of each mode in the Xbox build's loose packs, of a format the tree
/// encodes, replaced in memory and read back through their new zlib rows; nothing is written.
#[test]
fn coded_textures_of_the_xbox_build_read_back_as_the_picture_they_are_replaced_from() {
    /// The largest range replaced, and the most textures of one mode.
    const LARGEST: u64 = 16 << 20;
    const EACH_MODE: usize = 4;
    let root = std::env::var_os("OPENRAGE_GTA6_BUILD")
        .map(PathBuf::from)
        .filter(|root| root.join("data").is_dir() && !root.join("eboot.bin").is_file());
    let Some(root) = root else {
        or_test_support::skip_install(
            "coded textures of an Xbox build replaced in memory",
            format_args!("set OPENRAGE_GTA6_BUILD to an Xbox build"),
        );
        return;
    };
    let (mut packs, mut folders) = (Vec::new(), vec![root]);
    while let Some(folder) = folders.pop() {
        for path in (std::fs::read_dir(&folder).into_iter().flatten().flatten()).map(|e| e.path()) {
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|ext| ext == "ttpf") {
                packs.push(path);
            }
        }
    }
    packs.sort();
    let build = linear().build;
    let mut replaced: std::collections::BTreeMap<u8, usize> = Default::default();
    let mut recoded: std::collections::BTreeMap<u8, usize> = Default::default();
    let mut refused: std::collections::BTreeMap<String, usize> = Default::default();
    for path in &packs {
        let mut pack = match TexturePack::open(path) {
            Ok(pack) => pack,
            Err(e) => {
                *refused.entry(format!("pack: {e}")).or_default() += 1;
                continue;
            }
        };
        for index in 0..pack.entries.len() {
            let Some(kind) = crate::gta6::ttpf_author::bcpack_kind(&pack, index) else {
                continue;
            };
            let entry = pack.entries[index];
            let (Some(range), Some(format)) = (pack.range_of(index), entry.format()) else {
                continue;
            };
            let flat = matches!((entry.dimension, entry.slices), (1 | 5, 1));
            if replaced.get(&kind).is_some_and(|&n| n >= EACH_MODE)
                || !flat
                || range.end - range.start > LARGEST
                || !crate::authoring::is_encodable(format.stored())
            {
                continue;
            }
            let image = RgbaImage {
                width: entry.width,
                height: entry.height,
                data: [0xFF, 0, 0, 0xFF].repeat((entry.width * entry.height) as usize),
                is_srgb: false,
            };
            if let Err(e) = pack.replace(index, &image, &build) {
                *refused
                    .entry(e.to_string().chars().take(60).collect())
                    .or_default() += 1;
                continue;
            }
            let at = format!("{} texture {index}", path.display());
            let texture = pack.texture(index).unwrap_or_else(|e| panic!("{at}: {e}"));
            let top = decode_level(&texture, 0).unwrap_or_else(|e| panic!("{at}: {e}"));
            assert!(top.data.chunks(4).all(|p| p[0] > 0xF0), "{at}");
            pack.save_layout().unwrap_or_else(|e| panic!("{at}: {e}"));
            // BC1 encodes with no table supplied, so each of its rows is coded again.
            match pack.recoded(index) {
                Some(Ok(_)) => *recoded.entry(kind).or_default() += 1,
                Some(Err(why)) if kind == 1 => panic!("{at}: BC1 not coded again: {why}"),
                Some(Err(_)) => {}
                None => panic!("{at}: a coded texture's rows say nothing of the coder"),
            }
            *replaced.entry(kind).or_default() += 1;
            *pack.replaced_mut() = Replaced::default();
        }
    }
    println!(
        "{} packs: coded textures replaced by mode {replaced:?}, coded again {recoded:?}, \
         refused {refused:?}",
        packs.len()
    );
    assert!(
        !replaced.is_empty(),
        "no coded texture of the build was replaced"
    );
}
