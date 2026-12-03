use std::io::Cursor;

use super::*;
use crate::container::rpf::{read_rpf9_body, write_rpf9_resource};
use crate::gta6::headerless::{read_dictionary, Entry};

/// A texture's levels, top first, as made-up `element`-byte elements `side` pixels across.
fn levels(width: u32, height: u32, side: u32, element: usize, mips: u32, seed: u8) -> Vec<Vec<u8>> {
    (0..mips)
        .map(|m| {
            let along = |pixels: u32| (pixels >> m).max(1).div_ceil(side) as usize;
            let n = along(width) * along(height) * element;
            let seed = seed.wrapping_add(m as u8);
            (0..n)
                .map(|i| (i as u8).wrapping_mul(31) ^ seed | 1)
                .collect()
        })
        .collect()
}

/// Three made-up textures: a 64x64 BC1 of one level, a 128x32 BC3 of three, a 16x16 RGBA of five.
fn three() -> (DictionaryModel, Vec<Vec<u8>>) {
    let made = [
        ("zq_alpha", 64, 64, 71, levels(64, 64, 4, 8, 1, 1)),
        ("zq_beta", 128, 32, 77, levels(128, 32, 4, 16, 3, 2)),
        ("zq_gamma", 16, 16, 28, levels(16, 16, 1, 4, 5, 3)),
    ];
    let textures = (made.iter())
        .map(|(name, w, h, format, levels)| ModelTexture::tiled(name, *w, *h, *format, levels))
        .collect::<Written<Vec<_>>>()
        .expect("each tiles");
    let pixels = made.iter().map(|m| m.4.concat()).collect();
    let model = DictionaryModel {
        textures,
        capacity: 3,
    };
    (model, pixels)
}

/// Where the record of `name` starts in V, and where its payload starts in P.
fn places(sections: &Rpf9Sections, name: &str) -> (usize, u64) {
    let v = &sections.virtual_section;
    let word = |at: usize| u64::from_le_bytes(v[at..at + 8].try_into().expect("8 bytes"));
    let entries = (word(0x30) - VIRTUAL) as usize;
    let count = u16::from_le_bytes([v[0x28], v[0x29]]) as usize;
    let codes = (word(0x20) - VIRTUAL) as usize;
    let key = name_hash32(name.as_bytes());
    let k = (0..count)
        .find(|k| v[codes + 4 * k..codes + 4 * k + 4] == key.to_le_bytes())
        .expect("its key");
    let record = (word(entries + 8 * k) - VIRTUAL) as usize;
    (record, word(record + 0x18) - PHYSICAL)
}

/// The block map's virtual and physical counts.
fn counts(sections: &Rpf9Sections) -> [u8; 2] {
    let v = &sections.virtual_section;
    let map = (u64::from_le_bytes(v[8..16].try_into().expect("8 bytes")) - VIRTUAL) as usize;
    [v[map + 8], v[map + 9]]
}

/// A texture read back: its name, size, format, levels and pixels.
type ReadBack = (String, [u16; 2], u8, u8, Vec<u8>);

/// Each texture `sections` read back to: its name, shape and pixels.
fn read_back(sections: &Rpf9Sections) -> Vec<ReadBack> {
    let dictionary = read_dictionary(&sections.virtual_section, Some(&sections.physical))
        .expect("the dictionary reads");
    (dictionary.entries.into_iter())
        .map(|(_, entry)| {
            let Ok(Entry::Texture(t)) = entry else {
                panic!("every entry is a texture");
            };
            let pixels = t.texture.expect("its pixels read").pixels;
            (t.name, [t.width, t.height], t.format, t.mip_levels, pixels)
        })
        .collect()
}

/// What a read at offset 0 of `sections` written as a loose resource returns.
fn loose(sections: &Rpf9Sections) -> Rpf9Sections {
    let file = write_rpf9_resource(sections).expect("written");
    let (find, bytes) = read_rpf9_body(Cursor::new(file), 0, u64::MAX).expect("it reads");
    Rpf9Sections::of(&find, &bytes).expect("a resource")
}

/// `sections` read back to their model, which plans again to the same bytes.
fn fixed_point(sections: &Rpf9Sections) -> DictionaryModel {
    let model = read_dictionary_model(&sections.virtual_section, &sections.physical)
        .expect("the model reads");
    assert!(
        write_dictionary(&model).expect("planned again") == *sections,
        "a dictionary read back plans to the bytes it was read from"
    );
    model
}

