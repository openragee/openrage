use std::sync::Arc;

use super::*;
use crate::container::rpf::{Rpf9Form, Rpf9Sections};

const AT: AnimAt = AnimAt {
    set: 0,
    animation: 0,
};
/// `bytes` with a block map of one virtual block at their end, which root 0x08 points at.
fn mapped(mut bytes: Vec<u8>) -> Vec<u8> {
    let map = bytes.len().next_multiple_of(16);
    bytes.resize(map + 24, 0);
    bytes[map + 8] = 1;
    bytes[0x08..0x10].copy_from_slice(&(VIRTUAL + map as u64).to_le_bytes());
    bytes
}

fn opened(bytes: Vec<u8>, form: Rpf9Form) -> AnimResource {
    let mut resource = match form {
        Rpf9Form::StoredRsc8 { .. } => read_stored(&bytes),
        Rpf9Form::BlockMapped => read(&bytes),
    }
    .expect("reads");
    resource.sections = Some(Arc::new(Rpf9Sections {
        form,
        virtual_section: bytes,
        physical: Vec::new(),
    }));
    resource
}

fn section(resource: &AnimResource) -> &[u8] {
    &(resource.sections.as_ref())
        .expect("sections")
        .virtual_section
}

fn again(resource: &AnimResource) -> AnimResource {
    let form = resource.sections.as_ref().expect("sections").form;
    opened(section(resource).to_vec(), form)
}

fn built() -> AnimResource {
    opened(mapped(build(&Spec::default()).bytes), Rpf9Form::BlockMapped)
}

/// DOF `dof` at every frame of `animation`.
fn sampled(animation: &Animation, dof: usize) -> Vec<[f32; 4]> {
    let times = (0..animation.frames).map(|f| animation.internal_frame_to_time(f32::from(f)));
    (animation
        .sample_each(dof, times)
        .expect("samples")
        .into_iter())
    .map(|s| s.components)
    .collect()
}

/// The largest difference of the first `n` components of `a` and `b`, frame by frame.
fn apart(a: &[[f32; 4]], b: &[[f32; 4]], n: usize) -> f32 {
    assert_eq!(a.len(), b.len());
    (a.iter().zip(b))
        .flat_map(|(x, y)| (0..n).map(move |c| (x[c] - y[c]).abs()))
        .fold(0.0, f32::max)
}

fn replacing(frames: u16, tracks: Vec<ReplaceTrack>) -> Replacement {
    Replacement {
        frames,
        tracks,
        add_tracks: false,
        tolerance: REPLACE_TOLERANCE,
    }
}

/// x rising by 0.01 a frame, y held at 2, z falling by 0.02 a frame.
fn ramp(frames: u16) -> Vec<[f32; 4]> {
    (0..frames)
        .map(|f| [f32::from(f) * 0.01, 2.0, f32::from(f) * -0.02, 0.0])
        .collect()
}

#[test]
fn an_animation_replaced_by_itself_decodes_as_read_and_keeps_its_signatures() {
    let resource = built();
    let animation = the_animation(&resource);
    let tracks = tracks_of(animation, &frame_times(animation, animation.frames)).expect("tracks");
    let with = replacing(animation.frames, tracks);
    let (replaced, done) = replace_animation(&resource, AT, &with).expect("replaces");
    assert!(replaced.edited);
    assert_eq!(done.replaced, vec![0, 1, 2]);
    assert!(done.kept.is_empty() && done.added.is_empty());
    assert_eq!(done.windows, 0);
    let before = clip_signatures(section(&resource)).expect("signed");
    for r in [&replaced, &again(&replaced)] {
        let now = the_animation(r);
        assert_eq!(now.dofs, animation.dofs);
        assert_eq!(now.signature, animation.signature);
        assert_eq!(
            (now.frames, now.duration),
            (animation.frames, animation.duration)
        );
        for (d, n) in [(0, 1), (1, 3), (2, 1)] {
            let off = apart(&sampled(now, d), &sampled(animation, d), n);
            assert!(off <= 1.5 * REPLACE_TOLERANCE, "DOF {d} is {off} off");
        }
        assert_eq!(clip_signatures(section(r)).expect("signed"), before);
    }
    // The constants come back as constants, the delta channel as quantised steps.
    let block = &the_animation(&replaced).blocks[0];
    assert_eq!(block.sections[1], 1);
    assert_eq!(block.sections[2], 1);
    assert_eq!(block.sections[4], 1);
    assert_eq!(block.sections[10], 0);
    assert_eq!((done.constant, done.quantised, done.raw), (2, 1, 0));
}

#[test]
fn a_rotation_whose_w_changes_side_is_written_as_four_components_and_a_normalise() {
    let resource = built();
    let frames = the_animation(&resource).frames;
    let turn: Vec<[f32; 4]> = (0..frames)
        .map(|f| {
            let half = f32::from(f) * 0.05;
            [half.sin(), 0.0, 0.0, half.cos()]
        })
        .collect();
    assert!(turn[0][3] > 0.0 && turn[usize::from(frames) - 1][3] < 0.0);
    let mut with = replacing(
        frames,
        vec![ReplaceTrack {
            id: hash("SKEL_Spine0"),
            track: hash("boneRotation"),
            values: turn.clone(),
        }],
    );
    with.add_tracks = true;
    let (grown, done) = replace_animation(&resource, AT, &with).expect("replaces");
    let now = the_animation(&grown);
    let d = done.added[0];
    assert!(apart(&sampled(now, d), &turn, 4) <= 1.5 * REPLACE_TOLERANCE);
    assert_eq!(now.blocks[0].sections[8], 1);
    assert_eq!(now.blocks[0].sections[7], 0);
}

#[test]
fn each_replacement_the_rules_do_not_cover_is_refused_by_name() {
    let resource = built();
    let animation = the_animation(&resource);
    let frames = animation.frames;
    let dof = animation.dofs[1];
    let track = |values: Vec<[f32; 4]>| ReplaceTrack {
        id: dof.id,
        track: dof.track,
        values,
    };
    let generic = ReplaceTrack {
        id: 7,
        track: hash("genericControl"),
        values: vec![[0.0; 4]; usize::from(frames)],
    };
    let mut nan = ramp(frames);
    nan[3][0] = f32::NAN;
    let mut added = replacing(frames, vec![generic]);
    added.add_tracks = true;
    let mut loose = replacing(frames, vec![track(ramp(frames))]);
    loose.tolerance = 0.0;
    for (with, want) in [
        (
            replacing(frames, vec![track(ramp(frames - 1))]),
            "value(s) for",
        ),
        (replacing(frames, vec![track(nan)]), "not finite"),
        (
            replacing(frames, vec![track(ramp(frames)), track(ramp(frames))]),
            "two tracks",
        ),
        (added, "added by no rule"),
        (loose, "a tolerance"),
        (replacing(0, Vec::new()), "at least one frame"),
    ] {
        let refused = replace_animation(&resource, AT, &with)
            .expect_err("refused")
            .to_string();
        assert!(refused.contains(want), "{want}: {refused}");
    }
    let nowhere = AnimAt {
        set: 0,
        animation: 1,
    };
    let refused = replace_animation(&resource, nowhere, &replacing(frames, Vec::new()))
        .expect_err("refused")
        .to_string();
    assert!(refused.contains("no animation"), "{refused}");
}
