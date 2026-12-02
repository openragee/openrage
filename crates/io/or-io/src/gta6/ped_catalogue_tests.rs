use super::*;
use crate::meta::instance::HashedString;

/// The name the value tree gives `hash`, as the reader asks for it.
fn n(hash: u32) -> String {
    default_hash_index().name_or_literal(hash)
}

fn structure(class: u32, members: Vec<(u32, Value)>) -> Value {
    let mut instance = MetaInstance::new(n(class));
    for (hash, value) in members {
        instance.set(n(hash), value);
    }
    Value::Struct(Box::new(instance))
}

fn hash(value: u32) -> Value {
    Value::Hash(HashedString::from_hash(value))
}

fn state(name: u32, drawable: u64, more: usize) -> Value {
    // The last further asset states its `AssetName`; the others are of a class that states none.
    let mut pairs = vec![(hash(9), Value::Pointer(None)); more];
    if let Some(last) = pairs.last_mut() {
        let named = structure(0x2513_F6BA, vec![(lit(b"AssetName"), Value::UInt(0x77))]);
        *last = (hash(0x2633_887D), named);
    }
    let assets = structure(
        0x147F_DAB5,
        vec![
            (lit(b"Drawable"), Value::UInt(drawable)),
            (lit(b"Albedo"), Value::UInt(drawable + 1)),
            (lit(b"Normal"), Value::UInt(drawable + 2)),
            (lit(b"Material"), Value::UInt(drawable + 3)),
            (MORE_ASSETS, Value::Map(pairs)),
        ],
    );
    structure(
        0x37E5_2277,
        vec![(STATE_NAME, hash(name)), (STATE_ASSETS, assets)],
    )
}

/// A catalogue of one asset kit of two states, an empty asset list, and one set kit that names
/// a state the asset kit has and one it has not.
fn catalogue() -> MetaInstance {
    let asset_kit = structure(
        0xF795_E8BA,
        vec![
            (KIT_ID, hash(0xA1)),
            (lit(b"TemplateName"), hash(0xA2)),
            (
                lit(b"States"),
                Value::Array(vec![state(0xB1, 0x1000, 0), state(0xB2, 0x2000, 3)]),
            ),
            (lit(b"Category"), hash(0xA3)),
        ],
    );
    let member = |kit, state| {
        structure(
            0x67E5_4CB2,
            vec![(KIT_ID, hash(kit)), (STATE_NAME, hash(state))],
        )
    };
    let set_kit = structure(
        0xA9D5_7751,
        vec![
            (KIT_ID, hash(0xC1)),
            // A body leaves a hash string empty, which reads as 0.
            (lit(b"TemplateName"), Value::Null),
            (
                SET_MEMBERS,
                Value::Array(vec![member(0xA1, 0xB2), member(0xA1, 0xEE)]),
            ),
            (lit(b"Scale"), Value::Float(1.5)),
            (
                lit(b"PropertyTags"),
                Value::Map(vec![(
                    hash(crate::string_hash(b"kitType")),
                    Value::Array(vec![hash(crate::string_hash(b"Character"))]),
                )]),
            ),
        ],
    );
    let list = |class, kits: Vec<Value>| structure(class, vec![(lit(b"Kits"), Value::Array(kits))]);
    let Value::Struct(root) = structure(
        CATALOGUE,
        vec![
            (
                ASSET_LISTS,
                Value::Array(vec![
                    list(0x60BC_B6F3, vec![asset_kit]),
                    list(0x60BC_B6F3, vec![]),
                ]),
            ),
            (
                SET_LISTS,
                Value::Array(vec![list(0x4C70_A132, vec![set_kit])]),
            ),
        ],
    ) else {
        unreachable!()
    };
    *root
}

fn asset_kit(id: u32, template_name: u32, states: &[(u32, u64)]) -> AssetKit {
    AssetKit {
        id,
        template_name,
        category: 0,
        palette: 0,
        tints: [255; 3],
        layered: 0,
        tags: Vec::new(),
        states: (states.iter())
            .map(|&(name, drawable)| AssetState {
                name,
                drawable,
                albedo: 0,
                normal: 0,
                material: 0,
                more: Vec::new(),
                cull_group: 0,
                cull_masks: Vec::new(),
            })
            .collect(),
    }
}

fn set_kit(id: u32, members: &[(u32, u32)], tags: Vec<(u32, Vec<u32>)>) -> SetKit {
    SetKit {
        id,
        template_name: 0,
        scale: 0.0,
        members: (members.iter())
            .map(|&(kit, state)| SetMember { kit, state })
            .collect(),
        tags,
    }
}

