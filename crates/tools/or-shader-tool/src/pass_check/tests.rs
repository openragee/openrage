use super::*;

use or_io::gta5::shaders::fxc::{GrcEffectPass, GrcEffectProgram, GrcEffectTechnique};

use crate::dxbc_testing::{plain_vertex_shader, red_pixel_shader};

/// Programs laid end to end, the techniques naming them by one-based position: `(technique, [(passes of programs per slot)])`.
fn effect(
    blobs: &[(GrcProgramStage, Vec<u8>)],
    techniques: &[(&str, &[[u8; 6]])],
) -> (GrcEffect, Vec<u8>) {
    let mut bytes = Vec::new();
    let mut programs = Vec::new();
    for (stage, blob) in blobs {
        programs.push(GrcEffectProgram {
            stage: *stage,
            name: String::new(),
            variables: Vec::new(),
            cbuffers: Vec::new(),
            bytecode_offset: bytes.len(),
            bytecode_size: blob.len(),
            shader_model: None,
        });
        bytes.extend_from_slice(blob);
    }
    let techniques = techniques
        .iter()
        .map(|(name, passes)| GrcEffectTechnique {
            name: name.to_string(),
            passes: passes
                .iter()
                .map(|programs| GrcEffectPass {
                    programs: *programs,
                    render_states: Vec::new(),
                })
                .collect(),
        })
        .collect();
    (
        GrcEffect {
            programs,
            techniques,
            ..GrcEffect::default()
        },
        bytes,
    )
}

fn drawing() -> (GrcEffect, Vec<u8>) {
    effect(
        &[
            (GrcProgramStage::Vertex, plain_vertex_shader()),
            (GrcProgramStage::Pixel, red_pixel_shader()),
        ],
        &[
            ("draw", &[[1, 1, 0, 0, 0, 0]]),
            ("again", &[[1, 1, 0, 0, 0, 0]]),
            ("depth", &[[1, 0, 0, 0, 0, 0]]),
        ],
    )
}

/// A compiler whose pipeline build panics, as a backend writer can.
struct Panicking;

impl ModuleCompiler for Panicking {
    fn compile(&self, _: &naga::Module) -> Result<(), String> {
        Ok(())
    }

    fn compile_pipeline(&self, _: &naga::Module, _: Option<&naga::Module>) -> Result<(), String> {
        panic!("a writer gave up")
    }
}

#[test]
fn a_pipeline_build_that_panics_is_a_cause_and_not_a_crash() {
    let (parsed, bytes) = drawing();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let tally = check_effects(&[(parsed, &bytes)], Some(&Panicking));
    std::panic::set_hook(previous);
    let pipelines = tally.pipelines.unwrap();
    assert_eq!((pipelines.passes, pipelines.built), (3, 0));
    assert_eq!(pipelines.causes["building the pipeline panicked"], 3);
}

/// A compiler that keeps the vertex stage it was asked to build.
struct Recording(std::sync::Mutex<Option<naga::Module>>);

impl ModuleCompiler for Recording {
    fn compile(&self, _: &naga::Module) -> Result<(), String> {
        Ok(())
    }

    fn compile_pipeline(
        &self,
        vertex: &naga::Module,
        _: Option<&naga::Module>,
    ) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(vertex.clone());
        Ok(())
    }
}

#[test]
fn a_pair_is_linked_before_it_is_built_so_the_vertex_stage_carries_the_pixel_stages_interpolation()
{
    let vertex = naga::front::wgsl::parse_str(
        "@vertex fn main() -> @location(0) vec4<f32> { return vec4<f32>(0.0); }",
    )
    .unwrap();
    let pixel = naga::front::wgsl::parse_str(
        "@fragment fn main(@location(0) @interpolate(flat) a: vec4<f32>) -> @location(0) vec4<f32> { return a; }",
    )
    .unwrap();
    let compiler = Recording(Default::default());
    compile_linked(&compiler, vertex, Some(&pixel)).unwrap();
    let built = compiler.0.lock().unwrap().take().unwrap();
    let Some(naga::Binding::Location { interpolation, .. }) = built.entry_points[0]
        .function
        .result
        .as_ref()
        .unwrap()
        .binding
    else {
        panic!("a location binding");
    };
    assert_eq!(interpolation, Some(naga::Interpolation::Flat));

    // A vertex stage alone is built as it is
    let alone = naga::front::wgsl::parse_str(
        "@vertex fn main() -> @location(0) vec4<f32> { return vec4<f32>(0.0); }",
    )
    .unwrap();
    compile_linked(&compiler, alone, None).unwrap();
    assert!(compiler.0.lock().unwrap().is_some());
}
