//! The loops of a program whose end the lowered code does not show, and the mask of running
//! lanes kept to the lane a module runs.

use super::*;

const S_MOV_B64: &str = "s_mov_b64";
const EXEC: u32 = 126;
const VCC: u32 = 106;

fn s1(name: &str, dst: u32, src: u32) -> u32 {
    sop1(op(opcodes::SOP1, name), dst, src)
}

fn s2(name: &str, dst: u32, src0: u32, src1: u32) -> u32 {
    sop2(op(opcodes::SOP2, name), dst, src0, src1)
}

/// A vertex program of `words`, then its position.
fn vertex(mut words: Vec<u32>) -> Lowered {
    let position = exp(POS0, [0, 0, 0, 0]);
    words.extend([position[0], position[1], S_ENDPGM]);
    lowered(ShaderKind::Vertex, words)
}

/// A program that sets every lane of its wave running, then takes the lanes in turns: those
/// that hold the first running lane's `v1` run a turn, which counts in `v2`, and leave the
/// lanes still to take; it goes round while any is left. A program picks a texture by a
/// number that differs a lane with so.
fn lanes_in_turns() -> Vec<u32> {
    vec![
        s1(S_MOV_B64, EXEC, I_MINUS_ONE),
        vop1(V_MOV, 2, I_ZERO),
        vop1(V_MOV, 1, F_ONE),
        vop1(op(opcodes::VOP1, "v_readfirstlane_b32"), 20, V + 1),
        vopc(op(opcodes::VOPC, "v_cmp_eq_u32"), 20, 1),
        s1("s_and_saveexec_b64", 24, VCC),
        vop2(op(opcodes::VOP2, "v_add_u32"), 2, I_ONE, 2),
        s2("s_xor_b64", EXEC, EXEC, 24),
        // Back to the read of the first lane at word 3.
        sopp(op(opcodes::SOPP, "s_cbranch_execnz"), 0xFFFA),
    ]
}

#[test]
fn a_loop_over_a_wave_s_lanes_takes_this_lane_s_turn_and_ends() {
    let out = vertex(lanes_in_turns());
    // The machine stops a loop at 100,000 turns: with the 63 other lanes left in the mask, which
    // nothing a module runs takes out, this one went round for ever.
    let ran = interp::run(&out.module, [1, 1, 1], &|_, _| None).remove(0);
    assert_eq!(ran.reg("v2"), 1);
    assert_eq!([ran.reg("exec_lo"), ran.reg("exec_hi")], [0, 0]);
    assert_eq!(out.loops_not_shown_to_end(), 0);
    assert!(LOOP_OTHER_LANES.starts_with(LOOP_NOT_SHOWN));
    assert!(LOOP_UNCHANGING.starts_with(LOOP_NOT_SHOWN));
}
