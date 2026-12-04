use super::*;

fn state(name: u32, drawable: u64, normal: u64) -> AssetState {
    AssetState {
        normal,
        drawable,
        ..empty_state(name)
    }
}

fn kit(id: u32, template_name: u32, states: Vec<AssetState>) -> AssetKit {
    AssetKit {
        id,
        template_name,
        category: 0,
        states,
        palette: 0,
        tints: [255; 3],
        layered: 0,
        tags: Vec::new(),
    }
}

fn catalogue(asset_kits: Vec<AssetKit>, set_kits: Vec<SetKit>) -> PedCatalogue {
    PedCatalogue {
        asset_lists: vec![asset_kits],
        set_lists: vec![set_kits],
    }
}

fn set(id: u32, members: &[(u32, u32)]) -> SetKit {
    SetKit {
        id,
        template_name: 0,
        scale: 0.0,
        members: (members.iter())
            .map(|&(kit, state)| super::super::ped_catalogue::SetMember { kit, state })
            .collect(),
        tags: Vec::new(),
    }
}

const STYLE: u32 = 0x5717;
const KIND: u32 = 0x7179;

#[test]
fn a_kit_takes_each_value_and_each_map_key_from_the_nearest_kit_of_its_chain() {
    let mut worn = kit(1, 2, Vec::new());
    worn.tints = [59, 59, 59];
    worn.tags = vec![(STYLE, vec![0xC1])];
    let mut middle_state = state(BASE, 0x10, 0);
    middle_state.cull_masks = vec![(0x11, [1; 32])];
    middle_state.more = vec![(0x77, 0x7000)];
    let mut middle = kit(2, 3, vec![middle_state]);
    middle.palette = 0xBA1E;
    middle.category = 0xCA7;
    middle.tints = [0, 0, 0];
    middle.tags = vec![(STYLE, vec![0xC2]), (KIND, vec![0xC3])];
    let mut root_state = state(BASE, 0x99, 0x22);
    root_state.cull_group = 0x6;
    root_state.cull_masks = vec![(0x11, [2; 32]), (0x12, [4; 32])];
    root_state.more = vec![(0x77, 0x7999), (0x78, 0x7800)];
    let root = kit(3, 0, vec![root_state]);
    let catalogues = [catalogue(vec![worn, middle, root], Vec::new())];
    let library = Library::new(&catalogues);
    let (at, first) = library.asset_kits(1)[0];

    let resolved = library.resolve(at, first, 0);

    assert_eq!(
        resolved.state.name, BASE,
        "a kit with no state wears its chain's Base"
    );
    assert_eq!(resolved.state.drawable, 0x10, "the nearer kit's word wins");
    assert_eq!(
        resolved.state.normal, 0x22,
        "a word only the root states is inherited"
    );
    assert_eq!(resolved.state.cull_group, 0x6);
    assert_eq!(
        resolved.state.cull_masks,
        vec![(0x11, [1; 32]), (0x12, [4; 32])],
        "each mask key from the nearest kit that states it"
    );
    assert_eq!(resolved.state.more_asset(0x77), Some(0x7000));
    assert_eq!(resolved.state.more_asset(0x78), Some(0x7800));
    assert_eq!((resolved.category, resolved.palette), (0xCA7, 0xBA1E));
    assert_eq!(
        resolved.tints,
        [59, 59, 59],
        "the kit's own tints in its template's palette"
    );
    assert_eq!(
        resolved.tag(STYLE),
        [0xC1],
        "a tag the kit states is its own"
    );
    assert_eq!(
        resolved.tag(KIND),
        [0xC3],
        "a tag only the template states is inherited"
    );
}

#[test]
fn a_template_chain_that_loops_ends() {
    let catalogues = [catalogue(
        vec![kit(1, 2, Vec::new()), kit(2, 1, vec![state(BASE, 5, 0)])],
        Vec::new(),
    )];
    let library = Library::new(&catalogues);
    let (at, first) = library.asset_kits(1)[0];
    assert_eq!(library.chain(at, first).len(), 2);
    assert_eq!(library.resolve(at, first, 0).state.drawable, 5);
}

#[test]
fn an_outfit_expands_through_nested_sets_and_wears_the_occurrence_of_a_kit_that_states_its_state() {
    const SHIRT: u32 = 0x5A;
    const TWICE: u32 = 0x7E;
    const PLAIN: u32 = 0x51;
    const DIRTY: u32 = 0x52;
    // The kit TWICE is in both catalogues, each time with another state.
    let first = catalogue(
        vec![
            kit(SHIRT, 0, vec![state(BASE, 0x100, 0)]),
            kit(TWICE, 0, vec![state(PLAIN, 0x200, 0)]),
        ],
        vec![set(0xA0, &[(SHIRT, BASE), (0xB0, 0)])],
    );
    let second = catalogue(
        vec![kit(TWICE, 0, vec![state(DIRTY, 0x300, 0)])],
        // The inner set names the outer one back, which would loop.
        vec![set(0xB0, &[(TWICE, DIRTY), (0xA0, 0), (0xDEAD, BASE)])],
    );
    let catalogues = [first, second];
    let library = Library::new(&catalogues);

    let character = library.assemble(&[0xA0], false);

    let drawables: Vec<u64> = character.parts.iter().map(|p| p.drawable()).collect();
    assert_eq!(drawables, [0x100, 0x300]);
    assert_eq!(character.parts[1].kit.catalogue, 1);
    assert_eq!(character.missing, [0xDEAD]);
}

fn part(layer: u32, masks: Vec<(u32, [u8; 32])>, cut: Option<u64>) -> CharacterPart {
    let mut state = state(BASE, u64::from(layer), 0);
    state.cull_group = layer;
    state.cull_masks = masks;
    state.more = cut.map(|word| (CULL_DRAWABLE, word)).into_iter().collect();
    CharacterPart {
        kit: ResolvedKit {
            catalogue: 0,
            id: layer,
            template: 0,
            category: 0,
            palette: 0,
            tints: [255; 3],
            layered: 0,
            tags: Vec::new(),
            state,
        },
        cull_mask: [0; 32],
        hidden: false,
    }
}

#[test]
fn a_layer_another_part_covers_wholly_is_hidden_and_one_it_covers_in_part_wears_its_cut_drawable() {
    const HAT: u32 = 1;
    const HAIR: u32 = 2;
    const TOP: u32 = 3;
    const UNDER: u32 = 4;
    let mut some = [0u8; 32];
    some[0] = 0b1010;
    let mut parts = vec![
        part(HAT, vec![(HAIR, [0xFF; 32])], None),
        part(HAIR, Vec::new(), None),
        part(TOP, vec![(UNDER, some)], None),
        part(UNDER, Vec::new(), Some(0x4CC)),
    ];

    apply_hide_masks(&mut parts);

    let hidden: Vec<bool> = parts.iter().map(|p| p.hidden).collect();
    assert_eq!(hidden, [false, true, false, false]);
    assert_eq!(parts[3].cull_mask, some);
    assert_eq!(
        parts[3].drawable(),
        0x4CC,
        "a part covered in part wears its cut drawable"
    );
    assert_eq!(parts[0].cull_mask, [0; 32]);
    assert_eq!(parts[0].drawable(), u64::from(HAT));
}
