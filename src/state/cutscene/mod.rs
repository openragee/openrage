//! Playing a GTA V cutscene opened as a `.cut`: its clips and its cast's models read on a worker,
//! then each frame the cast posed by its clips at the playhead and the cutscene camera placed.
//!
//! The scene is drawn relative to the cutscene's own origin (`vOffset`), so its grid stands under
//! it and its positions keep their precision far from the world's origin.

mod load;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use glam::{Mat4, Quat, Vec3};
use or_anim::cutscene::{camera_at, mover_at, play::section_animation, Cutscene, Frame};
use or_anim::{ClipPlayer, SkinnedMesh};
use or_io::gta5::CrClipDictionary;
use or_renderer::{MeshVertex, OrbitCamera};
use or_transport::Transport;

use super::panel_state::PanelState;
use super::{AppState, DocPayload, DocumentId};
use crate::render::dressed::{Diffuse, DressedScene, Geometry, ScenePart};

pub(crate) use load::Loaded;

/// One mesh of a cast member, at rest in its model's own space.
pub struct CastPart {
    pub geometry: Arc<Vec<Geometry>>,
    pub skin: Option<Arc<SkinnedMesh>>,
    pub diffuse: Option<Arc<Diffuse>>,
}

/// The model a cast member stands for: its skeleton where it has one, and its meshes.
pub struct CastModel {
    pub skeleton: Option<or_anim::Skeleton>,
    pub parts: Vec<CastPart>,
    /// The file the meshes were read from, as the cast list names it.
    pub file: String,
}

/// How far the reading of a cutscene's files is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reading {
    /// What the worker is doing.
    Busy(String),
    Done,
}

/// A cutscene being played.
pub struct Session {
    pub document: DocumentId,
    pub cut: Arc<Cutscene>,
    pub transport: Transport,
    /// Whether the view is seen through the cutscene's own camera, else a free camera.
    pub cutscene_camera: bool,
    /// The cast members the person hid.
    pub hidden: BTreeSet<i32>,
    /// Each section's clip dictionary, none where it was not found.
    pub sections: Vec<Option<Arc<CrClipDictionary>>>,
    pub cast: BTreeMap<i32, Arc<CastModel>>,
    /// Why a cast member has no model.
    pub missing: BTreeMap<i32, String>,
    pub reading: Reading,
    /// What went wrong reading, the cutscene playing as far as it can without it.
    pub notes: Vec<String>,
    receiver: Option<Mutex<Receiver<Loaded>>>,
    pub scene: Option<DressedScene>,
    /// The cast member and its part each part of `scene` is, by the same index.
    owners: Vec<(i32, usize)>,
    /// Each part of `scene` placed and posed at the playhead, by the same index.
    pub posed: Vec<Vec<MeshVertex>>,
    /// Counts each change of `posed`, which the view writes again when it moves.
    pub pose_revision: u64,
    posed_for: Option<(u64, u32, u64)>,
    players: HashMap<(i32, usize), ClipPlayer>,
    pub frame: Frame,
    /// The cutscene camera at the playhead, none where its clip did not read.
    pub camera: Option<OrbitCamera>,
}

/// The cutscene being played, kept with the panels' state.
#[derive(Default)]
pub struct CutscenePlayback {
    pub session: Option<Session>,
}

impl PanelState for CutscenePlayback {
    const KEY: &'static str = "cutscene_playback";
}

/// Whether `payload` is a decoded `.cut`.
pub fn is_cutscene(payload: &DocPayload) -> bool {
    let DocPayload::Meta(meta) = payload else {
        return false;
    };
    (meta.parsed.as_ref()).is_some_and(|parsed| Cutscene::is_root(&parsed.instance))
}

/// Names each scene the view uploads: a high tag keeps them apart from the dressed ped's.
fn scene_key() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    (0xC0_u64 << 56) | NEXT.fetch_add(1, Ordering::Relaxed)
}

impl AppState {
    /// The cutscene being played, if any.
    pub fn cutscene(&self) -> Option<&Session> {
        self.panels.get::<CutscenePlayback>()?.session.as_ref()
    }