#[test]
fn a_character_wears_the_kits_of_its_nested_sets_and_a_state_takes_its_drawable_up_the_templates() {
    let kit_type = |t: &[u8]| vec![(crate::string_hash(b"kitType"), vec![crate::string_hash(t)])];
    let character = kit_type(b"Character");
    let body = PedCatalogue {
        asset_lists: vec![vec![
            // The template states the drawable of each state; the kit that names it states none.
            asset_kit(0xA0, 0, &[(0xB1, 0x1000), (0xB2, 0x2000)]),
            asset_kit(0xA1, 0xA0, &[]),
            asset_kit(0xA2, 0xA1, &[(0xB2, 0x3000)]),
            // A template chain that loops ends.
            asset_kit(0xA8, 0xA9, &[]),
            asset_kit(0xA9, 0xA8, &[]),
        ]],
        set_lists: vec![vec![
            set_kit(0xC0, &[(0xC1, 0), (0xA2, 0xB2), (0xEE, 0xB1)], character),
            // A set that names the set expanding it is not expanded again.
            set_kit(
                0xC1,
                &[(0xA1, 0xB2), (0xC0, 0), (0xA8, 0xB1)],
                kit_type(b"HEAD"),
            ),
            set_kit(0xC2, &[(0xA0, 0xB1)], kit_type(b"AnimalCharacter")),
        ]],
    };
    let characters: Vec<&SetKit> = body.characters().collect();
    let ids: Vec<u32> = characters.iter().map(|c| c.id).collect();
    assert_eq!(
        ids,
        [0xC0, 0xC2],
        "the sets tagged as a character or an animal's"
    );
    let worn: Vec<(u32, u32, u64)> = (body.worn(characters[0]).into_iter())
        .map(|(kit, state)| (kit.id, state, body.drawable(kit, state)))
        .collect();
    assert_eq!(
        worn,
        [(0xA1, 0xB2, 0x2000), (0xA8, 0xB1, 0), (0xA2, 0xB2, 0x3000)]
    );
    let a2 = &body.asset_lists[0][2];
    assert_eq!(body.drawable(a2, 0xB1), 0x1000, "two templates up");
}

#[test]
fn a_tree_that_is_no_catalogue_or_states_no_kits_is_refused_by_name() {
    let other = MetaInstance::new(n(0x1234_5678));
    let why = read_tree(&other).unwrap_err().to_string();
    assert!(why.contains("not of the catalogue's class"), "{why}");

    let mut no_kits = catalogue();
    no_kits.set(n(SET_LISTS), Value::UInt(7));
    let why = read_tree(&no_kits).unwrap_err().to_string();
    assert_eq!(why, "the set kit lists: is not an array the body states");

    let mut bad_state = catalogue();
    let Some(Value::Array(lists)) = bad_state.get_mut(&n(ASSET_LISTS)) else {
        unreachable!()
    };
    let Value::Struct(list) = &mut lists[0] else {
        unreachable!()
    };
    let Some(Value::Array(kits)) = list.get_mut(&n(lit(b"Kits"))) else {
        unreachable!()
    };
    let Value::Struct(kit) = &mut kits[0] else {
        unreachable!()
    };
    kit.set(
        n(lit(b"States")),
        Value::Array(vec![structure(0x37E5_2277, vec![])]),
    );
    let why = read_tree(&bad_state).unwrap_err().to_string();
    assert_eq!(why, "an asset kit's state: has no structure of assets");

    // Bytes whose root block names no class are no catalogue.
    assert!(!is_ped_catalogue(&[0u8; 0x60]));
    assert!(matches!(
        open(&[0u8; 0x60], &[]),
        Err(PedCatalogueError::NotACatalogue(0))
    ));
}

