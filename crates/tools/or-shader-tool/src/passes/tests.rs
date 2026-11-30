use or_io::gta5::shaders::fxc::{GrcEffectPass, GrcEffectProgram, GrcEffectTechnique};

use super::*;

fn program(stage: GrcProgramStage, name: &str) -> GrcEffectProgram {
    GrcEffectProgram {
        stage,
        name: name.to_string(),
        variables: Vec::new(),
        cbuffers: Vec::new(),
        bytecode_offset: 0,
        bytecode_size: 0,
        shader_model: None,
    }
}

/// A pass binding the one-based positions `[vertex, pixel, compute, domain, geometry, hull]`.
fn pass(programs: [u8; 6]) -> GrcEffectPass {
    GrcEffectPass {
        programs,
        render_states: Vec::new(),
    }
}

fn technique(name: &str, passes: Vec<GrcEffectPass>) -> GrcEffectTechnique {
    GrcEffectTechnique {
        name: name.to_string(),
        passes,
    }
}

/// Programs in effect order: two vertex shaders, one pixel shader, one geometry shader.
fn effect() -> GrcEffect {
    GrcEffect {
        programs: vec![
            program(GrcProgramStage::Vertex, "vs_a"),
            program(GrcProgramStage::Pixel, "ps_a"),
            program(GrcProgramStage::Vertex, "vs_b"),
            program(GrcProgramStage::Geometry, "gs_a"),
        ],
        techniques: vec![
            technique("draw", vec![pass([1, 1, 0, 0, 0, 0])]),
            technique("shadow", vec![pass([2, 0, 0, 0, 1, 0])]),
            technique("depth", vec![pass([2, 0, 0, 0, 0, 0])]),
        ],
        ..GrcEffect::default()
    }
}

fn judge(failing: &'static [usize]) -> impl Fn(usize) -> Option<Outcome> {
    move |index| {
        Some(if failing.contains(&index) {
            Outcome::Failed(format!("program {index} failed"))
        } else {
            Outcome::Built
        })
    }
}

#[test]
fn a_pass_names_a_program_by_its_one_based_position_among_its_stages_programs() {
    // `depth` binds the second vertex program, `vs_b`, which is the third program of the effect.
    let mut tally = PassTally::default();
    tally.add_effect(&effect(), &judge(&[2]));
    assert_eq!(
        tally.techniques["depth"].built, 0,
        "vs_b failed, so the pass failed"
    );
    assert_eq!(tally.techniques["draw"].built, 1, "vs_a did not");
    assert_eq!(
        tally.causes["program 2 failed"], 2,
        "counted once for each pass that uses it"
    );
}
