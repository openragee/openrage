//! The pure query behind the dressed ped: which drawable and texture each slot wears.
//!
//! No renderer and no install: the pack is a list of states, the ped's own outfit comes from the
//! staged base ped's metadata, and what is held is a list of file names.

mod common;

use common::{garment, FEET, JBIB, LOWR, P_HEAD};
use or_io::decl::File;
use or_io::meta::CPedVariationInfo;
use or_wardrobe::dress::{dress, BaseOutfit, By, Choice, Dressing, Tone, Wear};
use or_wardrobe::{Component, Ped, Wardrobe};

const WHAT: &str = "the_dressed_ped_wears_what_the_pack_states";

fn pack() -> Wardrobe {
    let mut w = Wardrobe::new("demo");
    w.garments.push(garment(
        Ped::Male,
        JBIB,
        Some(0),
        "models/jbib_000_u.ydd",
        &[
            "textures/jbib_a.ytd",
            "textures/jbib_b.ytd",
            "textures/jbib_c.ytd",
        ],
    ));
    w.garments.push(garment(
        Ped::Male,
        JBIB,
        Some(1),
        "models/jbib_001_u.ydd",
        &["textures/jbib_1a.ytd"],
    ));
    w.garments.push(garment(
        Ped::Male,
        LOWR,
        Some(0),
        "models/lowr_000_r.ydd",
        &["textures/lowr_a.ytd"],
    ));
    w.garments.push(garment(
        Ped::Male,
        FEET,
        Some(0),
        "models/feet_000_u.ydd",
        &["textures/feet_a.ytd"],
    ));
    w.garments.push(garment(
        Ped::Female,
        JBIB,
        Some(0),
        "models/f_jbib_000_u.ydd",
        &["textures/f_jbib_a.ytd"],
    ));
    w.garments.push(garment(
        Ped::Male,
        P_HEAD,
        Some(0),
        "models/p_head_000.ydd",
        &["textures/p_head_a.ytd"],
    ));
    // A place held: it holds a number and ships nothing.
    let mut held = garment(Ped::Male, JBIB, Some(2), "x", &[]);
    held.model = None;
    w.garments.push(held);
    w
}

fn wear(w: &Wardrobe, at: usize, variation: usize) -> Wear {
    Wear {
        garment: w.garments[at].id.clone(),
        variation,
    }
}

/// The base ped's own variation metadata, as the corpus stages it.
fn base_of(ped: Ped) -> Option<BaseOutfit> {
    let origin = or_test_support::owned_corpus_origin(
        "or-meta",
        env!("CARGO_MANIFEST_DIR"),
        "OPENRAGE_META_CORPUS",
        "binary",
    );
    if !origin.found() {
        or_test_support::skip_corpus(WHAT, "no metadata corpus is staged");
        return None;
    }
    let file = format!("rbm__platform__{}.ymt", ped.model());
    let bytes = std::fs::read(origin.path().join(&file)).ok().or_else(|| {
        or_test_support::skip_corpus(WHAT, format!("{file} is not staged"));
        None
    })?;
    let info = CPedVariationInfo::from_bytes(&bytes).expect("the base ped's metadata opens");
    Some(BaseOutfit::of(&info))
}

#[test]
fn wearing_a_garment_changes_exactly_its_slot_and_the_original_is_the_ped_without_the_pack() {
    let Some(base) = base_of(Ped::Male) else {
        return;
    };
    assert!(!base.is_empty(), "the base ped dresses its slots");
    let w = pack();
    let bare = dress(&w, &base, &Choice::new(Ped::Male));
    assert!(
        bare.worn.iter().all(|w| matches!(w.by, By::Base { .. })),
        "nothing chosen wears only the ped: {bare:?}"
    );

    let mut choice = Choice::new(Ped::Male);
    choice.wear = vec![wear(&w, 2, 0)];
    let dressed = dress(&w, &base, &choice);
    let changed: Vec<Component> = Component::ALL
        .into_iter()
        .filter(|c| bare.slot(*c) != dressed.slot(*c))
        .collect();
    assert_eq!(changed, [Component::Lowr], "{dressed:?}");

    choice.original = true;
    assert_eq!(
        dress(&w, &base, &choice),
        bare,
        "A of A/B is the ped as the game has it"
    );
}

#[test]
fn a_tone_chooses_the_base_head_and_its_texture_and_leaves_the_body() {
    let Some(base) = base_of(Ped::Female) else {
        return;
    };
    let w = Wardrobe::new("x");
    let white = dress(&w, &base, &Choice::new(Ped::Female));
    for tone in Tone::ALL {
        let mut choice = Choice::new(Ped::Female);
        choice.tone = tone;
        let dressing: Dressing = dress(&w, &base, &choice);
        let Some(By::Base { model, texture }) = dressing.slot(Component::Head).map(|w| &w.by)
        else {
            panic!("the head is the ped's: {dressing:?}");
        };
        assert_eq!(*model, format!("head_{:03}_r.ydd", tone.head()));
        assert_eq!(
            *texture,
            Some(format!(
                "head_diff_{:03}_a_{}.ytd",
                tone.head(),
                tone.word()
            ))
        );
        for component in Component::ALL.into_iter().filter(|c| *c != Component::Head) {
            assert_eq!(
                dressing.slot(component),
                white.slot(component),
                "{tone:?} {component:?}"
            );
        }
    }
}

/// Every garment of a pack somebody built and a server runs, worn alone: its slot wears the model and the texture the pack states, and those files are in the pack.
///
/// The pack is named by `OPENRAGE_REFERENCE_PACK` and only read; without it this skips, which is not a pass.
#[test]
fn for_a_reference_pack_the_query_selects_the_drawables_and_textures_its_slots_state() {
    let Some(root) = std::env::var_os("OPENRAGE_REFERENCE_PACK")
        .map(std::path::PathBuf::from)
        .filter(|p| p.join("stream").is_dir())
    else {
        or_test_support::skip_corpus(
            WHAT,
            "OPENRAGE_REFERENCE_PACK names no clothing resource; it is a pack of the owner's server, in no repository",
        );
        return;
    };
    let imported = or_wardrobe::import::import(&root, &or_wardrobe::import::Options::default())
        .expect("the reference imports");
    let w = imported.wardrobe;
    let (mut checked, mut missing) = (0usize, Vec::new());
    for garment in &w.garments {
        let (Some(ped), Some(or_wardrobe::Slot::Component(component)), Some(model)) =
            (garment.ped, garment.slot, garment.model.as_ref())
        else {
            continue;
        };
        let mut choice = Choice::new(ped);
        choice.wear = vec![Wear {
            garment: garment.id.clone(),
            variation: 0,
        }];
        let dressing = dress(&w, &BaseOutfit::default(), &choice);
        let Some(By::Garment {
            model: worn,
            texture,
            ..
        }) = dressing.slot(component).map(|w| &w.by)
        else {
            panic!("{}: the slot is not worn by it: {dressing:?}", garment.id);
        };
        assert_eq!(worn, model);
        assert_eq!(
            *texture,
            garment.variations.first().and_then(|v| v.texture.clone())
        );
        checked += 1;
        if !root.join(model).is_file() {
            missing.push(model.clone());
        }
    }
    assert!(checked > 1000, "{checked} garments were worn alone");
    assert!(
        missing.is_empty(),
        "{} of {checked} worn models are not files of the pack, the first {:?}",
        missing.len(),
        &missing[..missing.len().min(3)]
    );
}
