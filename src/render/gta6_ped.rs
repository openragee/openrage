//! What a GTA VI ped part's stages are fed of its component: the buffer whose dword 8 decides
//! whether the pixel program samples the textures it picks, and those textures, by the join.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use or_cli::gta6_ped_layers::{
    component_map, ComponentBuffer, Map, ObjectData, EXTRA_CULL, EXTRA_CULL_STRIDE,
    OBJECT_DATA_EXTRA_OFFSET, PALETTE,
};
use or_cli::gta6_ped_skin::{Loaded, SkinPreset, SkinTone, SkinToneEntry, FALLBACK_PRESET};
use or_cli::{Gta6Feed as Filled, Gta6ShadingPass};
use or_io::gta6::ped_assets::PedTextures;
use or_io::gta6::skin_tones::SkinTones;
use or_renderer::game_shaders::mesh::Image;
use or_renderer::game_shaders::meshlets::Feed;

use crate::state::gta6_shaders::ped_assets::Worn;

/// Whether `pass` is fed anything of a ped's component.
pub(crate) fn reads_a_component(pass: &Gta6ShadingPass) -> bool {
    let mut feeds = pass.mesh.feeds.iter().chain(&pass.pixel.feeds);
    feeds.any(|fed| matches!(fed.feed, Filled::PedComponent | Filled::PedTexture(_)))
}

/// Whether `pass` reads the per-ped 256-bit garment/body cull mask buffer.
fn reads_extra_cull(pass: &Gta6ShadingPass) -> bool {
    pass.mesh
        .feeds
        .iter()
        .chain(&pass.pixel.feeds)
        .any(|fed| fed.feed == Filled::Zero(Some(EXTRA_CULL)))
}

/// The join a surface `pass` draws is fed from: `asked`, kept in `held` from the first pass fed of
/// a component on. While a worker reads the index `decoding` is set and no join is given.
pub(crate) fn joined_for<'h>(
    pass: &Gta6ShadingPass,
    held: &'h mut Option<Option<Worn>>,
    asked: &dyn Fn() -> Option<Worn>,
    decoding: &std::cell::Cell<bool>,
) -> Option<&'h PedTextures> {
    if !reads_a_component(pass) && !reads_extra_cull(pass) {
        return None;
    }
    match held.get_or_insert_with(asked) {
        Some(Worn::Reading) => {
            decoding.set(true);
            None
        }
        Some(Worn::Joined(joined)) => joined.as_ref(),
        None => None,
    }
}

