use or_io::gta5::shaders::fxc::{GrcEffectPass, GrcEffectProgram, GrcEffectTechnique};

use super::*;
use crate::dxbc_testing::{
    plain_vertex_shader, rdef_with_buffers, red_pixel_shader, textured_pixel_shader,
};

/// A shader whose constant buffer `Globals` holds `gTint` and `gFade`, sampling `Diffuse` from `texture_register` through s2.
fn textured_in(texture_register: u32) -> Vec<u8> {
    let reflection = rdef_with_buffers(
        &[
            ("Globals", 0, 3),
            ("Diffuse", 2, texture_register),
            ("DiffuseSampler", 3, 2),
        ],
        &[("Globals", 32, &[("gTint", 0, 16), ("gFade", 16, 16)])],
    );
    textured_pixel_shader(3, texture_register, 2, Some(reflection))
}

fn textured() -> Vec<u8> {
    textured_in(5)
}

fn sha1_of(bytes: &[u8]) -> String {
    format!("{:x}", Sha1::digest(bytes))
}

/// An effect whose programs are `blobs` laid end to end, each in the stage given.
fn source(
    name: &str,
    blobs: &[(GrcProgramStage, Vec<u8>)],
    techniques: &[(&str, &[[u8; 6]])],
) -> SourceEffect {
    let mut bytes = Vec::new();
    let mut programs = Vec::new();
    for (stage, blob) in blobs {
        programs.push(GrcEffectProgram {
            stage: *stage,
            name: format!("program{}", programs.len()),
            variables: Vec::new(),
            cbuffers: Vec::new(),
            bytecode_offset: bytes.len(),
            bytecode_size: blob.len(),
            shader_model: None,
        });
        bytes.extend_from_slice(blob);
    }
    SourceEffect {
        name: name.to_string(),
        source_path: format!("{name}.fxc"),
        effect: GrcEffect {
            vertex_type: 7,
            programs,
            techniques: techniques
                .iter()
                .map(|(technique, passes)| GrcEffectTechnique {
                    name: technique.to_string(),
                    passes: passes
                        .iter()
                        .map(|programs| GrcEffectPass {
                            programs: *programs,
                            render_states: Vec::new(),
                        })
                        .collect(),
                })
                .collect(),
            ..GrcEffect::default()
        },
        bytes,
    }
}

/// A vertex and a pixel shader, drawn by one pass of `draw` and of `again`.
fn drawing_effect() -> SourceEffect {
    source(
        "gta_default",
        &[
            (GrcProgramStage::Vertex, plain_vertex_shader()),
            (GrcProgramStage::Pixel, red_pixel_shader()),
        ],
        &[
            ("draw", &[[1, 1, 0, 0, 0, 0]]),
            ("again", &[[1, 1, 0, 0, 0, 0]]),
        ],
    )
}

#[test]
fn a_pixel_shader_is_translated_described_and_kept_as_a_module() {
    let Baked {
        program,
        module,
        buffers,
    } = translate_one(&textured(), GrcProgramStage::Pixel);
    assert_eq!(program.stage, ShaderStageKind::Pixel);
    let Outcome::Translated {
        spirv_bytes,
        fidelity,
        lowerings,
        naga,
    } = &program.outcome
    else {
        panic!("{:?}", program.outcome);
    };
    assert_eq!(*fidelity, Fidelity::Equivalent);
    assert_eq!(lowerings.get("memory_model"), Some(&1));
    assert_eq!(naga.reached, Reach::MslWritten, "{:?}", naga.cause);
    let module = module.expect("a translated program has a module");
    assert_eq!(module.len(), *spirv_bytes as usize);
    assert_eq!(module[..4], 0x0723_0203_u32.to_le_bytes());

    let described: Vec<_> = program
        .reflection
        .bindings
        .iter()
        .map(|b| (b.name.as_str(), b.class, b.register, b.set, b.binding))
        .collect();
    assert_eq!(
        described,
        vec![
            ("Globals", BindingClass::Cbv, 3, 1, 3),
            ("Diffuse", BindingClass::Srv, 5, 1, 37),
            ("DiffuseSampler", BindingClass::Sampler, 2, 1, 18),
        ]
    );
    assert_eq!(program.reflection.inputs[0].semantic, "TEXCOORD");
    assert_eq!(program.reflection.outputs[0].semantic, "SV_Target");

    assert_eq!(buffers.len(), 1);
    let (key, layout) = &buffers[0];
    assert_eq!(program.reflection.constant_buffers, vec![key.clone()]);
    assert_eq!((layout.name.as_str(), layout.size), ("Globals", 32));
    let members: Vec<_> = layout
        .variables
        .iter()
        .map(|v| {
            (
                v.name.as_str(),
                v.offset,
                v.size,
                v.used,
                v.scalar.as_str(),
                v.rows,
                v.columns,
            )
        })
        .collect();
    assert_eq!(
        members,
        vec![
            ("gTint", 0, 16, true, "float", 1, 4),
            ("gFade", 16, 16, true, "float", 1, 4),
        ]
    );
}

