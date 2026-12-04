//! The models a cutscene's cast is drawn by, each read on a worker: a character put together from
//! the kit its model names, a prop's or a vehicle's drawable found in the World index; and each
//! character posed by its clip at a time.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use glam::Mat4;
use or_anim::gta6::Binding;
use or_io::container::rpf::{read_rpf9_body, Rpf9BodyKind, Rpf9ZlibRun};
use or_io::gta6::anim::Animation;
use or_io::gta6::cutscene::{EntityKind, SceneEntity};
use or_io::gta6::headerless::{self, Entry, Resource, Skeleton};
use or_world_gta6::index::{ArchetypeRow, WorldIndex};

use super::{Frame, Played};
use crate::render::gta6_drawable::{meshes_at, skinned_parts};
use crate::render::meshes::MeshUpload;
use crate::state::gta6::characters::{assemble_character, read_parts, Loaded};
use crate::state::gta6::session::Gta6Session;
use crate::state::gta6_resource::drawable_of;

/// The most bytes a model's body is read to.
const MOST_BODY: u64 = 256 << 20;

/// Numbers each body read, so that the device tells one from the next.
static BODIES: AtomicU64 = AtomicU64::new(1);

/// A cast member's model read: its meshes, and where it is a character the skeleton its clip
/// poses them by.
pub(crate) struct Body {
    key: u64,
    meshes: Vec<MeshUpload>,
    rig: Option<(Skeleton, or_anim::Skeleton)>,
    /// Each animation posed so far bound to the rig once, by its key.
    bound: Vec<(u32, Binding)>,
    /// The animation and the time last posed.
    posed: Option<(u32, f32)>,
    /// Counted up whenever the meshes' vertices move.
    revision: u64,
}

impl Body {
    fn new(meshes: Vec<MeshUpload>, rig: Option<Skeleton>) -> Self {
        Self {
            key: BODIES.fetch_add(1, Ordering::Relaxed),
            meshes,
            rig: rig.map(|skeleton| {
                let rig = or_anim::gta6::skeleton(&skeleton);
                (skeleton, rig)
            }),
            bound: Vec::new(),
            posed: None,
            revision: 0,
        }
    }

    /// Pose the meshes by `animation` at `time` seconds into it; a body with no rig stays at bind.
    fn pose(&mut self, animation: &Animation, time: f32) {
        let Self {
            meshes,
            rig,
            bound,
            posed,
            revision,
            ..
        } = self;
        let Some((skeleton, rig)) = rig else {
            return;
        };
        if *posed == Some((animation.key, time)) {
            return;
        }
        *posed = Some((animation.key, time));
        let at = match bound.iter().position(|(key, _)| *key == animation.key) {
            Some(at) => at,
            None => {
                bound.push((animation.key, Binding::build(skeleton, animation)));
                bound.len() - 1
            }
        };
        let pose = match bound[at].1.pose(rig, animation, time) {
            Ok(pose) => pose,
            Err(why) => return tracing::debug!(%why, "a cast member's clip does not pose"),
        };
        let skin = pose.skin_matrices(rig);
        let (mut positions, mut normals) = (Vec::new(), Vec::new());
        for mesh in meshes.iter_mut() {
            mesh.apply_pose(&skin, &mut positions, &mut normals);
        }
        *revision += 1;
    }
}

/// What a cast member is drawn as.
pub(crate) enum Status<'a> {
    /// Its model is being read, or waits for the kits or the World index to be.
    Reading,
    /// Drawn, and whether its clip poses it.
    Drawn { posed: bool },
    /// Marked, and why no model is drawn.
    Marked(&'a str),
}

/// One cast member as the World view draws it: its body by the number it was read under, how
/// often its vertices moved, its meshes and where it stands.
pub(crate) struct CastDraw<'a> {
    pub(crate) key: u64,
    pub(crate) revision: u64,
    pub(crate) meshes: &'a [MeshUpload],
    pub(crate) place: Mat4,
}

/// What a cast member's read needs: the build's kits once read (or why they were not), the
/// World index once built, and the session that names textures.
pub(crate) struct Sources {
    pub(crate) kits: Option<Result<Arc<Loaded>, String>>,
    pub(crate) index: Option<Arc<WorldIndex>>,
    pub(crate) gta6: Gta6Session,
}

type Slot = Arc<Mutex<Option<Result<Body, String>>>>;

