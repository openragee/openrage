//! What a translated module computes against what the hardware does: 16-bit floats, helper
//! lanes, and a wave of 64 on a device of any width.

use super::*;

/// What a pixel program that kills the lanes whose input is under a half leaves in each lane
/// of a quad, by the instructions' definitions over the quad's four lanes: whether the lane
/// is killed, the register written while the killed lanes help, and the one written after.
fn quad(inputs: [f32; 4]) -> [(bool, f32, f32); 4] {
    let kill = inputs.map(|x| 0.5 > x);
    let live = kill.map(|killed| !killed);
    // Whole-quad mode: every lane of a quad that holds a live one.
    let helping = live.iter().any(|&l| l);
    std::array::from_fn(|lane| {
        let helped = if helping { inputs[lane] + 1.0 } else { 0.0 };
        (kill[lane], helped, if live[lane] { 1.0 } else { 0.0 })
    })
}

/// One pixel of the module run with `x` in every component of every input.
fn pixel(module: &naga::Module, x: f32) -> interp::Thread {
    let input = interp::Value::List(vec![interp::Value::F(x); 4]);
    let given = move |_: u32, binding: &naga::Binding| {
        matches!(binding, naga::Binding::Location { .. }).then(|| input.clone())
    };
    interp::run(module, [1, 1, 1], &given).remove(0)
}

#[test]
fn a_killed_pixel_lane_computes_on_for_its_quad_and_is_discarded_at_the_end() {
    let (exec, live, saved, helpers) = (126, 4, 8, 6);
    let last = exp(0, [6, 6, 6, 6]);
    let none = exp(9, [0, 0, 0, 0]);
    let words = vec![
        sop1(op(opcodes::SOP1, "s_mov_b64"), live, exec),
        sop1(op(opcodes::SOP1, "s_wqm_b64"), exec, exec),
        vintrp(1, 0, 0, 0, 1),
        sop1(op(opcodes::SOP1, "s_mov_b64"), saved, exec),
        // The lanes to kill run; they leave the live mask; where none is left the wave ends.
        vopc(V_CMPX_GT_F32, F_HALF, 0),
        sop2(op(opcodes::SOP2, "s_andn2_b64"), live, live, exec),
        sopp(S_CBRANCH_SCC0, 9),
        sop1(op(opcodes::SOP1, "s_wqm_b64"), helpers, live),
        sop2(op(opcodes::SOP2, "s_and_b64"), exec, saved, helpers),
        vop2(V_ADD_F32, 5, F_ONE, 0),
        sop2(op(opcodes::SOP2, "s_and_b64"), exec, exec, live),
        vop1(V_MOV, 6, F_ONE),
        last[0],
        last[1],
        S_ENDPGM,
        sop2(op(opcodes::SOP2, "s_and_b64"), exec, exec, live),
        none[0],
        none[1],
        S_ENDPGM,
    ];
    let out = lowered(ShaderKind::Pixel, words);
    assert!(out.approximations.is_empty(), "{:?}", out.approximations);
    for inputs in [
        [0.75, 0.25, 0.875, 0.125],
        [0.25, 0.25, 0.25, 0.75],
        [1.0; 4],
    ] {
        for (lane, (killed, helped, after)) in quad(inputs).into_iter().enumerate() {
            let ran = pixel(&out.module, inputs[lane]);
            assert_eq!(ran.killed, killed, "{inputs:?} lane {lane}");
            assert_eq!(ran.reg("v5"), helped.to_bits(), "{inputs:?} lane {lane}");
            assert_eq!(ran.reg("v6"), after.to_bits(), "{inputs:?} lane {lane}");
        }
    }
    // A quad with no live lane: the hardware computes nothing there and nothing reads what
    // a lane here computes, which is discarded like the rest of it.
    assert!(pixel(&out.module, 0.25).killed);
}

#[test]
fn a_16_bit_result_is_rounded_as_the_float_mode_the_program_wrote_says() {
    // 1 + 3/2048 lies midway between two 16-bit floats: toward zero it is the lower, to the
    // nearest the even one above. v1 = v0 narrowed after the mode's bits 2 and 3 are set,
    // v2 after they are cleared, v3 = the reciprocal root of the half in v4 while they are
    // set again.
    let tie = (1.0f32 + 3.0 / 2048.0).to_bits();
    let mode = |value: u32| {
        [
            sopk(op(opcodes::SOPK, "s_setreg_imm32_b32"), 0, 2177),
            value,
        ]
    };
    let narrowed = |dst| vop1(op(opcodes::VOP1, "v_cvt_f16_f32"), dst, V);
    let position = exp(POS0, [1, 1, 1, 1]);
    let mut words = vec![vop1(V_MOV, 0, LITERAL), tie];
    words.extend(mode(3));
    words.push(narrowed(1));
    words.extend(mode(0));
    words.push(narrowed(2));
    words.extend(mode(3));
    words.extend([vop1(V_MOV, 4, LITERAL), 0x3C1B]);
    words.push(vop1(op(opcodes::VOP1, "v_rsq_f16"), 3, V + 4));
    words.extend([position[0], position[1], S_ENDPGM]);
    let out = lowered(ShaderKind::Vertex, words);
    // Each write of the rounding bits is followed, so none is left unmodelled.
    assert!(!(out.approximations.keys()).any(|note| note.contains("float mode")));
    let ran = interp::run(&out.module, [1, 1, 1], &|_, _| None).remove(0);
    assert_eq!([ran.reg("v1"), ran.reg("v2")], [0x3C01, 0x3C02]);
    // A function's result is rounded to the nearest whatever the mode: this one lies past
    // the middle of two 16-bit floats, so toward zero it would be the lower.
    let root = 1.0 / (1.0f32 + 27.0 / 1024.0).sqrt();
    let nearest = u32::from(to_naga::half_bits(root));
    let worth = |half: u32| (1024 + (half & 0x3FF)) as f32 * 2f32.powi((half >> 10) as i32 - 25);
    assert!(worth(nearest) > root);
    assert_eq!(ran.reg("v3"), nearest);
}