/// Fill `feeds`, the bindings of a surface `pass` draws, with what its stages are fed of the
/// component `joined` gives, or of one no state wears; `map` finds a texture by its key and
/// `palette` a palette by its name.
// A picked texture the join gives no key of, or no pack holds, is left unfed: it reads as
// noughts, as the game's own default for it does, an array of layers of nought. A material
// texture the component writes takes the join's map, else the drawable's own, else the texel
// the game resets the component's record with. An albedo no pack holds, as a body part's that
// the game composes of others, is the one colour its entry states for the part seen from afar.
// ⚠ A component with a wrinkle map is fed as one with none: the number the game then sets to
// have its pixel program sample the map is not read, and the map only deepens the folds of a
// face that moves.
pub(crate) fn fill(
    pass: &Gta6ShadingPass,
    joined: Option<&PedTextures>,
    map: &mut dyn FnMut(u64) -> Option<Arc<Image>>,
    palette: &mut dyn FnMut(u32) -> Option<Arc<Image>>,
    feeds: &mut BTreeMap<(u32, u32), Feed>,
) {
    let ped = reads_a_component(pass);
    // A tinted albedo's texels are places in its kit's palette: where to look across a row,
    // and how much of each of the three rows the kit's tints pick.
    let tinted = (joined.and_then(|joined| joined.palette))
        .and_then(|(name, tints)| Some((palette(name)?, tints)));
    let cull_mask = joined.map(|j| j.cull_mask).filter(|m| *m != [0; 32]);
    for stage in [&pass.mesh, &pass.pixel] {
        for fed in &stage.feeds {
            let at = (fed.group, fed.binding);
            let feed = match &fed.feed {
                Filled::PedComponent => {
                    let component = match &tinted {
                        Some((palette, [first, second, third])) => ComponentBuffer {
                            palette_step: 1.0 / palette.height as f32,
                            tints: u32::from_le_bytes([*first, *second, *third, 0]),
                            ..ComponentBuffer::AT_REST
                        },
                        None => ComponentBuffer::AT_REST,
                    };
                    Feed::Bytes(component.bytes())
                }
                Filled::Zero(Some(PALETTE)) => match &tinted {
                    Some((palette, _)) => Feed::Textures(vec![Some(Arc::clone(palette))]),
                    None => continue,
                },
                Filled::Zero(Some(EXTRA_CULL)) => {
                    let Some(mask) = cull_mask else {
                        continue;
                    };
                    let mut buf = vec![0u8; EXTRA_CULL_STRIDE];
                    buf[..mask.len()].copy_from_slice(&mask);
                    Feed::Bytes(super::gta6_meshlets::headed(fed.header, &buf))
                }
                Filled::ObjectData if cull_mask.is_some() => {
                    let prefix = if fed.header.is_some() { 16 } else { 0 };
                    let at_extra = prefix + OBJECT_DATA_EXTRA_OFFSET;
                    let mut bytes = match feeds.get(&at) {
                        Some(Feed::Bytes(existing)) if existing.len() >= at_extra + 4 => {
                            existing.clone()
                        }
                        _ => super::gta6_meshlets::headed(fed.header, &ObjectData::AT_REST.bytes()),
                    };
                    bytes[at_extra..at_extra + 4].copy_from_slice(&0i32.to_le_bytes());
                    Feed::Bytes(bytes)
                }
                Filled::PedTexture(name) => {
                    let image = joined
                        .and_then(|joined| joined.key(*name))
                        .and_then(&mut *map);
                    match image {
                        Some(image) => Feed::Textures(vec![Some(image)]),
                        None => continue,
                    }
                }
                Filled::Texture(number) if ped => {
                    let stated = (stage.textures.iter())
                        .find_map(|(n, hash)| (n == number).then_some(*hash));
                    let Some((wears, texel)) = stated.and_then(component_map) else {
                        continue;
                    };
                    let key = joined.and_then(|joined| match wears {
                        Map::Albedo => Some(joined.albedo),
                        Map::Normal => Some(joined.normal),
                        Map::Named(name) => joined.key(name),
                        Map::Default => None,
                    });
                    let own = matches!(feeds.get(&at), Some(Feed::Textures(images))
                        if images.first().is_some_and(Option::is_some));
                    let afar = (joined.and_then(|joined| joined.slod_colour))
                        .filter(|colour| wears == Map::Albedo && colour[3] != 0);
                    match key.and_then(&mut *map) {
                        Some(image) => Feed::Textures(vec![Some(image)]),
                        None if own => continue,
                        None => Feed::Textures(vec![Some(Arc::new(Image {
                            width: 1,
                            height: 1,
                            rgba: afar.unwrap_or(texel).to_vec(),
                            srgb: afar.is_some(),
                        }))]),
                    }
                }
                _ => continue,
            };
            feeds.insert(at, feed);
        }
    }
}

static ACTIVE_SKIN_PRESET: AtomicU32 = AtomicU32::new(0);

/// Set the skin tone preset hash worn by the active ped kit (0 to use the engine fallback preset).
pub(crate) fn set_active_skin_preset(preset: u32) {
    ACTIVE_SKIN_PRESET.store(preset, Ordering::Relaxed);
}

/// Feed the skin tone table and the object record of a pass that reads the table with `tones`
/// as the game builds them for the active ped's preset, or the fallback preset when none is set.
/// `None` where no skin tones are loaded leaves the records at rest.
pub(crate) fn fill_skin(
    pass: &Gta6ShadingPass,
    tones: Option<&SkinTones>,
    feeds: &mut BTreeMap<(u32, u32), Feed>,
) {
    let stages = || pass.mesh.feeds.iter().chain(&pass.pixel.feeds);
    let Some(tones) = tones.filter(|_| stages().any(|fed| fed.feed == Filled::SkinTones)) else {
        return;
    };
    let loaded_tones: Vec<(u32, SkinTone)> = (tones.tones.iter())
        .map(|t| {
            let tone = SkinTone {
                colour: t.colour,
                at: t.place,
                extra: t.extra,
                depth_weight: t.depth_weight,
            };
            (t.name, tone)
        })
        .collect();
    let presets: Vec<SkinPreset> = (tones.presets.iter())
        .map(|p| SkinPreset {
            name: p.name,
            tone: p.tone,
            entry: SkinToneEntry {
                colour: p.colour,
                offset: p.offset,
            },
        })
        .collect();
    let loaded = Loaded {
        tones: &loaded_tones,
        presets: &presets,
    };
    let preset = ACTIVE_SKIN_PRESET.load(Ordering::Relaxed);
    let slot = loaded.slot(preset);
    let record = ObjectData {
        skin_tone: slot,
        depth_weight: loaded.depth_weight(slot),
        ..ObjectData::AT_REST
    };
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        tracing::info!(
            preset = format!("0x{preset:08X}"),
            slot,
            "a ped's part is drawn with skin tone preset (fallback 0x{FALLBACK_PRESET:08X} when 0)"
        );
    });
    for fed in stages() {
        let bytes = match fed.feed {
            Filled::SkinTones => loaded.table(),
            Filled::ObjectData => record.bytes(),
            _ => continue,
        };
        let filled = Feed::Bytes(super::gta6_meshlets::headed(fed.header, &bytes));
        feeds.insert((fed.group, fed.binding), filled);
    }
}

