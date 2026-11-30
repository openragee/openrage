//! What a GTA VI list's evolved keyframes, colours, labelled behaviours, shader words and sprites
//! become in the Particle workspace.

use super::*;

#[test]
fn a_colours_unnamed_values_are_its_minimum_and_maximum_and_a_last_frame_of_minus_1_is_0() {
    let min = [([0.0; 4], [0.25, 0.5, 0.75, 1.0])];
    let max = [([0.0; 4], [1.0, 0.5, 0.25, 0.5])];
    let kfps = vec![
        value(COLOUR_RGBA_KFPS[0], &min),
        value(COLOUR_RGBA_KFPS[1], &max),
    ];
    let colour = behaviour(Some("ptxu_Colour"), 0x1E0, kfps);
    let Some(PtxBehaviourAny::PtxuColour(c)) = super::super::behaviour(&colour, 1) else {
        panic!("a ptxu_Colour");
    };
    assert_eq!(c.rgba_min_kfp.property_id.get(), KFP_COLOUR[0]);
    assert_eq!(c.rgba_min_kfp.keyframe.entries[0].value.z, 0.75);
    assert_eq!(c.rgba_max_kfp.keyframe.entries[0].value.x, 1.0);

    let mut animated = behaviour(Some("ptxu_AnimateTexture"), 0x78, vec![]);
    animated.fields = BehaviourFields::AnimateTexture {
        keyframe_mode: 1,
        last_frame_id: -1,
        loop_mode: 4,
        flags: [0; 4],
    };
    let Some(PtxBehaviourAny::PtxuAnimateTexture(a)) = super::super::behaviour(&animated, 1) else {
        panic!("a ptxu_AnimateTexture");
    };
    assert_eq!((a.keyframe_mode, a.last_frame_id, a.loop_mode), (1, 0, 4));
}