    pub fn cutscene_mut(&mut self) -> Option<&mut Session> {
        self.panels
            .get_or_default_mut::<CutscenePlayback>()
            .session
            .as_mut()
    }

    /// Play the cutscene document `document` states, its clips and models read from the active install on a worker.
    pub fn play_cutscene(&mut self, document: DocumentId) -> Result<(), String> {
        let doc = self
            .document(document)
            .ok_or_else(|| tr!("the document is no longer open").to_string())?;
        let DocPayload::Meta(meta) = &doc.payload else {
            return Err(tr!("this document is not a cutscene").to_string());
        };
        let parsed = (meta.parsed.as_ref())
            .ok_or_else(|| tr!("this document is not a cutscene").to_string())?;
        let cut = Cutscene::from_meta(&parsed.instance).map_err(|e| e.to_string())?;
        let name = std::path::Path::new(&doc.name)
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().to_ascii_lowercase());
        let beside = doc
            .path
            .as_ref()
            .filter(|p| p.is_file())
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf));
        let cut = Arc::new(cut);
        let job = load::Job {
            name,
            cut: Arc::clone(&cut),
            beside,
            root: self.prefs.active_game_root().cloned(),
            crypto: self.keys.provider(),
            mount: self.prefs.mount_options(),
        };
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || load::run(job, &sender));

        let mut transport = Transport::with_duration(cut.duration);
        transport.frame_rate = Some(or_anim::cutscene::FPS);
        transport.set_looping(false);
        let frame = cut.frame(0.0);
        let session = Session {
            document,
            transport,
            cutscene_camera: cut.camera().is_some(),
            hidden: BTreeSet::new(),
            sections: vec![None; cut.sections().len()],
            cast: BTreeMap::new(),
            missing: BTreeMap::new(),
            reading: Reading::Busy(tr!("Starting…").to_string()),
            notes: Vec::new(),
            receiver: Some(Mutex::new(receiver)),
            scene: None,
            owners: Vec::new(),
            posed: Vec::new(),
            pose_revision: 0,
            posed_for: None,
            players: HashMap::new(),
            frame,
            camera: None,
            cut,
        };
        self.panels.get_or_default_mut::<CutscenePlayback>().session = Some(session);
        // A free camera starts over the scene's origin, where its cast stands.
        let mut camera = OrbitCamera::default();
        camera.frame_sphere(Vec3::new(0.0, 0.0, 1.0), 3.0);
        self.set_document_camera(document, camera);
        Ok(())
    }

    /// Stop playing the cutscene.
    pub fn stop_cutscene(&mut self) {
        self.panels.get_or_default_mut::<CutscenePlayback>().session = None;
    }

    /// Take what the worker read, move the playhead by `dt` seconds, and pose the cast and place the camera there.
    pub fn step_cutscene(&mut self, dt: f32) {
        let open: Vec<DocumentId> = self.documents.iter().map(|d| d.id).collect();
        let playback = self.panels.get_or_default_mut::<CutscenePlayback>();
        if (playback.session.as_ref()).is_some_and(|s| !open.contains(&s.document)) {
            playback.session = None;
        }
        let Some(session) = playback.session.as_mut() else {
            return;
        };
        session.take_loaded();
        let _ = session.transport.take_seek();
        session.transport.tick(dt);
        session.frame = session.cut.frame(session.transport.time);
        session.pose();
        session.camera = session.camera_now();
    }
}

