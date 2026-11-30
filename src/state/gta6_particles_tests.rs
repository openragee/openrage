use std::collections::BTreeSet;

use or_io::gta6::headerless::{Evolution, KfpEntry};

use super::*;

fn hash(name: &str) -> u32 {
    Hash32::of(name).get()
}

const RATE: [([f32; 4], [f32; 4]); 1] = [([0.0; 4], [10.0, 12.0, 0.0, 0.0])];

fn value(id: u32, entries: &[([f32; 4], [f32; 4])]) -> Kfp {
    Kfp {
        id,
        base_id: id,
        entries: (entries.iter())
            .map(|&(time, value)| KfpEntry { time, value })
            .collect(),
    }
}

fn scalars(zoom: f32) -> SpawnedScalars {
    SpawnedScalars {
        duration: 1.5,
        playback_rate: 0.5,
        colour_tint: 0xFF20_4080,
        zoom,
        flags: 8,
    }
}

fn spawner(effect: Option<usize>, name: &str) -> Spawner {
    Spawner {
        scalars_min: scalars(90.0),
        scalars_max: scalars(110.0),
        effect,
        name: name.to_string(),
        trigger_info: 0.25,
        flags: [1, 0, 1, 0],
    }
}

fn domain(kind: usize, shape: u32, model: Option<&str>) -> Domain {
    Domain {
        shape,
        flags: [1, 0, 0, 1],
        file_version: 2.1,
        kfps: std::array::from_fn(|i| value(DOMAIN_KFPS[kind][i], &[])),
        model: model.map(|m| (m.to_string(), hash(m))),
    }
}

fn behaviour(class: Option<&'static str>, size: u64, kfps: Vec<Kfp>) -> Behaviour {
    Behaviour {
        at: 0,
        class,
        class_bit: Some(0),
        size,
        kfps,
        fields: Default::default(),
    }
}

/// One effect firing one emitter (a mesh creation domain, a sphere target) at one particle rule
/// that lists a first 0x10 behaviour, a `ptxu_Size`, a behaviour of no known class and a
/// `ptxu_Attractor`, and starts the effect from its first and third spawners.
fn list() -> ParticleEffects {
    let event = Event {
        start_ratio: 0.25,
        end_ratio: 0.75,
        emitter: 0,
        particle: 0,
        evolution_list: None,
        playback_rate_scalar: [1.0, 2.0],
        zoom_scalar: [3.0, 4.0],
        colour_tint: [0xFF00_FF00, 0xFFFF_FFFF],
    };
    let effect = EffectRule {
        at: 0x100,
        code: hash("fx_a"),
        name: "fx_a".into(),
        events: vec![event],
        evolution_list: Some(EvolutionList {
            evolutions: vec![Evolution {
                name: "speed".into(),
                override_value: 0.5,
                is_overridden: true,
            }],
            props: vec![],
        }),
        num_loops: -1,
        flags: [1, 2, 0, 1],
        rand_offset_pos: [0.5, 1.5, 2.5],
        times: [0.1, 0.2, 1.25, 2.0, 0.5, 1.5],
        culling_modes: [4, 0, 1, 0, 3, 1, 0, 1],
        culling_sphere_offset: [0.0, 0.0, 0.5],
        culling: [1.0, 20.0, 40.0, 10.0, 30.0],
        coln_range: 3.0,
        coln_probe_dist: 360.0,
        kfps: std::array::from_fn(|i| value(EFFECT_KFPS[i], &[])),
        data_volume: [0, 1, 2],
    };
    let emitter = EmitterRule {
        at: 0x400,
        code: hash("emit_a"),
        name: "emit_a".into(),
        domains: [
            Some(domain(0, 4, Some("mesh_a"))),
            Some(domain(1, 1, None)),
            None,
        ],
        kfps: std::array::from_fn(|i| value(EMITTER_KFPS[i], &RATE[..usize::from(i == 0)])),
        flags: 1,
    };
    let mut keys = [0u64; 13];
    keys[4] = 0x0A0B_0C0D_0E0F_1011;
    let particle = ParticleRule {
        at: 0x800,
        code: hash("part_a"),
        name: "part_a".into(),
        spawners: [
            spawner(Some(0), "fx_a"),
            spawner(None, ""),
            spawner(Some(0), "fx_a"),
        ],
        tex_frame_id: [2, 5],
        behaviours: vec![0, 1, 2, 3],
        class_bits: 0,
        texture_keys: keys,
        shader_words: vec![(0x73A7_7B34, 0)],
        shader_hash: 0x3FEE_018B,
        drawables: vec![],
        sort_type: 1,
        draw_type: 0,
    };
    let whd = [([0.0; 4], [1.0, 2.0, 3.0, 0.0])];
    let strength = [([0.0; 4], [7.0, 0.0, 0.0, 0.0])];
    let mut unclassed = behaviour(None, 0x50, vec![]);
    unclassed.class_bit = Some(26);
    let behaviours = vec![
        behaviour(None, 0x10, vec![]),
        behaviour(Some("ptxu_Size"), 0x118, vec![value(KFP_SIZE[1], &whd)]),
        unclassed,
        behaviour(
            Some("ptxu_Attractor"),
            0x90,
            vec![value(hash("ptxu_Attractor:m_strengthKFP"), &strength)],
        ),
    ];
    ParticleEffects {
        name: "test_list".into(),
        registry: vec![],
        effects: vec![effect],
        emitters: vec![emitter],
        particles: vec![particle],
        behaviours,
        drawable_hashes: BTreeSet::new(),
        mesh_hashes: BTreeSet::from([hash("mesh_a")]),
    }
}

