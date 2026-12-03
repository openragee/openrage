use super::*;
use crate::gta6::headerless::DictionaryModel;

/// Made-up bytes, `n` of them, from `seed`.
fn pattern(n: usize, seed: u8) -> Vec<u8> {
    (0..n)
        .map(|i| (i as u8).wrapping_mul(29) ^ seed | 1)
        .collect()
}

/// A dictionary of `textures`, planned and written.
fn dictionary(textures: Vec<ModelTexture>) -> Rpf9Sections {
    let capacity = textures.len() as u16;
    write_dictionary(&DictionaryModel { textures, capacity }).expect("planned")
}

/// A 64x64 BC1 texture of one level, "zq_paint".
fn paint() -> ModelTexture {
    ModelTexture::tiled("zq_paint", 64, 64, 71, &[pattern(16 * 16 * 8, 1)]).expect("it tiles")
}

/// Every texture `sections` holds as a save writes it, as read.
fn held(sections: &Rpf9Sections) -> Vec<HeldTexture> {
    let read = read_dictionary(&sections.virtual_section, Some(&sections.physical))
        .expect("the dictionary reads");
    (read.entries.into_iter())
        .map(|(_, entry)| {
            let Ok(Entry::Texture(t)) = entry else {
                panic!("every entry is a texture");
            };
            let x = t.texture.expect("its pixels read");
            HeldTexture {
                name: t.name,
                width: t.width,
                height: t.height,
                format: x.format.format(),
                srgb: x.format.is_srgb(),
                mips: x.levels as u8,
                pixels: x.pixels,
            }
        })
        .collect()
}

#[test]
fn textures_of_their_own_shape_write_in_place_and_read_back_as_held() {
    let before = dictionary(vec![paint()]);
    let mut sections = before.clone();
    let mut textures = held(&sections);
    write_dictionary_textures(&mut sections, &textures).expect("nothing changed");
    assert_eq!(sections, before, "an unchanged texture writes nothing");
    textures[0].pixels = pattern(textures[0].pixels.len(), 7);
    write_dictionary_textures(&mut sections, &textures).expect("written in place");
    assert_eq!(sections.virtual_section, before.virtual_section);
    assert_eq!(held(&sections)[0].pixels, textures[0].pixels);
}

#[test]
fn a_held_texture_of_no_dictionary_format_or_short_pixels_is_refused_by_kind() {
    let sections = dictionary(vec![paint()]);
    let mut texture = held(&sections).remove(0);
    texture.pixels.truncate(8);
    assert!(matches!(
        texture.tiled(None),
        Err(TexturePlanError::Unread { .. })
    ));
    texture.format = GrcTextureFormat::None;
    assert!(matches!(
        texture.tiled(None),
        Err(TexturePlanError::Format { .. })
    ));
}