#[test]
fn a_worn_state_takes_each_word_and_its_palette_from_the_nearest_kit_that_states_one() {
    // A tone's kit states an albedo alone; its template the rest; that one's template a palette.
    let mut tone = asset_kit(1, 2, &[(7, 0)]);
    tone.states[0].albedo = 0xA1;
    let mut template = asset_kit(2, 3, &[(7, 0xD2)]);
    (template.states[0].albedo, template.states[0].normal) = (0xA2, 0xB2);
    template.states[0].more = vec![(9, 0xF2)];
    let mut root = asset_kit(3, 0, &[(7, 0xD3)]);
    (root.states[0].material, root.palette, root.tints) = (0xC3, 0x50, [4, 5, 6]);
    root.layered = 0x60;
    root.states[0].more = vec![(9, 0xF3), (8, 0xE3)];
    let catalogue = PedCatalogue {
        asset_lists: vec![vec![tone, template, root]],
        set_lists: Vec::new(),
    };
    let tone = &catalogue.asset_lists[0][0];
    let worn = catalogue.worn_state(tone, 7);
    let words = (worn.drawable, worn.albedo, worn.normal, worn.material);
    assert_eq!(words, (0xD2, 0xA1, 0xB2, 0xC3));
    assert_eq!(worn.more, [(9, 0xF2), (8, 0xE3)]);
    assert_eq!(catalogue.worn_palette(tone), Some((0x50, [4, 5, 6])));
    assert_eq!(catalogue.worn_layered(tone), 0x60);
    // A state no kit of the chain states is worn as nothing.
    assert_eq!(catalogue.worn_state(tone, 8).drawable, 0);
}

#[test]
fn cull_group_and_masks_inherit_up_templates_and_combine_across_other_worn_kits() {
    let feet_group = 0xE062_2B84;
    let mut shoes_mask = [0u8; 32];
    shoes_mask[27] = 0x80;
    let mut dress_mask = [0u8; 32];
    dress_mask[27] = 0x01;
    dress_mask[28] = 0x3F;

    let mut feet_kit = asset_kit(1, 0, &[(7, 0xD1)]);
    feet_kit.states[0].cull_group = feet_group;

    let mut shoes_tpl = asset_kit(2, 0, &[(7, 0xD2)]);
    shoes_tpl.states[0].cull_masks = vec![(feet_group, shoes_mask)];
    let shoes_kit = asset_kit(3, 2, &[(7, 0xD3)]);

    let mut dress_kit = asset_kit(4, 0, &[(7, 0xD4)]);
    dress_kit.states[0].cull_masks = vec![(feet_group, dress_mask)];

    let catalogue = PedCatalogue {
        asset_lists: vec![vec![feet_kit, shoes_tpl, shoes_kit, dress_kit]],
        set_lists: Vec::new(),
    };
    let s_feet = catalogue.worn_state(&catalogue.asset_lists[0][0], 7);
    let s_shoes = catalogue.worn_state(&catalogue.asset_lists[0][2], 7);
    let s_dress = catalogue.worn_state(&catalogue.asset_lists[0][3], 7);
    assert_eq!(s_feet.cull_group, feet_group);
    assert_eq!(s_shoes.cull_masks, vec![(feet_group, shoes_mask)]);

    let worn = [(1, &s_feet), (3, &s_shoes), (4, &s_dress)];
    let combined = PedCatalogue::cull_mask_for(&worn, feet_group, 1);
    assert_eq!(combined[27], 0x81);
    assert_eq!(combined[28], 0x3F);
    // A kit with no cull group receives an all-zero mask.
    assert_eq!(PedCatalogue::cull_mask_for(&worn, 0, 1), [0; 32]);
}

#[test]
fn tiered_cull_masks_merge_tiers_one_and_two_and_ignore_higher_tiers() {
    let target_group = 0x1579_3985;
    let mut base_mask = vec![0u8; 32];
    base_mask[1] = 0xA8;
    let mut tier1_mask = vec![0u8; 32];
    tier1_mask[0] = 0xC0;
    let mut tier2_mask = vec![0u8; 32];
    tier2_mask[2] = 0x18;
    let mut tier3_mask = vec![0u8; 32];
    tier3_mask[3] = 0xFF;

    let mut inst = MetaInstance::new(n(0x37E5_2277));
    inst.set(
        n(CULL_MASKS),
        Value::Map(vec![(hash(target_group), Value::ByteArray(base_mask))]),
    );
    inst.set(
        n(CULL_MASKS_TIERED),
        Value::Map(vec![(
            hash(target_group),
            Value::Map(vec![
                (Value::Int(1), Value::ByteArray(tier1_mask)),
                (Value::Int(2), Value::ByteArray(tier2_mask)),
                (Value::Int(3), Value::ByteArray(tier3_mask)),
            ]),
        )]),
    );
    let parsed = cull_masks_of(&Members(&inst));
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].0, target_group);
    assert_eq!(parsed[0].1[0], 0xC0, "tier-1 bits merged");
    assert_eq!(parsed[0].1[1], 0xA8, "base bits kept");
    assert_eq!(parsed[0].1[2], 0x18, "tier-2 bits merged");
    assert_eq!(parsed[0].1[3], 0x00, "tier-3 bits excluded");
}
