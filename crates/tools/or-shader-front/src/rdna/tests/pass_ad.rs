//! The leftovers: a mesh group's memory filled by running its threads, a texel compared and
//! swapped without the exchange, a pixel program's ordered section run in no order, and the
//! least and the greatest of floats where an operand is NaN.

use super::*;

#[test]
fn a_least_and_a_greatest_with_a_nan_give_the_other_operand_and_of_two_the_second() {
    const FIRST: u32 = 0x7FC0_0001;
    const SECOND: u32 = 0x7FC0_0002;
    let (min, max) = (
        op(opcodes::VOP2, "v_min_f32"),
        op(opcodes::VOP2, "v_max_f32"),
    );
    let mut words = vec![
        vop1(V_MOV, 5, LITERAL),
        FIRST,
        vop1(V_MOV, 6, LITERAL),
        SECOND,
        vop1(V_MOV, 7, F_ONE),
        vop2(min, 20, V + 5, 7),
        vop2(min, 21, V + 7, 5),
        vop2(max, 22, V + 5, 6),
        vop2(max, 23, V + 6, 5),
        vop2(max, 24, V + 7, 5),
    ];
    words.extend(vop3(op3("v_min3_f32"), 25, [V + 5, V + 6, V + 7], 0, 0));
    words.push(S_ENDPGM);
    let out = lowered(ShaderKind::Pixel, words);
    let ran = interp::run(&out.module, [1, 1, 1], &|_, _| None).remove(0);
    let one = 1.0f32.to_bits();
    assert_eq!(ran.reg("v20"), one);
    assert_eq!(ran.reg("v21"), one);
    assert_eq!(ran.reg("v22"), SECOND);
    assert_eq!(ran.reg("v23"), FIRST);
    assert_eq!(ran.reg("v24"), one);
    assert_eq!(ran.reg("v25"), one);
}
