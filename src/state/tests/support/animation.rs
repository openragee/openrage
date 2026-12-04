//! A rigged model and a clip over its rig, as the animation preview is given them.

use or_io::codec::anim::{format_type, track};
use or_io::decl::{Keyed, Open};
use or_io::gta5::{
    AtMap, AtMapEntry, AtString, CrAnimDictionary, CrAnimation, CrBoneData, CrClip,
    CrClipAnimation, CrClipAny, CrClipDictionary, CrSkeletonData, Dof, DrawableTarget, EClipType,
    GtaDrawable, Vec4V,
};

pub(crate) const CLIP: u32 = 0x1234;

pub(crate) const OTHER_CLIP: u32 = 0x1235;

const ANIMATION: u32 = 0x1000;

/// The bone tags of [`rigged`], root first.
const TAGS: [u16; 2] = [100, 200];

fn one_entry<T: or_io::decl::Owned>(key: u32, data: T) -> AtMap<T>
where
    or_io::decl::Raw<T>: or_io::decl::Record,
{
    AtMap {
        hash: vec![Some(Box::new(AtMapEntry {
            key,
            data: Some(Box::new(data)),
            ..AtMapEntry::default()
        }))],
        ..AtMap::default()
    }
}

/// A dictionary of two clips, [`CLIP`] and [`OTHER_CLIP`], that rotate the bones of [`TAGS`].
pub(crate) fn a_clip_over_the_rig() -> CrClipDictionary {
    let dofs = TAGS
        .iter()
        .map(|tag| Dof {
            id: *tag,
            r#type: format_type::QUATERNION,
            track: track::BONE_ROTATION,
            ..Dof::default()
        })
        .collect();
    let animation = CrAnimation {
        num_frames: 2,
        frames_per_chunk: 127,
        duration: 1.0,
        dofs,
        ..CrAnimation::default()
    };
    let clip = |name: &str| {
        CrClipAny::CrClipAnimation(CrClipAnimation {
            base: CrClip {
                r#type: Open::new(EClipType::Animation),
                name: AtString::new(name),
                ..CrClip::default()
            },
            animation: Keyed::to(ANIMATION),
            end_time: 1.0,
            rate: 1.0,
            ..CrClipAnimation::default()
        })
    };
    let mut clips = one_entry(CLIP, clip("idle"));
    clips.hash.extend(one_entry(OTHER_CLIP, clip("walk")).hash);
    CrClipDictionary {
        anim_dictionary: Some(Box::new(CrAnimDictionary {
            animations: one_entry(ANIMATION, animation),
            ..CrAnimDictionary::default()
        })),
        clips,
        ..CrClipDictionary::default()
    }
}

/// A drawable of target `T` whose skeleton has a bone for each of [`TAGS`], each a metre above its parent.
// The struct update the lint asks for does not compile: the drawable holds private fields.
#[allow(clippy::field_reassign_with_default)]
pub(crate) fn rigged<T: DrawableTarget>() -> GtaDrawable<T> {
    let bone = |index: usize| CrBoneData {
        rotation: Vec4V {
            w: 1.0,
            ..Vec4V::default()
        },
        translation: Vec4V {
            y: 1.0,
            ..Vec4V::default()
        },
        scale: Vec4V {
            x: 1.0,
            y: 1.0,
            z: 1.0,
            ..Vec4V::default()
        },
        next_index: -1,
        parent_index: index as i16 - 1,
        name: format!("BONE_{index}"),
        index: index as u16,
        bone_id: TAGS[index],
        ..CrBoneData::default()
    };
    let mut drawable = GtaDrawable::<T>::default();
    drawable.base.skeleton = Some(Box::new(CrSkeletonData {
        parent_indices: (0..TAGS.len()).map(|i| i as i16 - 1).collect(),
        bones: (0..TAGS.len()).map(bone).collect(),
        ..CrSkeletonData::default()
    }));
    drawable
}
