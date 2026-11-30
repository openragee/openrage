use super::*;
use crate::spirv_testing::{dwords, fragment_with_a_demote, naga_reads};

#[test]
fn a_demoting_fragment_shader_is_refused_by_naga_until_it_is_legalized() {
    let original = fragment_with_a_demote(false);
    assert!(
        naga_reads(&original).is_err(),
        "naga refuses the translator's module"
    );
    let (legal, lowerings) = legalize(&original).unwrap();
    let module = naga_reads(&legal).expect("naga reads the legalized module");
    assert_eq!(module.entry_points.len(), 1);
    assert_eq!(
        lowerings,
        Lowerings {
            memory_model: true,
            capabilities_dropped: 4,
            float_modes_dropped: 1,
            local_size_ids: 0,
            demotes_to_kill: 1,
            demotes_kept: 0,
            ..Lowerings::default()
        }
    );
}

#[test]
fn a_phi_loses_the_operand_of_the_block_that_now_kills() {
    let (legal, _) = legalize(&fragment_with_a_demote(true)).unwrap();
    naga_reads(&legal).expect("naga reads the module once the phi names only live parents");
    let words: Vec<u32> = legal
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    let phis: Vec<&[u32]> = instructions(&words)
        .unwrap()
        .into_iter()
        .filter(|i| opcode(i) == OP_PHI)
        .collect();
    assert_eq!(phis.len(), 1);
    assert_eq!(phis[0], &[header(OP_PHI, 5), 4, 9, 5, 6]);
}

#[test]
fn bytes_that_are_not_a_module_are_refused() {
    assert!(matches!(
        legalize(&[1, 2, 3]),
        Err(LegalizeError::NotSpirv(_))
    ));
    assert!(matches!(
        legalize(&dwords(&[1, 2, 3, 4, 5])),
        Err(LegalizeError::NotSpirv(_))
    ));
    let overrun = dwords(&[MAGIC, 0x0001_0000, 0, 5, 0, 0x0009_0011, 1]);
    assert!(matches!(legalize(&overrun), Err(LegalizeError::Overrun(5))));
}
