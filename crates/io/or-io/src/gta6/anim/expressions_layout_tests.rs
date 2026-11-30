use super::*;
use crate::gta6::anim::ExpressionTracks;
use crate::gta6::hash::name_hash32;

const KEY: u32 = 0x1357_9BDF;
/// The word every group-C track states.
const CONTROL: u32 = 0x8332_88FB;

fn facial() -> u32 {
    name_hash32(b"facialTranslation")
}

fn group(tracks: &[(u32, u32)], slots: &[u16], components: &[u16]) -> ExpressionTracks {
    ExpressionTracks {
        tracks: tracks.to_vec(),
        slots: slots.to_vec(),
        components: components.to_vec(),
    }
}

/// Two facial controls of 1 and 2 components and a control of the unnamed word, read; with
/// `bones`, a bone read and a facial control and a bone written as well.
fn set(bones: bool) -> Expressions {
    let none = || group(&[], &[], &[]);
    let (rotation, translation) = (
        name_hash32(b"boneRotation"),
        name_hash32(b"boneTranslation"),
    );
    let mut set = Expressions {
        key: KEY,
        inputs: group(&[(0xA1, facial()), (0xA2, facial())], &[0, 1, 2], &[1, 2]),
        bones: none(),
        bone_masks: Vec::new(),
        controls: group(&[(0xC1, CONTROL)], &[3], &[5]),
        control_slots: vec![4],
        control_words: vec![0xC0DE],
        facial_outputs: none(),
        outputs: None,
        output_masks: Vec::new(),
    };
    if bones {
        set.bones = group(
            &[(0xB0, rotation), (0xB0, translation)],
            &[5, 6, 7, 8, 9, 10],
            &[0, 3],
        );
        set.bone_masks = vec![7, 0x87];
        set.facial_outputs = group(&[(0xD1, facial())], &[0, 1], &[2]);
        set.outputs = Some(group(
            &[(0xE1, rotation), (0xE1, translation)],
            &[2, 3, 4, 5],
            &[0, 3],
        ));
        set.output_masks = vec![0x87, 0x81];
    }
    set
}

#[test]
fn a_set_laid_out_reads_back_as_it_was_and_lays_out_again_to_the_same_bytes() {
    for bones in [false, true] {
        let set = set(bones);
        let bytes = lay_out_expressions(&set, 0).expect("laid out");
        assert_eq!(read_expressions(&bytes).expect("reads"), set);
        assert_eq!(
            lay_out_expressions(&read_expressions(&bytes).expect("reads"), 0).expect("again"),
            bytes
        );
        assert!(bytes.len().is_multiple_of(16));
        assert!(bytes[0x168..ROOT_LEN].iter().all(|b| *b == 0));
    }
}

#[test]
fn a_track_of_group_d_a_twice_stated_id_and_the_last_facial_control_are_refused() {
    let set = set(true);
    let refused = [
        add_expression_track(&set, ExpressionGroup::FacialOutputs, 0, 0xD2),
        remove_expression_track(&set, ExpressionGroup::FacialOutputs, 0),
        add_expression_track(&set, ExpressionGroup::Inputs, 0, 0xA2),
        add_expression_track(&set, ExpressionGroup::Inputs, 5, 0xA9),
    ];
    for (i, r) in refused.into_iter().enumerate() {
        assert!(matches!(r, Err(AnimError::Unwritten(_))), "edit {i}: {r:?}");
    }
    let alone = remove_expression_track(&set, ExpressionGroup::Inputs, 0).expect("removed");
    let err = remove_expression_track(&alone, ExpressionGroup::Inputs, 0).expect_err("refused");
    assert!(err.to_string().contains("one facial control"), "{err}");
}
