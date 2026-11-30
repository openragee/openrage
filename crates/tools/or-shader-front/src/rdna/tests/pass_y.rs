//! A depth held to one side of the rasterizer's, and a count of lanes summed as 64-bit floats.

use super::*;

/// A signature of elements that hold these system values.
fn signature(system_values: &[u32]) -> Vec<u8> {
    let mut bytes = vec![0u8; 8 + ELEMENT * system_values.len()];
    bytes[..4].copy_from_slice(&(system_values.len() as u32).to_le_bytes());
    bytes[4..8].copy_from_slice(&8u32.to_le_bytes());
    for (element, value) in system_values.iter().enumerate() {
        let at = 8 + ELEMENT * element + ELEMENT_SYSTEM_VALUE;
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes
}

#[test]
fn a_depth_held_to_one_side_hands_the_program_the_position_s_depth() {
    // A target and a depth are no reason; a depth that may only grow, or only shrink, is.
    assert!(!one_sided_depth(&signature(&[64, 65])));
    assert!(one_sided_depth(&signature(&[64, 67])));
    assert!(one_sided_depth(&signature(&[68])));
    assert!(!one_sided_depth(&[]));
    // v4 = the register after the position's x and y: the depth where the program is handed
    // it, and nothing the model knows where it is not.
    let target = exp(0, [4, 4, 4, 4]);
    let words = vec![vop2(V_ADD_F32, 4, V + 4, 4), target[0], target[1], S_ENDPGM];
    let handed = |position_read| Program {
        position_read,
        front_face: false,
        ..program(ShaderKind::Pixel, words.clone())
    };
    let out = translate(&handed(0b0111)).unwrap();
    validate(&out.module);
    let refused = translate(&handed(0b0011)).unwrap_err();
    assert!(
        matches!(&refused, RdnaError::NotTranslated(why) if why.name() == "live-in v"),
        "{refused}"
    );
}
