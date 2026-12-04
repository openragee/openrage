//! What a cutscene shows at a time: which objects are in, the section and its clip time, the
//! camera cut, and the camera and mover tracks of an object's clip.

use std::collections::BTreeSet;

use glam::{Quat, Vec3};
use or_io::codec::anim::{decode_dof, track};
use or_io::gta5::{CrAnimation, CrClipDictionary};

use super::{event, Cutscene, EventArgs};
use crate::clip::Played;

/// The camera tracks (`kTrackCamera*`) a cutscene camera's clip holds.
const CAMERA_TRANSLATION: u8 = 7;
const CAMERA_ROTATION: u8 = 8;
const CAMERA_FIELD_OF_VIEW: u8 = 27;

/// What a cutscene shows at one time.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub time: f32,
    /// The section whose clips play, and the time into them.
    pub section: usize,
    pub section_time: f32,
    /// The concatenated scene the time is in.
    pub concat: usize,
    pub loaded: BTreeSet<i32>,
    pub hidden: BTreeSet<i32>,
    /// The camera cut in force, by its place among [`Cutscene::camera_cuts`].
    pub camera_cut: Option<usize>,
}

impl Frame {
    /// Whether object `id` is loaded and not hidden.
    pub fn shows(&self, id: i32) -> bool {
        self.loaded.contains(&id) && !self.hidden.contains(&id)
    }
}

impl Cutscene {
    /// The section `time` falls in, and when that section starts.
    pub fn section_at(&self, time: f32) -> (usize, f32) {
        let starts = self.sections();
        let at = starts.iter().rposition(|start| *start <= time).unwrap_or(0);
        (at, starts.get(at).copied().unwrap_or(0.0))
    }

    /// What is shown at `time`, every event up to it played in order.
    ///
    /// ⚠ The time is held short of the end, where the unload events fire, so the last frame still shows the cast.
    pub fn frame(&self, time: f32) -> Frame {
        let time = time.clamp(0.0, (self.duration - 1e-3).max(0.0));
        let (section, start) = self.section_at(time);
        let concat = self
            .concat
            .iter()
            .rposition(|c| c.start <= time)
            .unwrap_or(0);
        let ids = |args: &EventArgs| -> Vec<i32> {
            match args {
                EventArgs::ObjectIds(ids) => ids.clone(),
                EventArgs::ObjectId(id) => vec![*id],
                _ => Vec::new(),
            }
        };
        let mut loaded = BTreeSet::new();
        if !self.events.iter().any(|e| e.id == event::LOAD_MODELS) {
            loaded.extend(self.objects.iter().map(|o| o.id));
        }
        let mut hidden = BTreeSet::new();
        let mut cut = None;
        let mut cuts = 0usize;
        for e in self.events.iter().take_while(|e| e.time <= time) {
            match e.id {
                event::LOAD_MODELS => loaded.extend(ids(&e.args)),
                event::UNLOAD_MODELS => ids(&e.args).iter().for_each(|id| {
                    loaded.remove(id);
                }),
                event::HIDE_OBJECTS => hidden.extend(ids(&e.args)),
                event::SHOW_OBJECTS => ids(&e.args).iter().for_each(|id| {
                    hidden.remove(id);
                }),
                event::CAMERA_CUT => {
                    cut = Some(cuts);
                    cuts += 1;
                }
                _ => {}
            }
        }
        Frame {
            time,
            section,
            section_time: time - start,
            concat,
            loaded,
            hidden,
            camera_cut: cut,
        }
    }
}

/// The key of the clip of the object whose `AnimStreamingBase` is `base`, in section `section`'s dictionary: the base continued by `-<section>`.
pub fn clip_key(base: u32, section: usize) -> u32 {
    let suffix = format!("-{section}");
    or_io::finalize_hash(or_io::partial_string_hash(suffix.as_bytes(), base))
}

/// The time into `played`'s animation that `clip_time` into its clip is.
pub fn played_time(played: &Played<'_>, clip_time: f32) -> f32 {
    let rate = if played.rate.is_finite() && played.rate != 0.0 {
        played.rate
    } else {
        1.0
    };
    let end = if played.end_time > played.start_time {
        played.end_time
    } else {
        played.animation.duration
    };
    (played.start_time + clip_time * rate).clamp(played.start_time.min(end), end)
}

/// The animation the object whose `AnimStreamingBase` is `base` plays in section `section`, and the time into it at `section_time`.
pub fn section_animation(
    dictionary: &CrClipDictionary,
    base: u32,
    section: usize,
    section_time: f32,
) -> Option<(&CrAnimation, f32)> {
    let clip = crate::clip::clip(dictionary, clip_key(base, section))?;
    let played = crate::clip::played(dictionary, clip).into_iter().next()?;
    Some((played.animation, played_time(&played, section_time)))
}

/// The first value of a DOF on track `track` of `animation` at `time`.
fn sample(animation: &CrAnimation, wanted: u8, time: f32) -> Option<[f32; 4]> {
    let at = animation.dofs.iter().position(|d| d.track == wanted)?;
    decode_dof(animation, at, time)
        .ok()
        .flatten()
        .map(|s| s.components)
}

