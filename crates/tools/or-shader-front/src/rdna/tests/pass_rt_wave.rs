//! A program that tests nodes and is not a lane an invocation, lowered with its wave kept whole:
//! a lane mask is the wave's own number in every lane, a vector register is read and written at
//! a lane's number, and the lanes meet before an instruction of the memory their group shares.

use super::pass_rt::{test_words, MODES, WIDE};
use super::*;

/// A compute program of one wave of 32 lanes, a thread a lane, that tests a node last.
pub(super) fn wave_of_32(threads: u32, shared_dwords: u32, mut words: Vec<u32>) -> Program {
    words.extend(test_words(WIDE, I_ZERO, MODES));
    words.push(S_ENDPGM);
    Program {
        wave32: true,
        launch: Some(Launch {
            user_registers: 2,
            group_axes: 0,
            group_size: false,
            threads: [threads, 1, 1],
            shared_dwords,
        }),
        ..program(ShaderKind::Compute, words)
    }
}

pub(super) fn whole(program: &Program) -> Lowered {
    let options = Options {
        arena: true,
        ..Options::default()
    };
    let lowered = translate_with(program, &options).unwrap();
    validate(&lowered.module);
    assert!(!lowered.subgroups);
    assert!(
        lowered.approximations.is_empty(),
        "{:?}",
        lowered.approximations
    );
    lowered
}

/// `v<dst>` = this lane's number.
pub(super) fn lane_into(dst: u32) -> [u32; 2] {
    vop3(
        op3("v_mbcnt_lo_u32_b32"),
        dst,
        [I_MINUS_ONE, I_ZERO, 0],
        0,
        0,
    )
}

pub(super) fn s_mov(dst: u32, src: u32) -> u32 {
    sop1(op(opcodes::SOP1, "s_mov_b32"), dst, src)
}

pub(super) const EXEC_LO: u32 = 126;

#[test]
fn a_lane_the_group_has_no_thread_for_never_runs_whatever_a_program_moves_into_the_lane_mask() {
    // Eight threads of a wave of 32, each lane's number and fifty in `v19`. Every lane is
    // moved into the lane mask, then the third and those past the eighth, then those past the
    // eighth alone, then the complement of a number: the lanes that run are of the eight.
    let first = |dst: u32| vop1(op(opcodes::VOP1, "v_readfirstlane_b32"), dst, V + 19);
    let mut words = lane_into(20).to_vec();
    words.extend([
        vop2(op(opcodes::VOP2, "v_add_u32"), 19, I_ZERO + 50, 20),
        s_mov(EXEC_LO, I_MINUS_ONE),
        s_mov(24, EXEC_LO),
        s_mov(EXEC_LO, LITERAL),
        0xFFFF_FF04,
        s_mov(25, EXEC_LO),
        first(26),
        // No lane that runs is left, and the first lane read is the wave's first: a lane past
        // the eighth is no thread's, and nothing would hold what it is read for.
        s_mov(EXEC_LO, LITERAL),
        0xFFFF_FF00,
        s_mov(27, EXEC_LO),
        first(28),
        sopk(S_MOVK, 29, 0xF0),
        sop1(op(opcodes::SOP1, "s_not_b32"), EXEC_LO, 29),
        s_mov(30, EXEC_LO),
        s_mov(EXEC_LO, 24),
    ]);
    let out = whole(&wave_of_32(8, 0, words));
    let ran = interp::run(&out.module, [8, 1, 1], &|_, _| None);
    assert_eq!(ran.len(), 8);
    for (thread, lane) in ran.iter().enumerate() {
        let held = ["s24", "s25", "s26", "s27", "s28", "s30"].map(|name| lane.reg(name));
        assert_eq!(held, [0xFF, 4, 52, 0, 50, 0x0F], "lane {thread}");
    }
}
