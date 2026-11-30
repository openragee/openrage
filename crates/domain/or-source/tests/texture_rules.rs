//! What `textures.json` asks for beyond the defaults, each held to a value computed another way:
//! channels packed from separate images, only the changed blocks of a DDS re-encoded, and BC7.

mod common;

use std::fs;
use std::path::Path;

use common::*;
use or_io::authoring::{encode_texture_with_options, EncodeQuality, TextureBuildOptions};
use or_io::codec::texture::{GrcTextureFormat, MipFilter, RgbaImage, TextureSource};
use serde_json::{json, Value};

const DXT1: GrcTextureFormat = GrcTextureFormat::DXT1;
const DXT5: GrcTextureFormat = GrcTextureFormat::DXT5;
const DXN: GrcTextureFormat = GrcTextureFormat::DXN;
const BC7: GrcTextureFormat = GrcTextureFormat::BC7;
const BGRA: GrcTextureFormat = GrcTextureFormat::A8R8G8B8;
const L8: GrcTextureFormat = GrcTextureFormat::L8;

/// What a compile is asked for when a rule says nothing: box filter, normal quality, a linear DDS.
fn options(levels: u32, srgb: bool) -> TextureBuildOptions {
    TextureBuildOptions {
        mip_levels: Some(levels),
        filter: MipFilter::Box,
        srgb,
        quality: EncodeQuality::Normal,
        allow_npot: false,
        ..TextureBuildOptions::default()
    }
}

/// The mips a texture of `name` holds, one `Vec` per level.
fn texture_mips(bytes: &[u8], name: &str) -> Vec<Vec<u8>> {
    mips(
        legacy(bytes)
            .get(name)
            .unwrap_or_else(|| panic!("no {name}")),
    )
}

/// Saves the exact decode of mip 0 beside the DDS, as an editor would write an image it never touched.
fn export(folder: &Path, dictionary: &[u8], name: &str) -> RgbaImage {
    let image = level(dictionary, name, 0);
    save_image(&folder.join("textures").join(format!("{name}.png")), &image);
    image
}

/// `image` painted with `colour` over `rect`, which is (x0, y0, x1, y1) and half open.
fn painted(image: &RgbaImage, rect: (u32, u32, u32, u32), colour: [u8; 4]) -> RgbaImage {
    let mut out = image.clone();
    for y in rect.1..rect.3 {
        for x in rect.0..rect.2 {
            out.set_pixel(x, y, colour);
        }
    }
    out
}

#[test]
fn a_save_with_no_change_changes_no_byte() {
    for format in [DXT1, DXT5, DXN, BC7, BGRA, L8] {
        let scratch = tempfile::tempdir().unwrap();
        let original = legacy_dictionary(&[Spec::new("art", format, ramp(64, 64, 3))]);
        let folder = extract(scratch.path(), "pack", &original);
        let from_dds = compile(&folder);
        export(&folder, &original, "art");
        assert_eq!(
            compile(&folder),
            from_dds,
            "{format:?}: an image nobody touched changed bytes"
        );
    }
}

/// The blocks of `level` that `rect` of level 0 reaches, by the geometry of halving and not by comparing pixels.
fn reached(
    format: GrcTextureFormat,
    side: u32,
    level: u32,
    rect: (u32, u32, u32, u32),
) -> Vec<(u32, u32)> {
    let edge = (side >> level).max(1);
    let block = format.block_size().max(1);
    let across = edge.div_ceil(block);
    let span = |b: u32| {
        // The level-0 texels a block of this level was made from.
        ((b * block) << level, (((b + 1) * block).min(edge)) << level)
    };
    let overlaps = |(a0, a1): (u32, u32), (b0, b1): (u32, u32)| a0 < b1 && b0 < a1;
    let mut blocks = Vec::new();
    for by in 0..across {
        for bx in 0..across {
            // A level narrower than one block is a single block that holds all of the image.
            let whole = block > 1 && edge < block;
            if whole
                || (overlaps(span(bx), (rect.0, rect.2)) && overlaps(span(by), (rect.1, rect.3)))
            {
                blocks.push((bx, by));
            }
        }
    }
    blocks
}

