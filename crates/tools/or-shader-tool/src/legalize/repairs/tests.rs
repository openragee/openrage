use super::*;
use crate::legalize::{instructions, legalize};
use crate::spirv_testing::{dwords, entry, naga_validates, op};

fn words_of(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

fn insts_of(bytes: &[u8]) -> Vec<Vec<u32>> {
    let words = words_of(bytes);
    instructions(&words)
        .unwrap()
        .into_iter()
        .map(<[u32]>::to_vec)
        .collect()
}

/// A fragment shader that negates a value of the integer type `int_type` (an `OpTypeInt` width and signedness), or of a vector of two of it.
fn negating(signed: u32, vector: bool) -> Vec<u8> {
    let mut words = vec![0x0723_0203, 0x0001_0000, 0, 12, 0];
    words.extend(op(17, &[1]));
    words.extend(op(14, &[0, 1]));
    words.extend(entry(4, 1));
    words.extend(op(16, &[1, 7]));
    words.extend(op(19, &[2]));
    words.extend(op(33, &[3, 2]));
    words.extend(op(21, &[4, 32, signed]));
    words.extend(op(43, &[4, 5, 7]));
    let ty = if vector {
        words.extend(op(23, &[6, 4, 2]));
        words.extend(op(44, &[6, 8, 5, 5]));
        6
    } else {
        4
    };
    let operand = if vector { 8 } else { 5 };
    words.extend(op(54, &[2, 1, 0, 3]));
    words.extend(op(248, &[9]));
    words.extend(op(126, &[ty, 10, operand]));
    words.extend(op(253, &[]));
    words.extend(op(56, &[]));
    dwords(&words)
}

#[test]
fn naga_refuses_to_negate_an_unsigned_integer_until_it_is_subtracted_from_nought() {
    for vector in [false, true] {
        let raw = negating(0, vector);
        assert!(
            naga_validates(&raw).is_err(),
            "vector {vector}: naga takes it as it is"
        );
        let (legal, lowerings) = legalize(&raw).expect("legalized");
        assert_eq!(
            lowerings.unsigned_negations_subtracted, 1,
            "vector {vector}"
        );
        naga_validates(&legal).unwrap_or_else(|e| panic!("vector {vector}: {e}"));
        let insts = insts_of(&legal);
        assert!(
            !insts.iter().any(|i| opcode(i) == OP_S_NEGATE),
            "vector {vector}: no negation is left"
        );
        let sub = insts
            .iter()
            .find(|i| opcode(i) == OP_I_SUB)
            .expect("a subtraction");
        let zero = insts
            .iter()
            .find(|i| opcode(i) == OP_CONSTANT_NULL && i[2] == sub[3])
            .expect("its first operand is a null constant");
        assert_eq!(zero[1], sub[1], "of the type being negated");
    }
}

#[test]
fn a_private_variable_keeps_its_initializer() {
    let insts = vec![vec![header(OP_VARIABLE, 5), 6, 7, 6, 5]];
    let (out, count) = drop_workgroup_initializers(insts.clone());
    assert_eq!((count, out), (0, insts));
}

/// A fragment shader that writes the coverage mask through an array of one, as a translator declares it; `pointer_first` has the pointer type to the integer declared before the variable and not after it.
fn writing_a_sample_mask(pointer_first: bool) -> Vec<u8> {
    let mut words = vec![0x0723_0203, 0x0001_0000, 0, 14, 0];
    words.extend(op(17, &[1]));
    words.extend(op(14, &[0, 1]));
    let mut entry_words = vec![4, 1];
    entry_words.extend(crate::spirv_testing::string("main"));
    entry_words.push(8);
    words.extend(op(15, &entry_words));
    words.extend(op(16, &[1, 7]));
    words.extend(op(71, &[8, 11, 20]));
    words.extend(op(19, &[2]));
    words.extend(op(33, &[3, 2]));
    words.extend(op(21, &[4, 32, 0]));
    words.extend(op(43, &[4, 5, 1]));
    words.extend(op(28, &[6, 4, 5]));
    if pointer_first {
        words.extend(op(32, &[9, 3, 4]));
    }
    words.extend(op(32, &[7, 3, 6]));
    words.extend(op(59, &[7, 8, 3]));
    if !pointer_first {
        words.extend(op(32, &[9, 3, 4]));
    }
    words.extend(op(43, &[4, 10, 0]));
    words.extend(op(43, &[4, 11, 0xFFFF_FFFF]));
    words.extend(op(54, &[2, 1, 0, 3]));
    words.extend(op(248, &[12]));
    words.extend(op(65, &[9, 13, 8, 10]));
    words.extend(op(62, &[13, 11]));
    words.extend(op(253, &[]));
    words.extend(op(56, &[]));
    dwords(&words)
}

#[test]
fn naga_refuses_a_coverage_mask_declared_as_an_array_until_it_is_one_integer() {
    for pointer_first in [false, true] {
        let raw = writing_a_sample_mask(pointer_first);
        assert!(
            naga_validates(&raw).is_err(),
            "{pointer_first}: naga takes it as it is"
        );
        let (legal, lowerings) = legalize(&raw).expect("legalized");
        assert_eq!(lowerings.sample_masks_scalarized, 1, "{pointer_first}");
        let module = naga_validates(&legal).unwrap_or_else(|e| panic!("{pointer_first}: {e}"));
        let mask = module
            .entry_points
            .iter()
            .flat_map(|e| e.function.result.iter())
            .any(|r| {
                matches!(
                    r.binding,
                    Some(naga::Binding::BuiltIn(naga::BuiltIn::SampleMask))
                )
            });
        assert!(
            mask,
            "{pointer_first}: the entry point writes the sample mask"
        );
        let insts = insts_of(&legal);
        assert!(
            !insts.iter().any(|i| opcode(i) == OP_ACCESS_CHAIN),
            "{pointer_first}: the chain into the array is gone"
        );
        assert_eq!(
            words_of(&legal)[3],
            if pointer_first { 14 } else { 15 },
            "{pointer_first}: a pointer type is declared only when there is none to use"
        );
        // A pointer type to the integer is declared before the variable that uses it, whichever way the module had it
        let variable = insts.iter().position(|i| opcode(i) == OP_VARIABLE).unwrap();
        let variable_type = insts[variable][1];
        assert!(
            insts[..variable]
                .iter()
                .any(|i| opcode(i) == OP_TYPE_POINTER
                    && i[1] == variable_type
                    && i[2] == STORAGE_OUTPUT
                    && i[3] == 4),
            "{pointer_first}"
        );
    }
}
