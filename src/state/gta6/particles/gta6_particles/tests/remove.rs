//! A rule deleted from a scanned list's GTA V form and an event bound to another rule, as the
//! removals and the values its save writes.

use or_particle_model::list::{canonical, effect_rules_mut, events_mut, remove_emitter_rule};

use super::*;
use crate::state::gta6_particles_save::{from_ypt, remove::removals};

fn shown(list: &ParticleEffects) -> PtxFxList {
    let mut ypt = as_ypt(list);
    canonical(&mut ypt);
    ypt
}

#[test]
fn a_rule_deleted_takes_out_the_events_naming_it_and_the_rest_saves() {
    let stored = list();
    let mut ypt = shown(&stored);
    assert!(remove_emitter_rule(&mut ypt, "emit_a"));
    let effect = effect_rules_mut(&mut ypt).next().expect("an effect");
    events_mut(effect)
        .next()
        .expect("an event")
        .emitter_rule_name
        .clear();
    let gone = removals(&stored, &ypt);
    assert_eq!(gone.emitters, BTreeSet::from([0]));
    assert_eq!(gone.events, BTreeSet::from([(0, 0)]));
    assert!(gone.effects.is_empty() && gone.particles.is_empty());

    // The list as the removal leaves it, which the save reads again before writing its values.
    let mut after = stored.clone();
    after.emitters.clear();
    after.effects[0].events.clear();
    after.mesh_hashes.clear();
    assert_eq!(from_ypt(&after, &ypt), Ok(after));

    // An event that names no rule while its rules stay is refused, not dropped.
    let mut cleared = shown(&stored);
    let effect = effect_rules_mut(&mut cleared).next().expect("an effect");
    events_mut(effect)
        .next()
        .expect("an event")
        .emitter_rule_name
        .clear();
    assert!(removals(&stored, &cleared).is_empty());
    assert!(from_ypt(&stored, &cleared).is_err());
}
