//! Optimising a textures source: each change is held to a value computed another way, and a texture that needs nothing is left
//! byte for byte.

mod common;

use std::path::Path;

use common::*;
use or_io::authoring::TextureBuildOptions;
use or_io::codec::texture::{GrcTextureFormat, RgbaImage, TextureSource};
use or_io::decl::File;
use or_io::gta5::gen8::GrcTexture;
use or_io::gta5::texture_dict::gen8::PROCESSED;
use or_io::gta5::PgDictionary;
use or_source::optimise::{apply, plan, How, Options, Scale};

const DXT1: GrcTextureFormat = GrcTextureFormat::DXT1;
const DXT5: GrcTextureFormat = GrcTextureFormat::DXT5;
const BC7: GrcTextureFormat = GrcTextureFormat::BC7;

/// What one texture of a test dictionary is made of: how many mips it stores, and whether its sides need be powers of two.
struct Made {
    name: &'static str,
    format: GrcTextureFormat,
    image: RgbaImage,
    mips: u32,
}

fn made(name: &'static str, format: GrcTextureFormat, image: RgbaImage, mips: u32) -> Made {
    Made {
        name,
        format,
        image,
        mips,
    }
}

/// A Legacy dictionary whose textures store exactly the mips asked for, at any size.
fn dictionary(textures: &[Made]) -> Vec<u8> {
    let mut dictionary = PgDictionary::<GrcTexture>::default();
    for (i, made) in textures.iter().enumerate() {
        let mut texture = GrcTexture {
            name: made.name.to_string(),
            resource_type_and_conversion_flags: PROCESSED,
            extra_flags: 0x10 + i as u32,
            handle_index: 7 + i as u32,
            ..Default::default()
        };
        let options = TextureBuildOptions {
            mip_levels: Some(made.mips),
            allow_npot: true,
            ..TextureBuildOptions::default()
        };
        texture
            .set_pixels(made.format, &made.image, &options)
            .unwrap();
        dictionary.insert(texture);
    }
    dictionary.to_bytes().unwrap()
}

fn dds_of(folder: &Path, name: &str) -> Vec<u8> {
    std::fs::read(folder.join("textures").join(format!("{name}.dds"))).unwrap()
}

fn rules_of(folder: &Path) -> Vec<u8> {
    std::fs::read(folder.join("textures.json")).unwrap()
}

/// What the folder compiles to, as the texture `name` of its dictionary.
fn compiled(folder: &Path, name: &str) -> GrcTexture {
    legacy(&compile(folder))
        .get(name)
        .unwrap_or_else(|| panic!("no {name}"))
        .clone()
}

fn nothing_stops() -> bool {
    false
}

#[test]
fn a_texture_that_stores_one_mip_gets_its_chain_and_keeps_the_blocks_it_had() {
    let scratch = tempfile::tempdir().unwrap();
    let ytd = dictionary(&[
        made("flat", DXT5, ramp(64, 64, 2), 1),
        made("control", DXT1, ramp(64, 64, 3), 5),
    ]);
    let original = legacy(&ytd);
    let level_zero = mips(original.get("flat").unwrap())[0].clone();
    let folder = extract(scratch.path(), "pack", &ytd);
    let control = dds_of(&folder, "control");

    let found = plan(&folder, &Options::safe(true)).unwrap();
    assert_eq!(found.changes.len(), 1, "{found:?}");
    assert_eq!(found.changes[0].texture, "flat");
    assert_eq!(found.changes[0].how, How::Mips);
    let done = apply(&folder, &Options::safe(true), &nothing_stops).unwrap();
    assert_eq!(done.changes.len(), 1);

    let texture = compiled(&folder, "flat");
    // 64, 32, 16, 8 and 4: where shipped textures stop.
    assert_eq!(texture.stored_levels(), 5);
    assert_eq!(texture.stored_size(), (64, 64));
    let stored = mips(&texture);
    assert_eq!(
        stored[0], level_zero,
        "the blocks it had are the blocks it has"
    );
    for (level, bytes) in stored.iter().enumerate() {
        let side = 64 >> level;
        assert_eq!(
            bytes.len(),
            DXT5.mip_size(side, side) as usize,
            "level {level}"
        );
    }
    assert_eq!(
        dds_of(&folder, "control"),
        control,
        "a texture that needed nothing is not touched"
    );
    // A second run finds nothing to do and changes no byte.
    let (dds, rules) = (dds_of(&folder, "flat"), rules_of(&folder));
    assert!(plan(&folder, &Options::safe(true))
        .unwrap()
        .changes
        .is_empty());
    apply(&folder, &Options::safe(true), &nothing_stops).unwrap();
    assert_eq!((dds_of(&folder, "flat"), rules_of(&folder)), (dds, rules));
}

#[test]
fn bc7_is_replaced_where_the_platform_cannot_read_it_and_only_there() {
    let scratch = tempfile::tempdir().unwrap();
    let ytd = dictionary(&[made("fancy", BC7, ramp(64, 64, 6), 5)]);
    let folder = extract(scratch.path(), "pack", &ytd);
    let bytes = dds_of(&folder, "fancy");

    assert!(
        plan(&folder, &Options::safe(false))
            .unwrap()
            .changes
            .is_empty(),
        "Enhanced reads BC7"
    );
    assert_eq!(dds_of(&folder, "fancy"), bytes);

    // Asked to keep the format, it writes no BC7 in a pack built for Legacy: the texture is left, with the way to have it stored as BC1 or BC3.
    let keep_the_format = Options {
        format: false,
        scale: Scale::Ratio(0.5),
        ..Options::safe(true)
    };
    let found = plan(&folder, &keep_the_format).unwrap();
    assert!(found.changes.is_empty(), "{found:?}");
    assert!(
        found.left[0].why.contains("DirectX 10"),
        "{:?}",
        found.left[0]
    );

    apply(&folder, &Options::safe(true), &nothing_stops).unwrap();
    assert!(matches!(
        compiled(&folder, "fancy").pixel_format(),
        DXT1 | DXT5
    ));
}

#[test]
fn a_ratio_or_a_side_drops_the_top_levels_and_keeps_the_others_as_they_were() {
    let scratch = tempfile::tempdir().unwrap();
    let ytd = dictionary(&[made("big", DXT5, ramp(256, 256, 7), 7)]);
    let original = mips(legacy(&ytd).get("big").unwrap());
    for (scale, dropped) in [(Scale::Ratio(0.5), 1usize), (Scale::Side(64), 2)] {
        let folder = extract(&scratch.path().join(format!("{dropped}")), "pack", &ytd);
        let options = Options {
            scale,
            ..Options::safe(true)
        };
        let found = plan(&folder, &options).unwrap();
        assert_eq!(
            found.changes[0].how,
            How::Halved(dropped as u32),
            "{found:?}"
        );
        apply(&folder, &options, &nothing_stops).unwrap();

        let texture = compiled(&folder, "big");
        assert_eq!(texture.stored_size(), (256 >> dropped, 256 >> dropped));
        assert_eq!(texture.stored_levels() as usize, 7 - dropped);
        assert_eq!(
            mips(&texture),
            original[dropped..],
            "the levels it keeps are the levels it had, block for block"
        );
    }
}