#[test]
fn a_bake_leaves_no_temporary_file_behind() {
    let tmp = tempfile::tempdir().unwrap();
    bake_effects(&[drawing_effect()], tmp.path(), &production(), "").unwrap();
    let mut stack = vec![tmp.path().to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let extension = path.extension().unwrap().to_string_lossy().into_owned();
                assert!(["spv", "json"].contains(&extension.as_str()), "{path:?}");
            }
        }
    }
}

#[test]
fn the_states_a_pass_sets_are_in_the_manifest_as_the_effect_states_them() {
    let tmp = tempfile::tempdir().unwrap();
    let mut effect = drawing_effect();
    // The first technique's pass culls no face and writes no depth; the second sets nothing
    effect.effect.techniques[0].passes[0].render_states = vec![(6, 1), (2, 0)];
    let (pack, _) = bake_effects(&[effect], tmp.path(), &production(), "").unwrap();
    let states: Vec<Vec<(u32, u32)>> = (pack.effects[0].techniques.iter())
        .flat_map(|technique| &technique.passes)
        .map(|pass| pass.states.iter().map(|s| (s.state, s.value)).collect())
        .collect();
    assert_eq!(states, [vec![(6, 1), (2, 0)], vec![]]);
    // And they are what the manifest on disk holds
    let written = std::fs::read(tmp.path().join(MANIFEST_FILE)).unwrap();
    let read: SpirvPack = serde_json::from_slice(&written).unwrap();
    assert_eq!(read, pack);
    assert_eq!(read.schema_version, PACK_VERSION);
}

#[test]
fn a_second_bake_reuses_what_the_first_wrote_and_a_missing_module_is_made_again() {
    let tmp = tempfile::tempdir().unwrap();
    let production = production();
    let (first, _) = bake_effects(&[drawing_effect()], tmp.path(), &production, "").unwrap();

    let (second, report) = bake_effects(&[drawing_effect()], tmp.path(), &production, "").unwrap();
    assert_eq!((report.reused, report.baked), (2, 0));
    assert_eq!(second, first);

    let key = sha1_of(&red_pixel_shader());
    std::fs::remove_file(tmp.path().join(module_path(&key))).unwrap();
    let (_, report) = bake_effects(&[drawing_effect()], tmp.path(), &production, "").unwrap();
    assert_eq!((report.reused, report.baked), (1, 1));
    assert!(tmp.path().join(module_path(&key)).is_file());
}

#[test]
fn a_manifest_of_another_schema_is_not_reused_even_when_the_same_tools_wrote_it() {
    let tmp = tempfile::tempdir().unwrap();
    let production = production();
    bake_effects(&[drawing_effect()], tmp.path(), &production, "").unwrap();
    let path = tmp.path().join(MANIFEST_FILE);
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    manifest["schema_version"] = (PACK_VERSION + 1).into();
    std::fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let (_, report) = bake_effects(&[drawing_effect()], tmp.path(), &production, "").unwrap();
    assert_eq!((report.reused, report.baked), (0, 2));
}

