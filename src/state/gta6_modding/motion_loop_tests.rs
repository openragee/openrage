use or_io::gta6::anim::{Motion, RootKind};

use super::*;

/// A motion dictionary of one motion for each `(looped, clip keys)`.
fn motions(of: &[(bool, &[u64])]) -> AnimResource {
    AnimResource {
        root: RootKind::MotionDictionary,
        root_word: 0,
        name: "ml_motions".into(),
        key: 0,
        block_map: None,
        word_at_60: 0,
        word_at_98: None,
        sets: Vec::new(),
        external_sets: Vec::new(),
        animation_keys: Vec::new(),
        clips: Vec::new(),
        motions: (of.iter())
            .map(|&(looped, keys)| Motion {
                name: "ml_motion".into(),
                key: 0,
                kind: 1,
                looped,
                clips: keys.to_vec(),
                time_warps: Vec::new(),
                weight_lists: Vec::new(),
                parameters: Vec::new(),
                parameter_items: Vec::new(),
                groups: Vec::new(),
                parameter_objects: Vec::new(),
                properties: Vec::new(),
            })
            .collect(),
        matchers: Vec::new(),
        dictionaries: Vec::new(),
        end_region: None,
        sections: None,
        edited: false,
    }
}

#[test]
fn a_clip_takes_the_loop_its_motions_state_only_where_they_agree() {
    let a = motions(&[(true, &[1, 2]), (false, &[3])]);
    let b = motions(&[(true, &[2]), (true, &[3])]);
    assert_eq!(stated_loop([&a], 1), Some(true));
    assert_eq!(stated_loop([&a], 3), Some(false));
    assert_eq!(stated_loop([&a, &b], 2), Some(true));
    assert_eq!(stated_loop([&a, &b], 3), None, "two motions disagree");
    assert_eq!(stated_loop([&a, &b], 4), None, "no motion names it");
}