#[cfg(test)]
mod tests {
    use or_cli::{Gta6Fed as Fed, Gta6Stage as Stage};
    use or_io::gta6::ped_assets::{WRINKLE, WRINKLE_MASK};

    use super::*;

    fn pass(feeds: Vec<Fed>) -> Gta6ShadingPass {
        let stage = |feeds| Stage {
            approximations: Default::default(),
            module: Arc::default(),
            feeds,
            textures: Vec::new(),
            streams: Default::default(),
            rows: Vec::new(),
        };
        Gta6ShadingPass {
            mesh: stage(Vec::new()),
            pixel: stage(feeds),
            linked: Default::default(),
            forward: None,
            merged: Vec::new(),
            then: None,
        }
    }

    fn fed(binding: u32, feed: Filled) -> Fed {
        Fed {
            group: 1,
            binding,
            feed,
            header: None,
        }
    }

    fn joined(wrinkled: bool) -> PedTextures {
        PedTextures {
            kit: 1,
            state: 0x44E2_1C90,
            sets: 1,
            albedo: 0,
            normal: 0,
            listed: true,
            wrinkled,
            named: vec![(WRINKLE_MASK, 0xF3)],
            slod_colour: None,
            palette: None,
            layered: 0,
            cull_mask: [0; 32],
        }
    }

    #[test]
    fn a_component_with_no_wrinkle_map_is_fed_minus_one_and_the_textures_the_join_keys() {
        let pass = pass(vec![
            fed(0, Filled::PedComponent),
            fed(1, Filled::PedTexture(WRINKLE_MASK)),
            fed(2, Filled::PedTexture(WRINKLE)),
            fed(3, Filled::Sampler),
        ]);
        assert!(reads_a_component(&pass));
        let image = Arc::new(Image {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 4],
            srgb: false,
        });
        let mut asked = Vec::new();
        let mut map = |key: u64| {
            asked.push(key);
            Some(Arc::clone(&image))
        };
        let mut feeds = BTreeMap::new();
        fill(
            &pass,
            Some(&joined(false)),
            &mut map,
            &mut |_| None,
            &mut feeds,
        );
        assert_eq!(asked, [0xF3], "the one texture the join keys");
        let Some(Feed::Bytes(component)) = feeds.get(&(1, 0)) else {
            panic!("the component's buffer is not fed");
        };
        assert_eq!(*component, ComponentBuffer::AT_REST.bytes());
        assert_eq!(component[32..36], (-1i32).to_le_bytes());
        assert!(matches!(feeds.get(&(1, 1)), Some(Feed::Textures(images)) if images.len() == 1));
        assert!(!feeds.contains_key(&(1, 2)) && !feeds.contains_key(&(1, 3)));

