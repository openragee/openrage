use or_io::gta5::shaders::spirv_pack::{
    NagaReach, Outcome, Production, Program, Reach, Reflection, ShaderStageKind, SpirvPack,
};

use super::*;

fn buffer(name: &str, size: u32, variables: &[&str]) -> BufferUse {
    BufferUse {
        name: name.into(),
        size,
        register: None,
        variables: variables.iter().map(|v| v.to_string()).collect(),
        used: variables.iter().map(|v| v.to_string()).collect(),
    }
}

fn element(semantic: &str, index: u32, component_type: u32, mask: u8) -> SignatureElement {
    SignatureElement {
        semantic: semantic.into(),
        index,
        system_value: 0,
        component_type,
        register: 0,
        mask,
    }
}

fn program(stage: &'static str, buffers: Vec<BufferUse>) -> ProgramCensus {
    ProgramCensus {
        stage,
        buffers,
        inputs: Vec::new(),
        outputs: Vec::new(),
        reads_instance: false,
    }
}

fn pass(stages: &[(&'static str, &str)]) -> PassCensus {
    PassCensus {
        stages: stages.iter().map(|(s, k)| (*s, k.to_string())).collect(),
        states: Vec::new(),
    }
}

fn technique(name: &str, passes: Vec<PassCensus>) -> TechniqueCensus {
    TechniqueCensus {
        name: name.into(),
        passes,
    }
}

/// A census of `effects` over `programs`, with every derived table worked out as [`Census::of`] does.
fn census_of(
    effects: Vec<EffectCensus>,
    programs: Vec<(&str, ProgramCensus)>,
    pack: Option<&SpirvPack>,
) -> Census {
    let mut census = Census {
        per_draw_names: PER_DRAW.iter().map(|n| n.to_string()).collect(),
        with_pack: pack.is_some(),
        effects,
        programs: (programs.into_iter())
            .map(|(key, program)| (key.to_string(), program))
            .collect(),
        ..Census::default()
    };
    census.count_states();
    census.classify();
    census.cost_draws();
    census.find_conflicts();
    census.judge_groups(pack);
    census.count_instancing();
    census.count_skinning();
    census
}

fn effect(name: &str, techniques: Vec<TechniqueCensus>) -> EffectCensus {
    EffectCensus {
        name: name.into(),
        techniques,
        globals: ["rage_matrices", "lighting_globals"]
            .iter()
            .map(|n| n.to_string())
            .collect(),
    }
}

#[test]
fn a_star_stands_for_any_run_and_case_does_not_tell_names_apart() {
    assert!(matches("gWorld", "gworld"));
    assert!(!matches("gWorld", "gWorldView"));
    assert!(matches("gWorldInverse*", "gWorldInverseTranspose"));
    assert!(matches("gWorldInverse*", "gWorldInverse"));
    assert!(matches("a*b*c", "a-b-b-c"));
    assert!(!matches("a*b*c", "a-c"));
    assert!(matches(
        "deferred*tint_drawskinned",
        "deferredalphacliptint_drawskinned"
    ));
    assert!(!matches(
        "deferred*tint_drawskinned",
        "deferred_drawskinned"
    ));
    assert!(matches("alt*_draw", "alt4_draw"));
    assert!(!matches("alt*_draw", "alt4_drawskinned"));
    assert!(!matches("draw", "unlit_draw"));
}

#[test]
fn a_buffer_is_per_draw_by_a_variable_per_frame_by_its_bank_and_still_otherwise() {
    let vertex = program(
        "VS",
        vec![
            buffer("rage_matrices", 256, &["gWorld", "gViewInverse"]),
            buffer("lighting_globals", 96, &["gDirectionalLight"]),
            buffer("thing_locals", 48, &["specularFalloff"]),
        ],
    );
    let pixel = program(
        "PS",
        vec![
            // The same buffer in the other stage is written once, at its largest
            buffer("rage_matrices", 192, &["gWorld"]),
            buffer("misc_globals", 80, &["globalScalars", "globalFade"]),
        ],
    );
    let census = census_of(
        vec![effect(
            "thing",
            vec![technique(
                "deferred_draw",
                vec![pass(&[("VS", "v"), ("PS", "p")])],
            )],
        )],
        vec![("v", vertex), ("p", pixel)],
        None,
    );
    let class = |name: &str| census.buffers[name].class;
    assert_eq!(class("rage_matrices"), BufferClass::PerDraw);
    assert_eq!(class("misc_globals"), BufferClass::PerDraw);
    assert_eq!(class("lighting_globals"), BufferClass::PerFrame);
    assert_eq!(class("thing_locals"), BufferClass::Still);
    assert_eq!(census.buffers["rage_matrices"].programs, 2);

    let [cost] = &census.draw_costs[..] else {
        panic!("one technique, one cost");
    };
    assert_eq!(cost.buffers["rage_matrices"], 256);
    assert_eq!(cost.bytes, 256 + 80);
    assert!(census.report().contains("rage_matrices"));
}

#[test]
fn an_input_asked_as_two_component_types_is_told_from_one_asked_at_two_widths() {
    let asking = |kind: u32, mask: u8| ProgramCensus {
        inputs: vec![
            element("BLENDINDICES", 0, kind, 0b1111),
            element("TEXCOORD", 1, 3, mask),
        ],
        ..program("VS", Vec::new())
    };
    let census = census_of(
        vec![effect(
            "ped",
            vec![
                technique("draw", vec![pass(&[("VS", "floats")])]),
                technique("drawskinned", vec![pass(&[("VS", "ints")])]),
            ],
        )],
        vec![("floats", asking(3, 0b0011)), ("ints", asking(1, 0b1111))],
        None,
    );
    let of = |semantic: &str| {
        (census.conflicts.iter())
            .find(|c| c.semantic == semantic)
            .expect("a conflict")
    };
    assert!(of("BLENDINDICES").types_differ);
    assert!(!of("TEXCOORD").types_differ);
    assert_eq!(census.conflicts.len(), 2);
}

fn pack_of(programs: &[(&str, Outcome)]) -> SpirvPack {
    let mut pack = SpirvPack::new(Production {
        translator: "test".into(),
        legalizer: "test".into(),
    });
    for (key, outcome) in programs {
        pack.programs.insert(
            key.to_string(),
            Program {
                stage: ShaderStageKind::Vertex,
                source_bytes: 1,
                outcome: outcome.clone(),
                reflection: Reflection::default(),
            },
        );
    }
    pack
}

fn translated(reached: Reach, cause: Option<&str>) -> Outcome {
    Outcome::Translated {
        spirv_bytes: 4,
        fidelity: or_io::gta5::shaders::spirv_pack::Fidelity::Equivalent,
        lowerings: Default::default(),
        naga: NagaReach {
            reached,
            cause: cause.map(str::to_string),
        },
    }
}

#[test]
fn an_effect_with_no_pass_that_builds_is_listed_with_why_and_one_with_a_pass_that_does_is_not() {
    let plain = |name: &str, key: &str| {
        effect(
            name,
            vec![technique("deferred_draw", vec![pass(&[("VS", key)])])],
        )
    };
    let effects = vec![
        plain("builds", "good"),
        plain("stops", "stopped"),
        plain("refused", "bad"),
        effect(
            "layered",
            vec![technique(
                "deferred_draw",
                vec![pass(&[("VS", "good"), ("GS", "good")])],
            )],
        ),
        // A second pass that builds is enough
        effect(
            "second",
            vec![technique(
                "deferred_draw",
                vec![pass(&[("VS", "bad")]), pass(&[("VS", "good")])],
            )],
        ),
        effect(
            "elsewhere",
            vec![technique("something_else", vec![pass(&[("VS", "bad")])])],
        ),
    ];
    let programs = || {
        ["good", "stopped", "bad"]
            .map(|key| (key, program("VS", Vec::new())))
            .to_vec()
    };
    let pack = pack_of(&[
        ("good", translated(Reach::MslWritten, None)),
        (
            "stopped",
            translated(Reach::Parsed, Some("a type naga lacks")),
        ),
        (
            "bad",
            Outcome::Refused {
                reason: "the translator refused it".into(),
            },
        ),
    ]);
    let census = census_of(effects.clone(), programs(), Some(&pack));
    let group = &census.groups["g-buffer"];
    assert_eq!((group.effects, group.unbuildable), (5, 3));
    let why = |effect: &str| {
        (census.unbuildable.iter())
            .find(|u| u.effect == effect)
            .map(|u| u.reason.as_str())
    };
    assert_eq!(why("builds"), None);
    assert_eq!(why("second"), None);
    assert_eq!(why("stops"), Some("naga: a type naga lacks"));
    assert_eq!(why("refused"), Some("the translator refused it"));
    assert_eq!(
        why("layered"),
        Some("a stage the graphics library lacks: GS")
    );

    // With no pack only the stages are judged
    let census = census_of(effects, programs(), None);
    assert_eq!(census.groups["g-buffer"].unbuildable, 1);
}

#[test]
fn instanced_names_their_geometry_stages_and_the_readers_of_an_instance_number_are_counted() {
    let through = ProgramCensus {
        // The last input carries the index of the viewport, and is not passed on
        inputs: vec![
            element("SV_Position", 0, 3, 15),
            element("TEXCOORD", 0, 3, 3),
            element("TEXCOORD", 15, 1, 1),
        ],
        outputs: vec![
            element("SV_Position", 0, 3, 15),
            element("TEXCOORD", 0, 3, 3),
            element("SV_ViewportArrayIndex", 0, 1, 1),
        ],
        ..program("GS", Vec::new())
    };
    // The position comes in under another name, and the index of the viewport with it
    let renames = ProgramCensus {
        inputs: vec![element("PASSPOS", 0, 3, 15), element("TEXCOORD", 1, 1, 1)],
        outputs: vec![
            element("SV_Position", 0, 3, 15),
            element("SV_ViewportArrayIndex", 0, 1, 1),
        ],
        ..program("GS", Vec::new())
    };
    let makes = ProgramCensus {
        inputs: vec![element("SV_Position", 0, 3, 15)],
        outputs: vec![
            element("SV_Position", 0, 3, 15),
            element("COLOR", 0, 3, 15),
            element("SV_ViewportArrayIndex", 0, 1, 1),
        ],
        ..program("GS", Vec::new())
    };
    let declared = vec![
        element("POSITION", 0, 3, 7),
        element("SV_InstanceID", 0, 1, 1),
    ];
    let reads = ProgramCensus {
        inputs: declared.clone(),
        reads_instance: true,
        ..program("VS", Vec::new())
    };
    let declares = ProgramCensus {
        inputs: declared,
        ..program("VS", Vec::new())
    };
    let census = census_of(
        vec![
            effect(
                "cascades",
                vec![
                    technique("wdcascade_draw", vec![pass(&[("VS", "v")])]),
                    technique(
                        "wdcascade_drawinstanced",
                        vec![pass(&[("VS", "v"), ("GS", "through")])],
                    ),
                    technique(
                        "lonely_drawinstanced",
                        vec![
                            pass(&[("VS", "v"), ("GS", "makes")]),
                            pass(&[("VS", "v"), ("GS", "renames")]),
                        ],
                    ),
                ],
            ),
            effect(
                "grass",
                vec![technique("deferred_draw", vec![pass(&[("VS", "reads")])])],
            ),
            effect(
                "plain",
                vec![technique(
                    "deferred_draw",
                    vec![pass(&[("VS", "declares")])],
                )],
            ),
        ],
        vec![
            ("v", program("VS", Vec::new())),
            ("through", through),
            ("makes", makes),
            ("renames", renames),
            ("reads", reads),
            ("declares", declares),
        ],
        None,
    );
    let found = &census.instancing;
    assert_eq!(found.instanced_techniques.len(), 2);
    assert_eq!(
        (found.instanced_passes, found.instanced_passes_with_geometry),
        (3, 3)
    );
    assert_eq!(
        (found.geometry_programs, found.geometry_pass_through),
        (3, 2)
    );
    assert_eq!(found.geometry_with_buffers, 0);
    assert!(found.deferred_instanced.is_empty());
    assert_eq!(
        found.without_twin.iter().collect::<Vec<_>>(),
        ["cascades"],
        "`lonely_draw` is no technique of it"
    );
    assert_eq!(
        found.instance_id_readers.keys().collect::<Vec<_>>(),
        ["grass"]
    );
    assert_eq!(
        found.instance_id_declared_only.iter().collect::<Vec<_>>(),
        ["plain"]
    );
}

#[test]
fn a_skinned_pass_is_counted_with_the_size_of_the_buffer_its_bones_are_in() {
    let skinned = program(
        "VS",
        vec![
            buffer("rage_matrices", 256, &["gWorld"]),
            buffer("rage_bonemtx", 12240, &[BONES]),
        ],
    );
    let census = census_of(
        vec![effect(
            "ped",
            vec![
                technique("deferred_draw", vec![pass(&[("VS", "plain")])]),
                technique("deferred_drawskinned", vec![pass(&[("VS", "skinned")])]),
                technique("unlit_drawskinned", vec![pass(&[("VS", "plain")])]),
            ],
        )],
        vec![("plain", program("VS", Vec::new())), ("skinned", skinned)],
        None,
    );
    let found = &census.skinning;
    assert_eq!((found.effects, found.techniques.len()), (1, 2));
    assert_eq!((found.passes, found.passes_without_bones), (2, 1));
    assert_eq!(found.bone_buffer.as_deref(), Some("rage_bonemtx"));
    assert_eq!(found.bone_buffer_sizes[&12240], 1);
    // The bones are among what a draw of the skinned technique writes
    let cost = (census.draw_costs.iter())
        .find(|c| c.technique == "deferred_drawskinned")
        .expect("its cost");
    assert_eq!(cost.bytes, 256 + 12240);
}

#[test]
fn a_pass_is_counted_under_each_block_it_sets_a_state_of_and_under_none_when_it_sets_none() {
    use or_io::gta5::shaders::render_state as rs;
    let stating = |states: &[(u32, u32)]| PassCensus {
        states: states.to_vec(),
        ..pass(&[("VS", "v")])
    };
    let census = census_of(
        vec![effect(
            "thing",
            vec![
                technique(
                    "deferred_draw",
                    vec![
                        stating(&[(rs::CULLMODE, 1), (rs::ZWRITEENABLE, 0)]),
                        stating(&[(rs::CULLMODE, 3)]),
                        // A state of no block makes none
                        stating(&[(rs::ALPHAREF, 100)]),
                    ],
                ),
                technique("elsewhere", vec![stating(&[(rs::ALPHABLENDENABLE, 1)])]),
            ],
        )],
        vec![("v", program("VS", Vec::new()))],
        None,
    );
    let all = &census.states;
    assert_eq!((all.passes, all.stating_nothing), (4, 1));
    assert_eq!(all.stating[&StateBlock::Rasterizer], 2);
    assert_eq!(all.stating[&StateBlock::DepthStencil], 1);
    assert_eq!(all.stating[&StateBlock::Blend], 1);
    assert_eq!(all.values[&rs::CULLMODE], [(1, 1), (3, 1)].into());
    let group = &census.group_states["g-buffer"];
    assert_eq!((group.passes, group.stating_nothing), (3, 1));
    assert_eq!(group.stating.get(&StateBlock::Blend), None);
}