/// The models of one cutscene's cast, read and being read.
#[derive(Default)]
pub(crate) struct Cast {
    /// The cutscene they are of.
    of: Option<String>,
    reading: HashMap<u32, Slot>,
    read: HashMap<u32, Result<Body, String>>,
}

impl Cast {
    /// Start reading each cast member of `played` whose sources are there, and take what the
    /// workers handed back.
    pub(crate) fn read(&mut self, played: &Played, sources: &Sources) {
        if self.of.as_deref() != Some(played.row.name.as_str()) {
            *self = Self {
                of: Some(played.row.name.clone()),
                ..Self::default()
            };
        }
        self.reading.retain(|id, slot| {
            let taken = slot.lock().unwrap_or_else(|p| p.into_inner()).take();
            match taken {
                Some(read) => {
                    self.read.insert(*id, read);
                    false
                }
                None => true,
            }
        });
        let cast = played.scene.entities.iter().filter(|e| e.kind.is_cast());
        for member in cast {
            if self.read.contains_key(&member.id) || self.reading.contains_key(&member.id) {
                continue;
            }
            let Some(word) = member.model else {
                let why = tr!("the scene names no model for it").to_string();
                self.read.insert(member.id, Err(why));
                continue;
            };
            let name = played.models.get(&member.id).cloned();
            let job: Box<dyn FnOnce() -> Result<Body, String> + Send> = match member.kind {
                EntityKind::Ped => match &sources.kits {
                    None => continue,
                    Some(Err(why)) => {
                        self.read.insert(member.id, Err(why.clone()));
                        continue;
                    }
                    Some(Ok(kits)) => {
                        let (kits, gta6) = (Arc::clone(kits), sources.gta6.clone());
                        Box::new(move || read_character(name.as_deref(), &kits, &gta6))
                    }
                },
                _ => match &sources.index {
                    None => continue,
                    Some(index) => {
                        let (index, gta6) = (Arc::clone(index), sources.gta6.clone());
                        Box::new(move || read_drawable(word, &index, &gta6))
                    }
                },
            };
            let slot = Slot::default();
            let into = Arc::clone(&slot);
            let spawned = std::thread::Builder::new()
                .name("gta6 cutscene cast".into())
                .spawn(move || *into.lock().unwrap_or_else(|p| p.into_inner()) = Some(job()));
            match spawned {
                Ok(_) => {
                    self.reading.insert(member.id, slot);
                }
                Err(why) => {
                    self.read.insert(member.id, Err(why.to_string()));
                }
            }
        }
    }

    /// Whether a worker is still reading a model.
    pub(crate) fn reading(&self) -> bool {
        !self.reading.is_empty()
    }

    /// What `member` is drawn as.
    pub(crate) fn status(&self, member: &SceneEntity) -> Status<'_> {
        match self.read.get(&member.id) {
            None => Status::Reading,
            Some(Ok(body)) => Status::Drawn {
                posed: body.rig.is_some(),
            },
            Some(Err(why)) => Status::Marked(why),
        }
    }

    /// Pose each character read by its clip at cutscene time `t`.
    pub(crate) fn pose(&mut self, played: &Played, t: f32) {
        for (id, body) in &mut self.read {
            if let (Ok(body), Some((animation, at))) = (body, played.cast_clip(*id, t)) {
                body.pose(animation, at);
            }
        }
    }

    /// Each member read and placed in `frame`, but those `hidden`, as the World view draws it.
    pub(crate) fn draws(&self, frame: &Frame, hidden: &HashSet<u32>) -> Vec<CastDraw<'_>> {
        (frame.cast.iter())
            .filter(|(id, _)| !hidden.contains(id))
            .filter_map(|(id, place)| {
                let body = self.read.get(id)?.as_ref().ok()?;
                Some(CastDraw {
                    key: body.key,
                    revision: body.revision,
                    meshes: &body.meshes,
                    place: *place,
                })
            })
            .collect()
    }

    /// Whether `id` is drawn by a model rather than marked.
    pub(crate) fn drawn(&self, id: u32) -> bool {
        self.read.get(&id).is_some_and(Result::is_ok)
    }
}

