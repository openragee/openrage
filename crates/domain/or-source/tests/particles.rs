//! A `.ypt` becomes a particles source and compiles back to a list that reads the same.
//!
//! ⚠ The lists are made here from the editor's own calls with small made-up names; the install's files are held to the same by
//! the suite of `or-particles`, which skips without an install.

use std::path::Path;

use or_io::decl::{File, Gen8};
use or_io::gta5::gen8::GrcTexture;
use or_io::gta5::particle::{PtxEventEmitter, PtxFxList};
use or_io::gta5::PgDictionary;
use or_particle_model::behaviour::{AccelerationBehaviour, Behaviour, ColourBehaviour};
use or_source::asset::Source;
use or_source::particles::{self, RULES};
use or_source::sample;
use or_source::textures::Extraction;

/// A list with an effect that fires one emitter and one particle rule, and one texture.
fn a_list() -> PtxFxList {
    let mut list = PtxFxList::<Gen8> {
        name: "fx_test".into(),
        ..Default::default()
    };
    assert!(or_particle_model::list::add_effect(&mut list, "fx_spark"));
    assert!(or_particle_model::list::add_emitter_rule(
        &mut list, "em_spark"
    ));
    assert!(or_particle_model::list::add_particle_rule(
        &mut list, "pt_spark"
    ));
    let effect = or_particle_model::list::effect_rules_mut(&mut list)
        .next()
        .expect("the effect");
    effect.num_loops = 3;
    effect.duration_max = 2.5;
    effect.timeline.events.push(Some(Box::new(PtxEventEmitter {
        emitter_rule_name: "em_spark".into(),
        particle_rule_name: "pt_spark".into(),
        ..Default::default()
    })));
    let particle = or_particle_model::list::particle_rules_mut(&mut list)
        .next()
        .expect("the particle rule");
    or_particle_model::list::set_behaviours(
        particle,
        &[
            Behaviour::Acceleration(AccelerationBehaviour::default()),
            Behaviour::Colour(ColourBehaviour::default()),
        ],
    );
    let dictionary =
        PgDictionary::<GrcTexture>::from_bytes(&sample::texture_dictionary("fx_smoke", 40))
            .expect("a sample dictionary reads");
    list.texture_dict = Some(Box::new(dictionary));
    or_particle_model::list::canonical(&mut list);
    list
}

fn extracted(bytes: &[u8], parent: &Path) -> std::path::PathBuf {
    particles::extract(
        bytes,
        "fx_test",
        parent,
        &Extraction {
            from_game: false,
            virtual_path: None,
        },
    )
    .unwrap_or_else(|problems| panic!("{problems:?}"))
}

#[test]
fn a_member_the_text_does_not_know_a_wrong_value_and_a_class_with_no_layout_are_refused_with_their_place(
) {
    let dir = tempfile::tempdir().unwrap();
    let folder = extracted(&a_list().to_bytes().unwrap(), dir.path());
    let original = std::fs::read_to_string(folder.join(RULES)).unwrap();
    for (from, to, says) in [
        (
            "\"num_loops\": 3",
            "\"num_loops\": 3, \"loops\": 1",
            "has no member `loops`",
        ),
        (
            "\"num_loops\": 3",
            "\"num_loops\": \"three\"",
            "effect_rules[0].num_loops is not a whole number",
        ),
        ("\"ptxu_Acceleration\"", "\"ptxu_Nothing\"", "has no layout"),
    ] {
        std::fs::write(folder.join(RULES), original.replace(from, to)).unwrap();
        let problems = particles::compile(&Source::open(&folder).unwrap()).unwrap_err();
        let said = problems
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ");
        assert!(said.contains(says), "{to}: {said}");
        assert!(said.contains(RULES), "{said}");
    }
}
