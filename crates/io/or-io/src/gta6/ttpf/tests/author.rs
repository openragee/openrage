//! Pack textures replaced from image files written here, saved and read back.

use super::*;
use crate::authoring::TextureBuildOptions;
use crate::codec::texture::{save_png, RgbaImage};
use crate::gta6::ttpf_author::{replace_from_image, Replace};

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
