//! A program that tests rays against the nodes of a structure it reads from memory, lowered
//! with the structure as one buffer of dwords and the test as one function of the module.

use naga::{Expression as E, Statement as S};

use super::*;

/// A compute program of one wave whose pipeline loads `s0` and `s1`.
fn compute(words: Vec<u32>) -> Program {
    Program {
        launch: Some(Launch {
            user_registers: 2,
            group_axes: 0,
            group_size: false,
            threads: [8, 8, 1],
            shared_dwords: 128,
        }),
        ..program(ShaderKind::Compute, words)
    }
}

pub(super) fn traced(words: Vec<u32>) -> Result<Lowered, RdnaError> {
    let options = Options {
        arena: true,
        ..Options::default()
    };
    let lowered = translate_with(&compute(words), &options)?;
    validate(&lowered.module);
    Ok(lowered)
}

fn named<'a>(module: &'a naga::Module, name: &str) -> &'a naga::Function {
    let found = (module.functions.iter()).find(|(_, f)| f.name.as_deref() == Some(name));
    found.unwrap_or_else(|| panic!("no function {name}")).1
}

/// The descriptor of a structure in `s8`..`s11`, its address word `first`, and the test of the
/// node in `v0` (and `v1` for the 64-bit form) by the ray in the registers after it.
pub(super) fn test_words(name: &str, first: u32, modes: u32) -> Vec<u32> {
    described(
        name,
        first,
        [
            sop1(op(opcodes::SOP1, "s_brev_b32"), 9, I_ONE),
            I_MINUS_ONE,
            modes,
        ],
    )
}

/// [`test_words`] of a descriptor whose second word is what `second` writes to `s9`, whose
/// third is the operand `third` and whose fourth the literal `modes`.
fn described(name: &str, first: u32, [second, third, modes]: [u32; 3]) -> Vec<u32> {
    let s_mov = op(opcodes::SOP1, "s_mov_b32");
    let test = mimg(name, 0, 0xF, 0);
    vec![
        sop1(s_mov, 8, first),
        second,
        sop1(s_mov, 10, third),
        sop1(s_mov, 11, LITERAL),
        modes,
        test[0],
        test[1],
    ]
}

pub(super) const MODES: u32 = 0x8900_03FF;
pub(super) const WIDE: &str = "image_bvh64_intersect_ray";

/// The register a dword of `function` is read from: a local's load, reread as a float or not.
fn register_of(function: &naga::Function, mut value: naga::Handle<E>) -> String {
    if let E::As { expr, .. } = function.expressions[value] {
        value = expr;
    }
    let E::Load { pointer } = function.expressions[value] else {
        panic!("{:?} is no register", function.expressions[value]);
    };
    let E::LocalVariable(local) = function.expressions[pointer] else {
        panic!("{:?} is no register", function.expressions[pointer]);
    };
    function.local_variables[local].name.clone().unwrap()
}

#[test]
fn the_call_takes_the_descriptor_s_word_the_node_and_the_ray_in_the_instruction_s_order() {
    let mut words: Vec<u32> = (0..12).map(|v| vop1(V_MOV, v, F_ONE)).collect();
    // The descriptor's first word is the user register `s1`.
    words.extend(test_words("image_bvh_intersect_ray", 1, MODES));
    words.push(S_ENDPGM);
    let out = traced(words).unwrap();
    let main = named(&out.module, "main_body");
    let statements = flat(&main.body);
    let (arguments, result) = (statements.iter())
        .find_map(|s| match s {
            S::Call {
                arguments,
                result: Some(result),
                ..
            } if arguments.len() == 6 => Some((arguments, *result)),
            _ => None,
        })
        .expect("no test of a node");
    // The structure's address word, the node, the far distance.
    let scalars: Vec<String> = (arguments[..3].iter())
        .map(|&argument| register_of(main, argument))
        .collect();
    assert_eq!(scalars, ["s8", "v0", "v1"]);
    // Then the origin, the direction and the direction's inverse, three registers each.
    let vectors: Vec<Vec<String>> = (arguments[3..].iter())
        .map(|&argument| {
            let E::Compose { ref components, .. } = main.expressions[argument] else {
                panic!("{:?} is no vector", main.expressions[argument]);
            };
            (components.iter())
                .map(|&part| register_of(main, part))
                .collect()
        })
        .collect();
    assert_eq!(
        vectors,
        [["v2", "v3", "v4"], ["v5", "v6", "v7"], ["v8", "v9", "v10"]]
    );
    // The four dwords answered go to the four registers from the instruction's destination.
    for k in 0..4u32 {
        let stored = statements.iter().any(|s| {
            let S::Store { pointer, value } = **s else {
                return false;
            };
            let E::LocalVariable(local) = main.expressions[pointer] else {
                return false;
            };
            main.local_variables[local].name.as_deref() == Some(&format!("v{k}"))
                && main.expressions[value]
                    == E::AccessIndex {
                        base: result,
                        index: k,
                    }
        });
        assert!(stored, "dword {k} of the answer is not in v{k}");
    }
}

/// Every statement of `block`, those of the blocks inside it too.
fn flat(block: &naga::Block) -> Vec<&S> {
    let mut all = Vec::new();
    for statement in block {
        all.push(statement);
        match statement {
            S::Block(inner) => all.extend(flat(inner)),
            S::If { accept, reject, .. } => {
                all.extend(flat(accept));
                all.extend(flat(reject));
            }
            S::Loop {
                body, continuing, ..
            } => {
                all.extend(flat(body));
                all.extend(flat(continuing));
            }
            _ => {}
        }
    }
    all
}