#[test]
fn a_module_cut_short_on_disk_is_not_reused() {
    let tmp = tempfile::tempdir().unwrap();
    let production = production();
    bake_effects(&[drawing_effect()], tmp.path(), &production, "").unwrap();
    let key = sha1_of(&plain_vertex_shader());
    let path = tmp.path().join(module_path(&key));
    let whole = std::fs::read(&path).unwrap();
    std::fs::write(&path, &whole[..whole.len() - 4]).unwrap();
    let (_, report) = bake_effects(&[drawing_effect()], tmp.path(), &production, "").unwrap();
    assert_eq!((report.reused, report.baked), (1, 1));
    assert_eq!(std::fs::read(&path).unwrap(), whole);
}

#[test]
fn a_pack_made_by_another_translator_or_legalizer_is_not_reused() {
    let tmp = tempfile::tempdir().unwrap();
    let mut production = production();
    bake_effects(&[drawing_effect()], tmp.path(), &production, "").unwrap();
    production.legalizer = "another".into();
    let (pack, report) = bake_effects(&[drawing_effect()], tmp.path(), &production, "").unwrap();
    assert_eq!((report.reused, report.baked), (0, 2));
    assert_eq!(pack.produced_by.legalizer, "another");
}

#[test]
fn a_folder_that_cannot_be_written_is_an_error_and_not_a_pack() {
    let tmp = tempfile::tempdir().unwrap();
    let blocker = tmp.path().join("blocker");
    std::fs::write(&blocker, b"a file where a folder was wanted").unwrap();
    let result = bake_effects(
        &[drawing_effect()],
        &blocker.join("pack"),
        &production(),
        "",
    );
    assert!(matches!(result, Err(PackError::Write { .. })), "{result:?}");
}

#[test]
fn a_bake_removes_the_modules_no_program_names_and_what_a_killed_run_left_and_nothing_else() {
    let tmp = tempfile::tempdir().unwrap();
    let production = production();
    let (pack, report) = bake_effects(&[drawing_effect()], tmp.path(), &production, "").unwrap();
    assert_eq!(report.swept, 0, "a first bake has nothing to remove");
    let kept: Vec<String> = pack
        .programs
        .iter()
        .filter(|(_, p)| matches!(p.outcome, Outcome::Translated { .. }))
        .map(|(key, _)| key.clone())
        .collect();
    assert!(!kept.is_empty());
    let shard = |key: &str| tmp.path().join("spirv").join(&key[..2]);
    // A module of a program the pack no longer has, a temporary file of a killed run, and two things that are not a module's
    let stray = tmp
        .path()
        .join(module_path(&format!("ff{}", "0".repeat(38))));
    std::fs::create_dir_all(stray.parent().unwrap()).unwrap();
    std::fs::write(&stray, b"old").unwrap();
    let temporary = shard(&kept[0]).join("abc.tmp99999");
    std::fs::write(&temporary, b"half").unwrap();
    let note = shard(&kept[0]).join("notes.txt");
    std::fs::write(&note, b"mine").unwrap();
    let outside = tmp.path().join("other.spv");
    std::fs::write(&outside, b"not in spirv").unwrap();

    let (_, again) = bake_effects(&[drawing_effect()], tmp.path(), &production, "").unwrap();
    assert_eq!(
        (again.reused, again.baked, again.swept),
        (kept.len() + (pack.programs.len() - kept.len()), 0, 2)
    );
    assert!(!stray.exists() && !temporary.exists());
    assert!(
        !stray.parent().unwrap().exists(),
        "its folder was left empty and goes"
    );
    assert!(
        note.exists() && outside.exists(),
        "only a module's or a temporary file is touched"
    );
    for key in &kept {
        assert!(
            tmp.path().join(module_path(key)).is_file(),
            "{key} was kept"
        );
    }
    assert!(tmp.path().join(MANIFEST_FILE).is_file());
    // Nothing is left to remove the next time
    let (_, last) = bake_effects(&[drawing_effect()], tmp.path(), &production, "").unwrap();
    assert_eq!(last.swept, 0);
}