impl Session {
    fn take_loaded(&mut self) {
        let mut rebuilt = false;
        loop {
            // Err(true) is a worker that went away, Err(false) one with nothing new.
            let polled = match &self.receiver {
                Some(receiver) => match receiver.lock() {
                    Ok(receiver) => receiver
                        .try_recv()
                        .map_err(|e| e == TryRecvError::Disconnected),
                    Err(_) => Err(true),
                },
                None => Err(false),
            };
            let next = match polled {
                Ok(loaded) => loaded,
                Err(false) => break,
                Err(true) => {
                    self.receiver = None;
                    if self.reading != Reading::Done {
                        self.notes
                            .push(tr!("the reading of the cutscene's files stopped").to_string());
                        self.reading = Reading::Done;
                    }
                    break;
                }
            };
            match next {
                Loaded::Busy(what) => self.reading = Reading::Busy(what),
                Loaded::Note(note) => self.notes.push(note),
                Loaded::Section(at, dictionary) => {
                    if let Some(slot) = self.sections.get_mut(at) {
                        *slot = Some(Arc::new(dictionary));
                    }
                    self.players.retain(|(_, section), _| *section != at);
                    self.posed_for = None;
                }
                Loaded::Member(id, Ok(model)) => {
                    self.cast.insert(id, Arc::new(model));
                    rebuilt = true;
                }
                Loaded::Member(id, Err(why)) => {
                    self.missing.insert(id, why);
                }
                Loaded::Done => {
                    self.reading = Reading::Done;
                    self.receiver = None;
                    break;
                }
            }
        }
        if rebuilt {
            self.build_scene();
        }
    }

    /// The scene of every cast member read so far, each mesh one part, at rest.
    fn build_scene(&mut self) {
        let mut parts = Vec::new();
        self.owners.clear();
        for (id, model) in &self.cast {
            for (at, part) in model.parts.iter().enumerate() {
                parts.push(ScenePart {
                    geometry: Arc::clone(&part.geometry),
                    diffuse: part.diffuse.clone(),
                    tint: [1.0; 3],
                    lift: 0.0,
                    garment: None,
                });
                self.owners.push((*id, at));
            }
        }
        self.posed = parts
            .iter()
            .map(|p| {
                p.geometry
                    .first()
                    .map_or_else(Vec::new, |g| g.vertices.clone())
            })
            .collect();
        self.scene = Some(DressedScene::new(scene_key(), parts));
        self.players.retain(|(id, _), _| self.cast.contains_key(id));
        self.posed_for = None;
    }

    /// Where cast member `id` stands at the playhead and the skin of its pose; none where it has no clip in the section.
    fn placement(&mut self, id: i32) -> Option<(Mat4, Option<Vec<Mat4>>)> {
        let frame = &self.frame;
        let base = self.cut.object(id)?.anim_base?;
        let dictionary = self.sections.get(frame.section)?.as_ref()?;
        let (animation, time) =
            section_animation(dictionary, base, frame.section, frame.section_time)?;
        let (translation, rotation) =
            mover_at(animation, time).unwrap_or((Vec3::ZERO, Quat::IDENTITY));
        let (scene_t, scene_r) = self.cut.scene_transform(frame.concat);
        let world = Mat4::from_rotation_translation(scene_r, scene_t)
            * Mat4::from_rotation_translation(rotation, translation);
        let model = self.cast.get(&id)?;
        let skin = model.skeleton.as_ref().and_then(|skeleton| {
            let key = or_anim::cutscene::clip_key(base, frame.section);
            let player = match self.players.entry((id, frame.section)) {
                std::collections::hash_map::Entry::Occupied(held) => held.into_mut(),
                std::collections::hash_map::Entry::Vacant(slot) => {
                    let clip = or_anim::clip::clip(dictionary, key)?;
                    slot.insert(ClipPlayer::bind(skeleton, dictionary, clip))
                }
            };
            Some(
                player
                    .evaluate(skeleton, frame.section_time)
                    .skin_matrices(skeleton),
            )
        });
        Some((world, skin))
    }

