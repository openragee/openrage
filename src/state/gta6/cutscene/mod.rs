//! GTA VI cutscenes for the Cutscenes view: the install's cutscenes listed on a worker, one read on
//! a worker with the clip dictionaries it plays, and what it shows at a time: the shot, the camera
//! and where each cast member stands in the world.
//!
//! ⚠ A scene states no place in the world, so the view gives it one: [`Placement`].

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use glam::{Mat4, Quat, Vec3};
use or_io::container::rpf::{GtaViKeys, NameResolver};
use or_io::gta6::cutscene::sample::{self, ClipSource};
use or_io::gta6::cutscene::{self, Cutscene, Play, SceneFile};
use or_title::gta6_cutscenes::{self as catalogue, Row};

use crate::state::rpf::Rpf9Session;
use crate::state::rpf9_scan::rpf9_table;

pub(crate) mod cast;

/// A worker's answer, there once it is in.
type Slot<T> = Arc<Mutex<Option<T>>>;

fn lock<T>(slot: &Slot<T>) -> MutexGuard<'_, Option<T>> {
    slot.lock().unwrap_or_else(|p| p.into_inner())
}

/// The cutscenes of one install, listed on a worker.
#[derive(Default)]
pub(crate) struct Listing {
    root: Option<PathBuf>,
    slot: Slot<Result<Arc<Vec<Row>>, String>>,
}

impl Listing {
    /// The cutscenes of the install at `root`, listed on a worker the first time it is asked for;
    /// `None` while the worker runs.
    pub(crate) fn of(
        &mut self,
        root: &Path,
        rpf9: &Rpf9Session,
    ) -> Option<Result<Arc<Vec<Row>>, String>> {
        if self.root.as_deref() != Some(root) {
            self.root = Some(root.to_path_buf());
            self.slot = Slot::default();
            let (slot, root, rpf9) = (Arc::clone(&self.slot), root.to_path_buf(), rpf9.clone());
            std::thread::spawn(move || {
                let listed = rpf9_table::keys(&rpf9).map(|keys| {
                    let names = rpf9_table::resolver();
                    Arc::new(catalogue::catalogue(&root, &keys, &names))
                });
                *lock(&slot) = Some(listed);
            });
        }
        lock(&self.slot).clone()
    }
}

/// One cutscene read: its scene, its default play list laid out, and the clips it plays.
pub(crate) struct Played {
    pub(crate) row: Row,
    pub(crate) scene: SceneFile,
    pub(crate) playlist: usize,
    pub(crate) cutscene: Cutscene,
    clips: HashMap<u32, ClipSource>,
    /// Each cast member's model, by its entity id, where the resolver names it.
    pub(crate) models: HashMap<u32, String>,
    /// Why a clip dictionary the cutscene plays was not read.
    pub(crate) missing: Vec<String>,
}

/// The cutscene being read, on a worker.
#[derive(Default)]
pub(crate) struct Loading {
    name: Option<String>,
    slot: Slot<Result<Arc<Played>, String>>,
}

impl Loading {
    /// The cutscene `row` read with what it plays, on a worker the first time it is asked for;
    /// `None` while the worker runs.
    pub(crate) fn of(
        &mut self,
        row: &Row,
        rows: &Arc<Vec<Row>>,
        rpf9: &Rpf9Session,
    ) -> Option<Result<Arc<Played>, String>> {
        if self.name.as_deref() != Some(row.name.as_str()) {
            self.name = Some(row.name.clone());
            self.slot = Slot::default();
            let (slot, row, rows, rpf9) = (
                Arc::clone(&self.slot),
                row.clone(),
                Arc::clone(rows),
                rpf9.clone(),
            );
            std::thread::spawn(move || {
                let read = rpf9_table::keys(&rpf9)
                    .and_then(|keys| load(row, &rows, &keys, &rpf9_table::resolver()))
                    .map(Arc::new);
                *lock(&slot) = Some(read);
            });
        }
        lock(&self.slot).clone()
    }
}

fn read_scene(row: &Row, keys: &GtaViKeys) -> Result<SceneFile, String> {
    let bytes = catalogue::read_scene(row, keys)?;
    cutscene::read(&bytes).map_err(|e| format!("{}: {e}", row.name))
}

fn read_source(
    row: &Row,
    dictionary: u32,
    keys: &GtaViKeys,
    names: &NameResolver,
) -> Result<ClipSource, String> {
    let bodies = catalogue::read_clips(row, dictionary, keys, names)?;
    let read =
        |bytes: &[u8]| or_io::gta6::anim::read(bytes).map_err(|e| format!("{}: {e}", bodies.name));
    Ok(ClipSource {
        dictionary: read(bodies.dictionary.as_slice())?,
        sets: (bodies.sets.iter())
            .map(|b| read(b.as_slice()))
            .collect::<Result<_, _>>()?,
    })
}

fn load(row: Row, rows: &[Row], keys: &GtaViKeys, names: &NameResolver) -> Result<Played, String> {
    let scene = read_scene(&row, keys)?;
    let resolve = |hash: u32| {
        let other = catalogue::sibling(rows, &row, hash)?;
        read_scene(other, keys).ok().map(Arc::new)
    };
    let playlist = scene.default_playlist(Some(row.hash)).unwrap_or(0);
    let laid = cutscene::lay_out(&scene, playlist, &resolve);
    let plays =
        (laid.tracks.iter().map(|t| t.play)).chain(laid.shots.iter().filter_map(|s| s.play));
    let dictionaries: BTreeSet<u32> = plays.map(|p| p.clip.dictionary).collect();
    let (mut clips, mut missing) = (HashMap::new(), Vec::new());
    for dictionary in dictionaries {
        match read_source(&row, dictionary, keys, names) {
            Ok(source) => {
                clips.insert(dictionary, source);
            }
            Err(why) => missing.push(why),
        }
    }
    let models = (scene.entities.iter())
        .filter_map(|e| Some((e.id, names.lookup(e.model?)?.to_owned())))
        .collect();
    Ok(Played {
        row,
        scene,
        playlist,
        cutscene: laid,
        clips,
        models,
        missing,
    })
}