fn quat(c: [f32; 4]) -> Quat {
    let q = Quat::from_xyzw(c[0], c[1], c[2], c[3]);
    if q.length_squared() > 1e-12 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

/// Where the mover of `animation` stands at `time`, relative to the scene; none where it has no mover track.
pub fn mover_at(animation: &CrAnimation, time: f32) -> Option<(Vec3, Quat)> {
    let translation = sample(animation, track::MOVER_TRANSLATION, time);
    let rotation = sample(animation, track::MOVER_ROTATION, time);
    if translation.is_none() && rotation.is_none() {
        return None;
    }
    let t = translation.map_or(Vec3::ZERO, |c| Vec3::new(c[0], c[1], c[2]));
    Some((t, rotation.map_or(Quat::IDENTITY, quat)))
}

/// A cutscene camera at one time, relative to the scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraSample {
    pub position: Vec3,
    /// Takes the camera's frame to the scene's: its Y is where it looks and its Z is up, as the game's camera frame has them.
    pub rotation: Quat,
    /// The vertical field of view, in degrees; none where the clip has no track of it.
    pub fov_degrees: Option<f32>,
}

impl CameraSample {
    pub fn forward(&self) -> Vec3 {
        self.rotation * Vec3::Y
    }

    pub fn up(&self) -> Vec3 {
        self.rotation * Vec3::Z
    }
}

/// The camera a camera clip's `animation` holds at `time`; none where it has no camera translation.
pub fn camera_at(animation: &CrAnimation, time: f32) -> Option<CameraSample> {
    let position = sample(animation, CAMERA_TRANSLATION, time)?;
    Some(CameraSample {
        position: Vec3::new(position[0], position[1], position[2]),
        rotation: sample(animation, CAMERA_ROTATION, time).map_or(Quat::IDENTITY, quat),
        fov_degrees: sample(animation, CAMERA_FIELD_OF_VIEW, time)
            .map(|c| c[0])
            .filter(|fov| *fov > 0.0),
    })
}

#[cfg(test)]
mod tests {
    use super::super::{flag, CutEvent, CutObject, ObjectKind};
    use super::*;

    fn object(id: i32, kind: ObjectKind) -> CutObject {
        CutObject {
            id,
            kind,
            name: String::new(),
            name_hash: 0,
            model: None,
            anim_base: None,
        }
    }

    fn at(time: f32, id: i32, args: EventArgs) -> CutEvent {
        CutEvent {
            time,
            id,
            object: 0,
            args,
        }
    }

    fn cut() -> Cutscene {
        let cut_named = |name: &str| EventArgs::CameraCut {
            name: name.to_string(),
            name_hash: 0,
        };
        Cutscene {
            duration: 20.0,
            flags: flag::IS_SECTIONED | flag::SECTION_BY_CAMERA_CUTS,
            range_start: 0,
            range_end: 600,
            camera_cut_list: vec![8.0, 16.0, 25.0],
            objects: vec![
                object(3, ObjectKind::Camera),
                object(4, ObjectKind::Ped),
                object(5, ObjectKind::Vehicle),
            ],
            events: vec![
                at(0.0, event::LOAD_MODELS, EventArgs::ObjectIds(vec![4, 5])),
                at(0.0, event::CAMERA_CUT, cut_named("first")),
                at(6.0, event::HIDE_OBJECTS, EventArgs::ObjectIds(vec![5])),
                at(9.0, event::CAMERA_CUT, cut_named("second")),
                at(11.0, event::SHOW_OBJECTS, EventArgs::ObjectIds(vec![5])),
                at(14.0, event::UNLOAD_MODELS, EventArgs::ObjectIds(vec![4])),
                at(20.0, event::UNLOAD_MODELS, EventArgs::ObjectIds(vec![5])),
            ],
            ..Cutscene::default()
        }
    }

    #[test]
    fn the_timeline_loads_hides_and_cuts_as_its_events_say() {
        let cut = cut();
        // A cut past the end of the range starts no section.
        assert_eq!(cut.sections(), vec![0.0, 8.0, 16.0]);

        let start = cut.frame(0.0);
        assert!(start.shows(4) && start.shows(5));
        assert_eq!((start.section, start.camera_cut), (0, Some(0)));

        let hidden = cut.frame(7.0);
        assert!(hidden.shows(4) && !hidden.shows(5));
        assert_eq!(hidden.section, 0);

        let second = cut.frame(10.0);
        assert_eq!((second.section, second.camera_cut), (1, Some(1)));
        assert!((second.section_time - 2.0).abs() < 1e-5);
        assert!(!second.shows(5), "still hidden until 11 s");

        let late = cut.frame(17.0);
        assert!(!late.shows(4) && late.shows(5));
        assert_eq!(late.section, 2);

        // The unload at the very end leaves the last frame showing what it showed.
        assert!(cut.frame(20.0).shows(5));
        assert_eq!(
            cut.camera_cuts()
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            ["first", "second"]
        );
    }

    #[test]
    fn a_clip_key_continues_the_partial_hash_of_the_objects_name() {
        let base = or_io::partial_string_hash(b"exportcamera", 0);
        assert_eq!(clip_key(base, 0), or_io::string_hash(b"exportcamera-0"));
        assert_eq!(clip_key(base, 3), or_io::string_hash(b"exportcamera-3"));
    }
}