#[test]
fn an_edit_changes_only_the_blocks_it_covers() {
    let rect = (36, 52, 56, 64);
    for format in [DXT1, DXT5, DXN, BC7, BGRA] {
        let scratch = tempfile::tempdir().unwrap();
        let side = 128u32;
        let original = legacy_dictionary(&[Spec::new("art", format, ramp(side, side, 3))]);
        let folder = extract(scratch.path(), "pack", &original);
        let was = texture_mips(&original, "art");
        let edited = painted(&level(&original, "art", 0), rect, [10, 200, 30, 255]);
        save_image(&folder.join("textures/art.png"), &edited);
        let rebuilt = texture_mips(&compile(&folder), "art");

        // What a full encode of the edited image makes of every block; the blocks the edit reaches take that.
        let levels = was.len() as u32;
        let full =
            encode_texture_with_options(format, side, side, &edited, &options(levels, false))
                .unwrap();
        let mut expected = Vec::new();
        let mut untouched = 0usize;
        for (l, bytes) in was.iter().enumerate() {
            let range = format.mip_level_range(side, side, l as u32);
            let (edge, block) = ((side >> l).max(1), format.block_size().max(1));
            let across = edge.div_ceil(block);
            let size = format.bytes_per_block() as usize;
            let mut out = bytes.clone();
            let touched = reached(format, side, l as u32, rect);
            for (bx, by) in &touched {
                let at = ((by * across + bx) as usize) * size;
                out[at..at + size].copy_from_slice(&full.data[range.clone()][at..at + size]);
            }
            untouched += (across * across) as usize - touched.len();
            expected.push(out);
        }
        assert_eq!(rebuilt, expected, "{format:?}");
        assert!(untouched > 0, "{format:?}: the edit reached every block");
        assert_ne!(rebuilt, was, "{format:?}: the edit changed nothing");
    }
}

#[test]
fn a_rule_the_dds_cannot_honour_is_a_full_encode_of_the_image() {
    let scratch = tempfile::tempdir().unwrap();
    let original = legacy_dictionary(&[Spec::new("art", DXT5, ramp(64, 64, 3))]);
    let edited = painted(
        &level(&original, "art", 0),
        (8, 8, 24, 24),
        [10, 200, 30, 255],
    );
    let build = |rule: Value| {
        let folder = extract(scratch.path(), "pack", &original);
        save_image(&folder.join("textures/art.png"), &edited);
        edit_rules(&folder, |rules| entry(rules, "art")["encode"] = rule);
        let bytes = compile(&folder);
        fs::remove_dir_all(folder).unwrap();
        bytes
    };

    // A format the DDS is not in: every block is encoded, and the mips follow the default.
    let bytes = build(json!({"format": "DXT1"}));
    let full = encode_texture_with_options(DXT1, 64, 64, &edited, &options(5, false)).unwrap();
    assert_eq!(texture_mips(&bytes, "art").concat(), full.data);
    assert_eq!(legacy(&bytes).get("art").unwrap().pixel_format(), DXT1);

    // A mip count the DDS does not hold: the DDS has seven levels and the rule says five.
    let bytes = build(json!({"mips": "to-4x4"}));
    let full = encode_texture_with_options(DXT5, 64, 64, &edited, &options(5, false)).unwrap();
    assert_eq!(texture_mips(&bytes, "art").concat(), full.data);

    // The same count as the DDS holds is no reason to throw its blocks away.
    let bytes = build(json!({"mips": "to-1x1"}));
    let kept = texture_mips(&bytes, "art");
    let was = texture_mips(&original, "art");
    assert_eq!(kept.len(), was.len());
    assert_eq!(
        kept[0][..16],
        was[0][..16],
        "a block the edit never reached"
    );
}