/// Where the view sets the scene down: its origin in the world and its heading in degrees about Z.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Placement {
    pub(crate) origin: Vec3,
    pub(crate) heading: f32,
}

impl Placement {
    /// The scene's space into the world's.
    pub(crate) fn matrix(&self, scene: &SceneFile) -> Mat4 {
        let placed = Mat4::from_rotation_translation(
            Quat::from_rotation_z(self.heading.to_radians()),
            self.origin,
        );
        let stated = scene.origin.map_or(Mat4::IDENTITY, |[a, b, c]| {
            Mat4::from_cols(
                glam::Vec4::new(a[0], a[1], a[2], 0.0),
                glam::Vec4::new(b[0], b[1], b[2], 0.0),
                glam::Vec4::new(c[0], c[1], c[2], 0.0),
                glam::Vec4::W,
            )
        });
        placed * stated
    }
}

/// Where the camera is at a time, in the world: its place, the way it looks and its vertical field
/// of view in degrees where its clip states one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CameraAt {
    pub(crate) position: Vec3,
    pub(crate) forward: Vec3,
    pub(crate) fov: Option<f32>,
}

/// What the cutscene shows at a time.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Frame {
    pub(crate) shot: Option<usize>,
    pub(crate) camera: Option<CameraAt>,
    /// Each cast member a clip places, by entity id: what takes its frame to the world's.
    pub(crate) cast: Vec<(u32, Mat4)>,
}

impl Played {
    /// The animation and the time in it `play` gives at cutscene time `t`.
    fn animation_at(&self, play: &Play, t: f32) -> Option<(&or_io::gta6::anim::Animation, f32)> {
        let source = self.clips.get(&play.clip.dictionary)?;
        let clip = source.clip(play.clip.clip)?;
        source.at(clip, play.clip_time(t, sample::length(clip)))
    }

    /// What the cutscene shows at `t`, set down by `placed`.
    pub(crate) fn frame(&self, t: f32, placed: &Placement) -> Frame {
        let to_world = placed.matrix(&self.scene);
        let shot = self.cutscene.shot_at(t);
        let camera = (shot.and_then(|s| self.cutscene.shots[s].play))
            .and_then(|play| {
                let (animation, at) = self.animation_at(&play, t)?;
                sample::camera(animation, at)
                    .inspect_err(|why| tracing::debug!(%why, "a camera clip does not sample"))
                    .ok()
                    .flatten()
            })
            .map(|pose| {
                let looks = sample::rotate(pose.placed.rotation, [0.0, 1.0, 0.0]);
                CameraAt {
                    position: to_world.transform_point3(Vec3::from(pose.placed.position)),
                    forward: to_world
                        .transform_vector3(Vec3::from(looks))
                        .normalize_or_zero(),
                    fov: pose.fov,
                }
            });
        let cast = (self.scene.entities.iter())
            .filter(|e| e.kind.is_cast())
            .filter_map(|e| {
                let (animation, at) = self.cast_clip(e.id, t)?;
                let placed = sample::mover(animation, at)
                    .inspect_err(|why| tracing::debug!(%why, "a cast clip does not sample"))
                    .ok()
                    .flatten()?;
                Some((e.id, to_world * placed_matrix(&placed)))
            })
            .collect();
        Frame { shot, camera, cast }
    }

    /// The animation cast member `id` plays at cutscene time `t`, and the time in it.
    pub(crate) fn cast_clip(
        &self,
        id: u32,
        t: f32,
    ) -> Option<(&or_io::gta6::anim::Animation, f32)> {
        let track = self.cutscene.track_at(id, t)?;
        self.animation_at(&track.play, t)
    }
}

/// What a mover's place and turn take a cast member's frame to.
fn placed_matrix(placed: &sample::Placed) -> Mat4 {
    Mat4::from_rotation_translation(
        Quat::from_array(placed.rotation),
        Vec3::from(placed.position),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_set_down_a_quarter_turn_round_is_turned_then_moved() {
        let placed = Placement {
            origin: Vec3::new(10.0, 0.0, 2.0),
            heading: 90.0,
        };
        let world = placed.matrix(&SceneFile::default());
        // The scene's +Y, turned a quarter towards −X, from the origin.
        let at = world.transform_point3(Vec3::Y);
        assert!(at.abs_diff_eq(Vec3::new(9.0, 0.0, 2.0), 1e-5), "{at}");
    }

    #[test]
    fn a_cast_member_is_turned_by_its_mover_then_moved_to_it() {
        let half = std::f32::consts::FRAC_PI_4;
        let placed = sample::Placed {
            position: [1.0, 2.0, 3.0],
            rotation: [0.0, 0.0, half.sin(), half.cos()],
        };
        // Its own +Y, a quarter turn about Z, faces −X from where the mover stands.
        let at = placed_matrix(&placed).transform_point3(Vec3::Y);
        assert!(at.abs_diff_eq(Vec3::new(0.0, 2.0, 3.0), 1e-5), "{at}");
    }
}