/// The character the kit named `name` puts together, its parts skinned to its largest skeleton.
fn read_character(name: Option<&str>, kits: &Loaded, gta6: &Gta6Session) -> Result<Body, String> {
    let name = name.ok_or_else(|| {
        tr!("its model's name is not known, so no character kit is found").to_string()
    })?;
    // A kit's id is the hash of its name.
    let kit = or_io::string_hash(name.as_bytes());
    let assembled = assemble_character(&[kit], &kits.context(), true);
    let worn: Vec<_> = (assembled.parts.into_iter())
        .filter(|worn| !worn.part.hidden)
        .collect();
    if worn.is_empty() {
        return Err(tr!("no character kit of that name was found").to_string());
    }
    let read = read_parts(&worn)?;
    let body = (read.skeletons.iter().flatten())
        .max_by_key(|s| s.bones.len())
        .cloned();
    let meshes = match &body {
        Some(body) => skinned_parts(gta6, &read.parts, &read.skeletons, body, 0, None, &|_| None),
        None => (read.parts.iter())
            .filter_map(|part| drawable_of(&part.resource, None))
            .flat_map(|drawable| meshes_at(gta6, drawable, 0, None, None, &|_| None))
            .collect(),
    };
    Ok(Body::new(meshes, body))
}

/// The drawable or fragment the World index names by `word`, the word of its archetype or of its
/// model, at bind.
fn read_drawable(word: u64, index: &WorldIndex, gta6: &Gta6Session) -> Result<Body, String> {
    let by_model = ArchetypeRow {
        model: word,
        ..bytemuck::Zeroable::zeroed()
    };
    let model = (index.archetype(word).and_then(|a| index.model(a)))
        .or_else(|| index.model(&by_model))
        .ok_or_else(|| tr!("the World index holds no model of that name").to_string())?;
    let unread = || tr!("its model did not read").to_string();
    let path = (index.archives.get(model.archive as usize)).ok_or_else(unread)?;
    let file = File::open(path).map_err(|e| e.to_string())?;
    let resource = read_body(&file, model.offset, model.entry).ok_or_else(unread)?;
    let drawable = drawable_of(&resource, None).ok_or_else(unread)?;
    Ok(Body::new(
        meshes_at(gta6, drawable, 0, None, None, &|_| None),
        None,
    ))
}

/// The body at `offset` of `file`, or the drawable `entry` of the dictionary it is.
fn read_body(file: &File, offset: u64, entry: Option<u32>) -> Option<Resource> {
    let (find, bytes) = read_rpf9_body(file, offset, MOST_BODY).ok()?;
    let Rpf9BodyKind::Zlib(Rpf9ZlibRun {
        resource: Some(resource),
        signature: Some(signature),
        ..
    }) = find.kind
    else {
        return None;
    };
    let (virtual_section, physical) = resource.sections(&bytes);
    match (
        headerless::read(signature, virtual_section, Some(physical)).ok()?,
        entry,
    ) {
        (Resource::Dictionary(dictionary), Some(code)) => (dictionary.entries.into_iter())
            .find_map(|(c, e)| match e {
                Ok(Entry::Drawable(d)) if c == code => Some(Resource::Drawable(*d)),
                _ => None,
            }),
        (read, None) => Some(read),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_is_drawn_once_read_and_placed_and_not_while_hidden() {
        let mut cast = Cast::default();
        cast.read.insert(1, Ok(Body::new(Vec::new(), None)));
        cast.read.insert(2, Err("unread".into()));
        cast.read.insert(3, Ok(Body::new(Vec::new(), None)));
        let frame = Frame {
            cast: vec![
                (1, Mat4::IDENTITY),
                (2, Mat4::IDENTITY),
                (3, Mat4::IDENTITY),
            ],
            ..Frame::default()
        };
        let hidden = HashSet::from([3]);
        let drawn: Vec<u64> = cast.draws(&frame, &hidden).iter().map(|d| d.key).collect();
        assert_eq!(drawn.len(), 1, "2 did not read and 3 is hidden");
        assert!(matches!(cast.status(&member(2)), Status::Marked("unread")));
        assert!(matches!(cast.status(&member(4)), Status::Reading));
        assert!(matches!(
            cast.status(&member(1)),
            Status::Drawn { posed: false }
        ));
    }

    fn member(id: u32) -> SceneEntity {
        SceneEntity {
            id,
            label: String::new(),
            class: String::new(),
            kind: EntityKind::Object,
            model: None,
            preset: None,
            tint: None,
            events: Vec::new(),
        }
    }
}