#[test]
fn an_unedited_gta_v_form_gives_the_gta_vi_list_back() {
    let stored = list();
    let mut ypt = as_ypt(&stored);
    or_particle::list::canonical(&mut ypt);
    let back = crate::state::gta6_particles_save::from_ypt(&stored, &ypt);
    assert_eq!(back, Ok(stored));
}

#[test]
fn edits_of_the_shared_values_reach_the_gta_vi_list_and_any_other_is_refused() {
    use crate::state::gta6_particles_save::from_ypt;
    use or_particle::list::{effect_rules_mut, emitter_rules_mut, events_mut, particle_rules_mut};
    let stored = list();
    let mut ypt = as_ypt(&stored);
    or_particle::list::canonical(&mut ypt);
    let effect = effect_rules_mut(&mut ypt).next().expect("an effect");
    effect.duration_max = 9.0;
    effect.sort_events_by_distance = Bool8::new(false);
    events_mut(effect).next().expect("an event").colour_tint_max = 0x1020_3040;
    let emitter = emitter_rules_mut(&mut ypt).next().expect("an emitter");
    emitter.spawn_rate_over_time_kfp.keyframe.entries[0].value.y = 15.0;
    let rule = particle_rules_mut(&mut ypt)
        .next()
        .expect("a particle rule");
    rule.tex_frame_id_max = 6;
    for b in &mut rule.all_behaviours {
        let Ref::Own(b) = b else {
            continue;
        };
        let keys = match &mut **b {
            PtxBehaviourAny::PtxuSize(s) => &mut s.whd_max_kfp.keyframe.entries,
            PtxBehaviourAny::PtxuAttractor(a) => &mut a.strength_kfp.keyframe.entries,
            _ => continue,
        };
        keys[0].value.x += 8.0;
    }
    let edited = from_ypt(&stored, &ypt).expect("every edit has a place");
    let effect = &edited.effects[0];
    assert_eq!(effect.times[3], 9.0);
    assert_eq!(effect.flags, [0, 2, 0, 1], "only the flag edited changes");
    assert_eq!(effect.events[0].colour_tint, [0xFF00_FF00, 0x1020_3040]);
    let rate = &edited.emitters[0].kfps[0].entries[0];
    assert_eq!(rate.value, [10.0, 15.0, 0.0, 0.0]);
    assert_eq!(edited.particles[0].tex_frame_id, [2, 6]);
    let size = &edited.behaviours[1].kfps[0].entries[0];
    assert_eq!(size.value, [9.0, 2.0, 3.0, 0.0]);
    let strength = &edited.behaviours[3].kfps[0].entries[0];
    assert_eq!(strength.value, [15.0, 0.0, 0.0, 0.0]);
    assert_eq!(edited.emitters[0].domains, stored.emitters[0].domains);

    // A value the GTA VI list has no place for, and a rule renamed.
    let mut zoomed = ypt.clone();
    effect_rules_mut(&mut zoomed)
        .next()
        .expect("an effect")
        .zoom_level = 50.0;
    assert!(from_ypt(&stored, &zoomed).is_err());
    let mut renamed = ypt.clone();
    particle_rules_mut(&mut renamed)
        .next()
        .expect("a rule")
        .name = "part_b".into();
    assert!(from_ypt(&stored, &renamed).is_err());
}

#[path = "gta6_particles_open_tests.rs"]
mod open;

#[path = "gta6_particles_remove_tests.rs"]
mod remove;

#[path = "gta6_particle_colour_tests.rs"]
mod colour;