        // A part no state wears is fed its component's reset state, and so is one with a
        // wrinkle map no pack holds.
        for joined in [None, Some(joined(true))] {
            let mut reset = BTreeMap::new();
            fill(
                &pass,
                joined.as_ref(),
                &mut |_| None,
                &mut |_| None,
                &mut reset,
            );
            assert_eq!(reset.len(), 1);
            assert!(reset.contains_key(&(1, 0)));
        }
        assert!(!reads_a_component(&self::pass(vec![fed(
            0,
            Filled::Sampler
        )])));
    }

    #[test]
    fn skin_overlay_slots_fall_back_to_flat_normal_and_white_defaults() {
        use or_cli::gta6_ped_layers::{FLAT_NORMAL, WHITE};

        let mut pass = pass(vec![
            fed(0, Filled::PedComponent),
            fed(1, Filled::Texture(4)),
            fed(2, Filled::Texture(10)),
            fed(3, Filled::Texture(11)),
        ]);
        pass.pixel.textures = vec![(4, 0x5078_6037), (10, 0xF758_9342), (11, 0x7190_CD19)];
        let mut feeds = BTreeMap::new();
        fill(
            &pass,
            Some(&joined(false)),
            &mut |_| None,
            &mut |_| None,
            &mut feeds,
        );
        for (binding, expected) in [(1, FLAT_NORMAL), (2, FLAT_NORMAL), (3, WHITE)] {
            let Some(Feed::Textures(images)) = feeds.get(&(1, binding)) else {
                panic!("overlay slot at binding {binding} was not fed its default");
            };
            let img = images[0].as_ref().expect("default image");
            assert_eq!((img.width, img.height, img.srgb), (1, 1, false));
            assert_eq!(img.rgba.as_slice(), expected);
        }
    }

    #[test]
    fn active_skin_preset_selects_matching_object_data_slot() {
        use or_io::gta6::skin_tones::{SkinPreset as IoPreset, SkinTone as IoTone};

        let tones = SkinTones {
            tones: vec![IoTone {
                name: 0xC28F_3ECD,
                colour: [0.8, 0.5, 0.4],
                place: [0.08, 0.0, 0.13],
                extra: [0.0; 3],
                depth_weight: 0.5,
            }],
            presets: vec![
                IoPreset {
                    name: FALLBACK_PRESET,
                    colour: [0.8, 0.5, 0.4],
                    tone: 0xC28F_3ECD,
                    offset: [0.0; 3],
                },
                IoPreset {
                    name: 0x31D7_BC23,
                    colour: [0.4, 0.25, 0.18],
                    tone: 0xC28F_3ECD,
                    offset: [0.0; 3],
                },
            ],
        };
        let pass = pass(vec![fed(0, Filled::SkinTones), fed(1, Filled::ObjectData)]);
        set_active_skin_preset(0x31D7_BC23);
        let mut feeds = BTreeMap::new();
        fill_skin(&pass, Some(&tones), &mut feeds);
        set_active_skin_preset(0);
        let Some(Feed::Bytes(bytes)) = feeds.get(&(1, 1)) else {
            panic!("object data was not fed");
        };
        let slot = u32::from_le_bytes(bytes[0x164..0x168].try_into().unwrap());
        assert_eq!(
            slot, 2,
            "second preset sits at slot 2 after default 0 and first 1"
        );
    }

    #[test]
    fn non_zero_cull_mask_fills_extra_cull_buffer_and_enables_object_data_extra_preserving_skin_tone(
    ) {
        let mut mask = [0u8; 32];
        mask[27] = 0x80;
        mask[28] = 0x3F;
        let mut textures = joined(false);
        textures.cull_mask = mask;

        let mut pass = pass(vec![]);
        pass.mesh.feeds = vec![
            Fed {
                group: 0,
                binding: 12,
                feed: Filled::ObjectData,
                header: None,
            },
            Fed {
                group: 0,
                binding: 37,
                feed: Filled::Zero(Some(EXTRA_CULL)),
                header: Some(EXTRA_CULL_STRIDE as u32),
            },
        ];
        // Pre-populate ObjectData with a non-zero skin tone slot as `fill_skin` does.
        let mut feeds = BTreeMap::from([(
            (0, 12),
            Feed::Bytes(
                ObjectData {
                    skin_tone: 5,
                    ..ObjectData::AT_REST
                }
                .bytes(),
            ),
        )]);
        fill(
            &pass,
            Some(&textures),
            &mut |_| None,
            &mut |_| None,
            &mut feeds,
        );

        let Some(Feed::Bytes(obj)) = feeds.get(&(0, 12)) else {
            panic!("ObjectData was not preserved/updated");
        };
        assert_eq!(
            i32::from_le_bytes(
                obj[OBJECT_DATA_EXTRA_OFFSET..OBJECT_DATA_EXTRA_OFFSET + 4]
                    .try_into()
                    .unwrap()
            ),
            0,
            "ObjectData.extra must be enabled (0) when cull mask is non-zero"
        );
        assert_eq!(
            u32::from_le_bytes(obj[0x164..0x168].try_into().unwrap()),
            5,
            "skin_tone slot set by fill_skin must be preserved"
        );

        let Some(Feed::Bytes(extra)) = feeds.get(&(0, 37)) else {
            panic!("EXTRA_CULL buffer was not filled");
        };
        assert_eq!(extra.len(), 16 + EXTRA_CULL_STRIDE);
        assert_eq!(
            u32::from_le_bytes(extra[0..4].try_into().unwrap()),
            EXTRA_CULL_STRIDE as u32
        );
        assert_eq!(&extra[16..48], &mask);
    }
}
