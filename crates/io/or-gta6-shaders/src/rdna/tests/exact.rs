//! What the lowering no longer leaves to a device or to a guess: a group of several waves, the
//! first lane of a wave, a fused multiply-add of 16-bit floats and the kind of a loaded image.

use super::*;

/// A compute program of a group of `threads` that shares `shared_dwords` of memory.
fn group(threads: [u32; 3], shared_dwords: u32, words: Vec<u32>) -> Program {
    Program {
        launch: Some(Launch {
            user_registers: 2,
            group_axes: 0,
            group_size: false,
            threads,
            shared_dwords,
        }),
        ..program(ShaderKind::Compute, words)
    }
}

/// `v<dst>` = this thread's number in a group sixteen threads across.
fn thread_into(dst: u32) -> Vec<u32> {
    vec![
        vop2(op(opcodes::VOP2, "v_lshlrev_b32"), dst, I_ZERO + 4, 1),
        vop2(op(opcodes::VOP2, "v_add_u32"), dst, V, dst),
    ]
}

#[test]
fn a_wave_at_a_barrier_waits_for_the_group_s_other_waves() {
    // Each thread leaves three times its number at its own dword, the group meets, and each
    // reads the dword of the thread that mirrors it, which is in the other wave. The first
    // wave comes to the store by a block past the program's end, so later than the second.
    let (write, read) = (ds("ds_write_b32", 0), ds("ds_read_b32", 0));
    let mut words = thread_into(3);
    words.extend([
        vop2(op(opcodes::VOP2, "v_lshrrev_b32"), 4, I_ZERO + 6, 3),
        vop1(op(opcodes::VOP1, "v_readfirstlane_b32"), 22, V + 4),
        sopc(S_CMP_EQ_U32, 22, I_ZERO),
        sopp(S_CBRANCH_SCC1, 12),
        vop2(op(opcodes::VOP2, "v_lshlrev_b32"), 0, I_ZERO + 2, 3),
        vop2(op(opcodes::VOP2, "v_add_u32"), 1, V + 3, 3),
        vop2(op(opcodes::VOP2, "v_add_u32"), 1, V + 1, 3),
        write[0],
        write[1],
        sopp(op(opcodes::SOPP, "s_barrier"), 0),
        vop2(op(opcodes::VOP2, "v_xor_b32"), 5, LITERAL, 3),
        127,
        vop2(op(opcodes::VOP2, "v_lshlrev_b32"), 0, I_ZERO + 2, 5),
        read[0],
        read[1],
        S_ENDPGM,
        sopk(S_MOVK, 27, 7),
        sopp(S_BRANCH, 0xFFF2),
    ]);
    let out = translate(&group([16, 8, 1], 128, words)).unwrap();
    validate(&out.module);
    assert!(!out.subgroups);
    // A block of the waves' turns stands under an `if`, and its barriers in no `switch`.
    let switches = |s: &naga::Statement| matches!(s, naga::Statement::Switch { .. });
    let (_, main) = (out.module.functions.iter())
        .find(|(_, f)| f.name.as_deref() == Some("main_body"))
        .unwrap();
    assert_eq!(count(&main.body, &switches), 0);
    let ran = interp::run(&out.module, [16, 8, 1], &|_, _| None);
    for (thread, lane) in ran.iter().enumerate() {
        assert_eq!(lane.reg("v1"), 3 * (127 - thread as u32), "thread {thread}");
    }
}

#[test]
fn a_fused_multiply_add_of_halves_is_rounded_once_in_the_module() {
    // 7/4 * 293/512 is the middle of two 16-bit floats; less the least 16-bit float it is
    // the lower of them, where the sum rounded to a float first comes back to the middle
    // and then to the even one above. A factor of zero leaves the addend.
    let fused = vop3(op3("v_fma_f16"), 3, [V + 1, V + 2, V + 4], 0, 0);
    let plain = vop3(op3("v_fma_f16"), 6, [V + 5, V + 2, V + 4], 0, 0);
    let position = exp(POS0, [3, 3, 3, 3]);
    let mut words = Vec::new();
    for (register, half) in [(1, 0x3F00), (2, 0x3894), (4, 0x8001), (5, 0)] {
        words.extend([vop1(V_MOV, register, LITERAL), half]);
    }
    words.extend([fused[0], fused[1], plain[0], plain[1]]);
    words.extend([position[0], position[1], S_ENDPGM]);
    let out = lowered(ShaderKind::Vertex, words);
    assert!(out.approximations.is_empty(), "{:?}", out.approximations);
    let ran = interp::run(&out.module, [1, 1, 1], &|_, _| None).remove(0);
    assert_eq!([ran.reg("v3"), ran.reg("v6")], [0x3C01, 0x8001]);
}