#[test]
fn a_texture_resized_reformatted_added_and_removed_is_planned_anew_and_reads_back() {
    let (mut model, pixels) = three();
    let wider = levels(256, 256, 4, 16, 9, 7);
    model.textures[1].flags = CPU_FLAGS;
    let reshaped = (model.textures[1].reshaped(256, 256, 98, &wider)).expect("BC7 tiles");
    model.insert(reshaped);
    assert!(model.remove("ZQ_ALPHA").is_some(), "a name of either case");
    let added = levels(32, 32, 1, 4, 1, 9);
    let delta = ModelTexture::tiled("zq_delta", 32, 32, 87, &added).expect("BGRA tiles");
    model.insert(delta);
    assert_eq!(model.capacity, 3);
    let names: Vec<&str> = model.textures.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        ["zq_beta", "zq_gamma", "zq_delta"],
        "a new texture is created last"
    );

    let sections = write_dictionary(&model).expect("planned");
    // 88 KiB, then two of 4 KiB: the 64 KiB head grows once its tail passes a block, and holds all.
    assert_eq!(sections.physical.len(), 0x2_0000);
    for (name, payload) in [
        ("zq_beta", 0),
        ("zq_gamma", 0x1_6000),
        ("zq_delta", 0x1_7000),
    ] {
        assert_eq!(places(&sections, name).1, payload, "{name}");
    }
    assert_eq!(counts(&sections), [1, 1]);
    let read = read_back(&sections);
    let beta = read.iter().find(|t| t.0 == "zq_beta").expect("beta");
    assert_eq!((beta.1, beta.2, beta.3), ([256, 256], 98, 9));
    assert!(beta.4 == wider.concat(), "beta reads back resized");
    let gamma = read.iter().find(|t| t.0 == "zq_gamma").expect("gamma");
    assert!(gamma.4 == pixels[2], "gamma's payload is carried");
    let delta = read.iter().find(|t| t.0 == "zq_delta").expect("delta");
    assert!(delta.4 == added.concat(), "delta reads back");

    let again = fixed_point(&sections);
    assert_eq!(again, model);
    assert_eq!(again.textures[0].flags, CPU_FLAGS, "the flags are carried");
    assert_eq!(again.textures[2].flags, FLAGS, "a new texture's flags");
    assert!(loose(&sections) == sections);
}

#[test]
fn what_the_plan_does_not_cover_is_refused_by_name() {
    let refused = |edit: fn(&mut DictionaryModel)| {
        let mut model = three().0;
        edit(&mut model);
        write_dictionary(&model).map(|_| ())
    };
    assert!(matches!(
        refused(|m| m.textures.clear()),
        Err(DictionaryWriteError::Empty)
    ));
    assert!(matches!(
        refused(|m| m.capacity = 2),
        Err(DictionaryWriteError::Count {
            count: 3,
            capacity: 2
        })
    ));
    assert!(matches!(
        refused(|m| m.textures[1].name = "zq_alpha".into()),
        Err(DictionaryWriteError::SameKey { .. })
    ));
    for name in ["", "zq_Alpha", "zq_\u{e9}", "zq\0a"] {
        let mut model = three().0;
        model.textures[0].name = name.to_string();
        assert!(
            matches!(
                write_dictionary(&model),
                Err(DictionaryWriteError::Name { .. })
            ),
            "{name:?}"
        );
    }
    assert!(matches!(
        refused(|m| m.textures[0].format = 2),
        Err(DictionaryWriteError::Format { format: 2, .. })
    ));
    assert!(matches!(
        refused(|m| m.textures[0].flags = 0x984),
        Err(DictionaryWriteError::Flags { flags: 0x984, .. })
    ));
    assert!(matches!(
        refused(|m| m.textures[1].payload.truncate(0x3000)),
        Err(DictionaryWriteError::Payload {
            len: 0x3000,
            chain: 0x4000,
            ..
        })
    ));
    assert!(matches!(
        refused(|m| (m.textures[0].dimension, m.textures[0].depth) = (2, 5)),
        Err(DictionaryWriteError::Shape { .. })
    ));

    let pixels =
        |why: Written<ModelTexture>| matches!(why, Err(DictionaryWriteError::Pixels { .. }));
    let mut volume = three().0.textures.remove(0);
    volume.dimension = 3;
    assert!(pixels(volume.reshaped(4, 4, 71, &levels(4, 4, 4, 8, 1, 0))));
    // A one-level 16x16 of 2-byte elements lies in a tail slot no texture was seen to fill.
    assert!(pixels(ModelTexture::tiled(
        "zq_half",
        16,
        16,
        54,
        &levels(16, 16, 1, 2, 1, 0)
    )));
    assert!(pixels(ModelTexture::tiled(
        "zq_short",
        64,
        64,
        71,
        &[vec![0; 8]]
    )));
    assert!(pixels(ModelTexture::tiled("zq_none", 64, 64, 71, &[])));
}
