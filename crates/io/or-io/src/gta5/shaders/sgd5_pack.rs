//! An `SGD5` effect in the shapes of a shader pack's manifest: the passes the first version draws,
//! an effect of the techniques the renderer picks by name, and a program's constant buffers.

use crate::gta5::shaders::sgd5::{constant_units, Sgd5Effect, Sgd5File, Sgd5Program, Sgd5Table};
use crate::gta5::shaders::spirv_pack::{ConstantBuffer, Effect, Pass, Technique, Variable};

/// `SGD2`'s resource type code of a constant buffer.
const CONSTANT_BUFFER: u8 = 0x30;
/// The banks of a vertex and a pixel program.
const VERTEX_BANK: usize = 0;
const PIXEL_BANK: usize = 1;

/// Each (pass, bank-0 program, bank-1 program) of `effect` binding those two alone and on disk.
pub fn vertex_pixel_passes<'f>(
    file: &'f Sgd5File,
    effect: &Sgd5Effect,
) -> Vec<(usize, &'f Sgd5Program, &'f Sgd5Program)> {
    let program = |stated: u8, bank: usize| -> Option<&'f Sgd5Program> {
        let at = usize::from(stated.checked_sub(1)?);
        let index = *effect.programs.get(bank)?.get(at)?;
        file.program(bank, index).ok()
    };
    (effect.passes.iter().enumerate())
        .filter(|(_, pass)| pass.programs[PIXEL_BANK + 1..].iter().all(|p| *p == 0))
        .filter_map(|(i, pass)| {
            let vertex = program(pass.programs[VERTEX_BANK], VERTEX_BANK)?;
            let pixel = program(pass.programs[PIXEL_BANK], PIXEL_BANK)?;
            Some((i, vertex, pixel))
        })
        .collect()
}

/// The bank-0 and bank-1 programs of the first pass of `effect`'s technique `technique`, where
/// both are on disk and the pass binds no other.
// ⚠ A technique's passes follow those of the techniques before it; the index byte it states is not
// its first pass.
pub fn technique_programs<'f>(
    file: &'f Sgd5File,
    effect: &Sgd5Effect,
    technique: &str,
) -> Option<(&'f Sgd5Program, &'f Sgd5Program)> {
    technique_pass(file, effect, technique, 0)
}

/// The bank-0 and bank-1 programs of pass `nth` of `effect`'s technique `technique`, where both
/// are on disk and the pass binds no other.
pub fn technique_pass<'f>(
    file: &'f Sgd5File,
    effect: &Sgd5Effect,
    technique: &str,
    nth: usize,
) -> Option<(&'f Sgd5Program, &'f Sgd5Program)> {
    let at = (effect.techniques.iter()).position(|t| t.name == technique)?;
    if nth >= usize::from(effect.techniques[at].passes) {
        return None;
    }
    let first: usize = (effect.techniques[..at].iter())
        .map(|t| usize::from(t.passes))
        .sum();
    vertex_pixel_passes(file, effect)
        .into_iter()
        .find(|(pass, _, _)| *pass == first + nth)
        .map(|(_, vertex, pixel)| (vertex, pixel))
}

/// The bank-0 and bank-1 programs of the first pass of each technique of `effect`, in the
/// techniques' order, where both are on disk and the pass binds no other.
pub fn first_passes<'f>(
    file: &'f Sgd5File,
    effect: &Sgd5Effect,
) -> Vec<(&'f Sgd5Program, &'f Sgd5Program)> {
    let passes = vertex_pixel_passes(file, effect);
    let mut first = 0usize;
    let mut out = Vec::new();
    for technique in &effect.techniques {
        let found = passes.iter().find(|(pass, _, _)| *pass == first);
        if let (true, Some((_, vertex, pixel))) = (technique.passes > 0, found) {
            out.push((*vertex, *pixel));
        }
        first += usize::from(technique.passes);
    }
    out
}

/// The manifest effect: `draw` the first of `passes` not skinned, `drawskinned` the first that is.
// GTA VI's own technique names are not the renderer's.
pub fn pack_effect(name: &str, passes: &[(Pass, bool)]) -> Effect {
    let technique = |technique: &str, skinned: bool| {
        (passes.iter().find(|(_, s)| *s == skinned)).map(|(pass, _)| Technique {
            name: technique.to_string(),
            passes: vec![pass.clone()],
        })
    };
    Effect {
        name: name.to_string(),
        techniques: [technique("draw", false), technique("drawskinned", true)]
            .into_iter()
            .flatten()
            .collect(),
        ..Effect::default()
    }
}

/// The program's constant buffers as manifest layouts, named by `name_of` or else `0x` and +0x14.
// `name_of` takes a buffer's or variable's +0x10 and +0x14; a member of no fixed size is left out.
pub fn constant_buffers(
    table: &Sgd5Table,
    name_of: &dyn Fn(u32, u32) -> Option<String>,
) -> Vec<(u16, ConstantBuffer)> {
    let name = |hash: u32, semantic: u32| {
        name_of(hash, semantic).unwrap_or_else(|| format!("0x{semantic:08X}"))
    };
    (table.resources.iter())
        .filter(|r| r.code == CONSTANT_BUFFER)
        .map(|r| {
            let variables = (table.constants.iter())
                .filter(|c| c.cbuffer == Some(r.name_hash))
                .filter_map(|c| {
                    let units = u16::try_from(constant_units(c.code)?).ok()?;
                    let float = matches!(c.code, 0x09..=0x0E);
                    let (rows, columns) = if units == 16 { (4, 4) } else { (1, units) };
                    Some(Variable {
                        name: name(c.name_hash, c.semantic_hash),
                        offset: u32::from(c.offset),
                        size: 4 * u32::from(units) * u32::from(c.count.max(1)),
                        used: true,
                        scalar: if float { "float" } else { "int" }.to_string(),
                        rows,
                        columns,
                        elements: c.count,
                    })
                })
                .collect();
            let buffer = ConstantBuffer {
                name: name(r.name_hash, r.semantic_hash),
                size: r.buffer_size,
                variables,
            };
            (r.slot, buffer)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_effect_draws_with_its_first_plain_pass_and_skins_with_its_first_skinned_one() {
        let pass_of = |key: &str| Pass {
            stages: [(
                crate::gta5::shaders::spirv_pack::ShaderStageKind::Vertex,
                key.to_string(),
            )]
            .into(),
            states: Vec::new(),
        };
        let effect = pack_effect(
            "standard_y",
            &[
                (pass_of("a"), true),
                (pass_of("b"), false),
                (pass_of("c"), false),
                (pass_of("d"), true),
            ],
        );
        assert_eq!(effect.name, "standard_y");
        let names: Vec<(&str, &Pass)> = (effect.techniques.iter())
            .map(|t| (t.name.as_str(), &t.passes[0]))
            .collect();
        assert_eq!(
            names,
            vec![("draw", &pass_of("b")), ("drawskinned", &pass_of("a"))]
        );
        assert!(pack_effect("none", &[]).techniques.is_empty());
    }
}