    /// Place and pose every part at the playhead, unless they stand there already.
    fn pose(&mut self) {
        let Some(scene_key) = self.scene.as_ref().map(|s| s.key) else {
            return;
        };
        let hidden = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            self.hidden.hash(&mut hasher);
            self.frame.loaded.hash(&mut hasher);
            self.frame.hidden.hash(&mut hasher);
            hasher.finish()
        };
        let key = (scene_key, self.frame.time.to_bits(), hidden);
        if self.posed_for == Some(key) {
            return;
        }
        self.posed_for = Some(key);
        let members: Vec<i32> = self.cast.keys().copied().collect();
        let mut placed = HashMap::new();
        for id in members {
            let shown = self.frame.shows(id) && !self.hidden.contains(&id);
            placed.insert(id, if shown { self.placement(id) } else { None });
        }
        let (mut positions, mut normals) = (Vec::new(), Vec::new());
        for (index, (id, at)) in self.owners.iter().enumerate() {
            let (Some(model), Some(out)) = (self.cast.get(id), self.posed.get_mut(index)) else {
                continue;
            };
            let Some(part) = model.parts.get(*at) else {
                continue;
            };
            let Some(rest) = part.geometry.first() else {
                continue;
            };
            out.clear();
            let Some((world, skin)) = placed.get(id).and_then(Option::as_ref) else {
                // Folded onto one point, which draws nothing.
                out.extend(rest.vertices.iter().map(|v| MeshVertex {
                    position: [0.0; 3],
                    ..*v
                }));
                continue;
            };
            let skinned = match (&part.skin, skin) {
                (Some(skinning), Some(skin)) if !skinning.influences.is_empty() => {
                    skinning.skin_into(skin, &mut positions, &mut normals);
                    true
                }
                _ => false,
            };
            out.extend(rest.vertices.iter().enumerate().map(|(i, v)| {
                let (position, normal) = match skinned {
                    true => (
                        positions.get(i).copied().unwrap_or(v.position),
                        normals.get(i).copied().unwrap_or(v.normal),
                    ),
                    false => (v.position, v.normal),
                };
                MeshVertex {
                    position: world.transform_point3(position.into()).into(),
                    normal: world
                        .transform_vector3(normal.into())
                        .normalize_or_zero()
                        .into(),
                    ..*v
                }
            }));
        }
        self.pose_revision = self.pose_revision.wrapping_add(1);
    }

    /// The cutscene camera at the playhead, as the viewport's camera stands for it.
    ///
    /// ⚠ The viewport's camera has no roll, so a rolled shot is drawn level.
    fn camera_now(&self) -> Option<OrbitCamera> {
        let frame = &self.frame;
        let base = self.cut.camera()?.anim_base?;
        let dictionary = self.sections.get(frame.section)?.as_ref()?;
        let (animation, time) =
            section_animation(dictionary, base, frame.section, frame.section_time)?;
        let sample = camera_at(animation, time)?;
        let (scene_t, scene_r) = self.cut.scene_transform(frame.concat);
        let eye = scene_r * sample.position + scene_t;
        let forward = (scene_r * sample.forward()).normalize_or(Vec3::Y);
        Some(camera_looking(eye, forward, sample.fov_degrees))
    }
}

/// The orbit camera that stands at `eye` and looks along `forward` through a vertical field of `fov` degrees.
fn camera_looking(eye: Vec3, forward: Vec3, fov: Option<f32>) -> OrbitCamera {
    const DISTANCE: f32 = 5.0;
    let back = -forward;
    let mut camera = OrbitCamera {
        target: eye + forward * DISTANCE,
        yaw: back.y.atan2(back.x),
        pitch: back.z.clamp(-1.0, 1.0).asin(),
        distance: DISTANCE,
        ..OrbitCamera::default()
    };
    if let Some(fov) = fov {
        camera.fov_y = fov.clamp(1.0, 170.0).to_radians();
    }
    camera
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_orbit_camera_stands_where_the_cutscene_camera_does_and_looks_its_way() {
        let eye = Vec3::new(2.0, -3.0, 1.5);
        let forward = Vec3::new(1.0, 1.0, -0.5).normalize();
        let camera = camera_looking(eye, forward, Some(40.0));
        assert!((camera.eye() - eye).length() < 1e-4, "{:?}", camera.eye());
        let looks = (camera.target - camera.eye()).normalize();
        assert!((looks - forward).length() < 1e-4, "{looks:?}");
        assert!((camera.fov_y - 40f32.to_radians()).abs() < 1e-6);
    }
}
