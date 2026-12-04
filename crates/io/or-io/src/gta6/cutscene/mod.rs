//! GTA VI's cutscenes: a single-scene anim-scene body (`fwAnimSceneData`) read as its cast, its
//! sections and its play lists, and one play list laid out as a timeline: the clip each cast
//! member plays, and the camera's shots, cut hard from one to the next.
//!
//! ⚠ A scene states no place in the world: every measured body's `sceneOrigin` is the identity and
//! the cast's clips move from it, so where a mission sets the scene down is the caller's to give.

use std::collections::HashMap;
use std::sync::Arc;

use crate::hash::{literal_string_hash, string_hash};
use crate::meta::{MetaInstance, Value};

#[cfg(feature = "gta5")]
pub mod sample;
#[cfg(test)]
mod tests;

/// How much longer than the window it plays a clip must be to play on its scene's own clock rather
/// than from the window's start, in seconds.
const SYNC_SLACK: f32 = 0.05;
/// How deep composite and reference sections are followed.
const MOST_NESTED: u8 = 8;

/// Why a body is not read as a cutscene scene.
#[derive(Debug, thiserror::Error)]
pub enum CutsceneError {
    #[error(transparent)]
    Meta(#[from] crate::meta::MetaError),
    #[error("the body's root is not one anim scene (fwAnimSceneData)")]
    NotAScene,
    #[error(
        "the body has {0} physical block(s), and a scene is read from its virtual section alone"
    )]
    Physical(u8),
}

/// What a cast member or another entity of a scene is, by its class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityKind {
    Ped,
    Object,
    Vehicle,
    Camera,
    Light,
    Other,
}

impl EntityKind {
    fn of(class: &str) -> Self {
        const KINDS: [(&str, EntityKind); 5] = [
            ("fwAnimScenePedData", EntityKind::Ped),
            ("fwAnimSceneObjectData", EntityKind::Object),
            ("fwAnimSceneVehicleData", EntityKind::Vehicle),
            ("fwAnimSceneCameraData", EntityKind::Camera),
            ("fwAnimSceneLightData", EntityKind::Light),
        ];
        (KINDS.iter())
            .find(|(name, _)| named(class, name))
            .map_or(EntityKind::Other, |(_, kind)| *kind)
    }

    /// Whether the entity is drawn: a ped, an object or a vehicle.
    pub fn is_cast(self) -> bool {
        matches!(self, Self::Ped | Self::Object | Self::Vehicle)
    }
}

/// What an event does, by its class; every other class is [`EventKind::Other`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    PlayAnim,
    PlayCamera,
    CameraCut,
    TimeCycle,
    LightUpdate,
    Other,
}

impl EventKind {
    fn of(class: &str) -> Self {
        const KINDS: [(&str, EventKind); 5] = [
            ("fwAnimScenePlayAnimEventData", EventKind::PlayAnim),
            ("fwAnimScenePlayCameraAnimEventData", EventKind::PlayCamera),
            ("fwAnimSceneCameraCutEventData", EventKind::CameraCut),
            ("fwAnimSceneGenericTimeCycleEventData", EventKind::TimeCycle),
            ("fwAnimSceneLightUpdateEventData", EventKind::LightUpdate),
        ];
        (KINDS.iter())
            .find(|(name, _)| named(class, name))
            .map_or(EventKind::Other, |(_, kind)| *kind)
    }
}

/// A clip by the hashes of its dictionary's name and its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ClipRef {
    pub dictionary: u32,
    pub clip: u32,
}

/// An entity of a scene: its key in the entity map, its class and what its class names.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneEntity {
    pub id: u32,
    /// The key as text: its name where the body spells it, else `hash_XXXXXXXX`.
    pub label: String,
    pub class: String,
    pub kind: EntityKind,
    /// `debugModelName`: the 64-bit name hash of the archive entry that is the model, a ped's
    /// character kit or an object's or vehicle's drawable.
    pub model: Option<u64>,
    /// The `presetId` a vehicle names, whose role (a livery or a paint preset) is inferred.
    pub preset: Option<u32>,
    /// An object's `tintValue`.
    pub tint: Option<i64>,
    pub events: Vec<SceneEvent>,
}

/// An event as its body states it: times in seconds from the start of what holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneEvent {
    pub class: String,
    pub kind: EventKind,
    /// The `entityId` of the entity it acts on.
    pub entity: Option<u32>,
    pub start: f32,
    pub end: f32,
    pub clip: Option<ClipRef>,
    pub rate: f32,
    /// `offsetTime`, seconds into the clip it starts at.
    pub offset: f32,
    /// The time-cycle modifiers a time-cycle event names, by name hash.
    pub modifiers: Vec<u32>,
    /// `pChildren`: events timed from this one's start.
    pub children: Vec<SceneEvent>,
}

impl SceneEvent {
    /// How long the event and its children last from its holder's start.
    fn extent(&self) -> f32 {
        let own = self.start.max(self.end);
        let children = self.children.iter().map(|c| self.start + c.extent());
        children.fold(own, f32::max)
    }
}

/// A section of a scene.
#[derive(Debug, Clone, PartialEq)]
pub enum Section {
    /// Events, timed from the section's start.
    Events(Vec<SceneEvent>),
    /// Sections that play side by side, each from this one's start.
    Composite(Vec<u32>),
    /// A section of another scene, by the hash of that scene's name.
    Reference { scene: u32, section: u32 },
}

/// One anim scene as a cutscene reads it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SceneFile {
    /// `sceneOrigin`: three rows, each an axis with a fourth word.
    pub origin: Option<[[f32; 4]; 3]>,
    pub entities: Vec<SceneEntity>,
    pub sections: Vec<(u32, Section)>,
    /// Each play list's key and the sections it plays one after another.
    pub playlists: Vec<(u32, Vec<u32>)>,
    /// The scene's own events.
    pub events: Vec<SceneEvent>,
}

/// The scene a single-scene anim-scene body holds, from its virtual section.
pub fn read(virtual_section: &[u8]) -> Result<SceneFile, CutsceneError> {
    if crate::gta6::map::root_type(virtual_section) != Some(crate::gta6::anim_scene::SCENE) {
        return Err(CutsceneError::NotAScene);
    }
    let facts = crate::meta::binary::rbm::gta6::header_facts(virtual_section)?;
    if facts.physical_blocks != 0 {
        return Err(CutsceneError::Physical(facts.physical_blocks));
    }
    let (tree, _) = crate::meta::binary::rbm::gta6::open(virtual_section, &[])?;
    Ok(SceneFile::of(&tree))
}

/// Whether the name the value tree gives a member or class is `name`: spelled in any case, or the
/// `hash_` of its literal or folded hash where the hash index holds no name for it.
fn named(found: &str, name: &str) -> bool {
    if found.eq_ignore_ascii_case(name) {
        return true;
    }
    let Some(hash) = found
        .strip_prefix("hash_")
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
    else {
        return false;
    };
    hash == literal_string_hash(name.as_bytes()) || hash == string_hash(name.as_bytes())
}

fn field<'a>(instance: &'a MetaInstance, name: &str) -> Option<&'a Value> {
    (instance.fields.iter())
        .find(|(found, _)| named(found, name))
        .map(|(_, value)| value)
}

fn object(value: &Value) -> Option<&MetaInstance> {
    match value {
        Value::Struct(s) | Value::Pointer(Some(s)) => Some(s.as_ref()),
        _ => None,
    }
}

fn child<'a>(instance: &'a MetaInstance, name: &str) -> Option<&'a MetaInstance> {
    field(instance, name).and_then(object)
}

fn items<'a>(instance: &'a MetaInstance, name: &str) -> &'a [Value] {
    match field(instance, name) {
        Some(Value::Array(items)) => items,
        _ => &[],
    }
}

fn pairs<'a>(instance: &'a MetaInstance, name: &str) -> &'a [(Value, Value)] {
    match field(instance, name) {
        Some(Value::Map(pairs)) => pairs,
        _ => &[],
    }
}

fn hash_of(value: &Value) -> Option<u32> {
    match value {
        Value::Hash(h) => Some(h.hash),
        Value::UInt(v) => u32::try_from(*v).ok(),
        Value::Int(v) => u32::try_from(*v).ok(),
        _ => None,
    }
}

fn hash_at(instance: &MetaInstance, name: &str) -> Option<u32> {
    field(instance, name).and_then(hash_of).filter(|h| *h != 0)
}

fn float(instance: &MetaInstance, name: &str) -> Option<f32> {
    let value = match field(instance, name)? {
        Value::Float(v) => *v as f32,
        Value::Int(v) => *v as f32,
        Value::UInt(v) => *v as f32,
        _ => return None,
    };
    value.is_finite().then_some(value)
}

fn label(value: &Value) -> String {
    match value {
        Value::Hash(h) if !h.raw.is_empty() => h.raw.clone(),
        Value::Hash(h) => h.to_literal(),
        other => hash_of(other).map_or_else(String::new, |h| format!("hash_{h:08X}")),
    }
}

/// The events of the event list `owner` holds as `member`.
fn events_of(owner: &MetaInstance, member: &str) -> Vec<SceneEvent> {
    child(owner, member).map_or_else(Vec::new, |list| {
        (items(list, "events").iter())
            .filter_map(object)
            .map(read_event)
            .collect()
    })
}

fn read_event(event: &MetaInstance) -> SceneEvent {
    let entity = child(event, "entity").and_then(|r| hash_at(r, "entityId"));
    let clip = child(event, "clip").and_then(|c| {
        Some(ClipRef {
            dictionary: hash_at(c, "clipDictionaryName")?,
            clip: hash_at(c, "clipName")?,
        })
    });
    let modifiers = (items(event, "baseModifiers").iter())
        .filter_map(object)
        .filter_map(|m| hash_at(m, "name"))
        .collect();
    let start = float(event, "startTime").unwrap_or(0.0);
    SceneEvent {
        class: event.type_name.clone(),
        kind: EventKind::of(&event.type_name),
        entity,
        start,
        end: float(event, "endTime").unwrap_or(start),
        clip,
        rate: float(event, "rate").filter(|r| *r > 0.0).unwrap_or(1.0),
        offset: float(event, "offsetTime").unwrap_or(0.0),
        modifiers,
        children: events_of(event, "pChildren"),
    }
}

fn read_entity(key: &Value, item: &MetaInstance) -> SceneEntity {
    let model = match field(item, "debugModelName") {
        Some(Value::UInt(v)) => Some(*v),
        Some(Value::Int(v)) => Some(*v as u64),
        _ => None,
    }
    .filter(|m| *m != 0);
    let preset = (item.fields.iter())
        .filter_map(|(_, value)| object(value))
        .find_map(|o| hash_at(o, "presetId"));
    let tint = match field(item, "tintValue") {
        Some(Value::Int(v)) => Some(*v),
        Some(Value::UInt(v)) => i64::try_from(*v).ok(),
        _ => None,
    };
    SceneEntity {
        id: hash_of(key).unwrap_or(0),
        label: label(key),
        class: item.type_name.clone(),
        kind: EntityKind::of(&item.type_name),
        model,
        preset,
        tint,
        events: events_of(item, "events"),
    }
}

fn read_section(section: &MetaInstance) -> Section {
    if field(section, "sectionIds").is_some() {
        let ids = items(section, "sectionIds").iter().filter_map(hash_of);
        return Section::Composite(ids.filter(|h| *h != 0).collect());
    }
    match (hash_at(section, "sceneId"), hash_at(section, "sectionId")) {
        (Some(scene), Some(id)) => Section::Reference { scene, section: id },
        _ => Section::Events(events_of(section, "events")),
    }
}

impl SceneFile {
    /// The scene the value tree of an `fwAnimSceneData` root states; what it lacks is left empty.
    pub fn of(root: &MetaInstance) -> Self {
        let origin = child(root, "sceneOrigin").and_then(|o| match field(o, "matrix") {
            Some(Value::Mat34(m)) => Some(*m),
            _ => None,
        });
        let entities = (pairs(root, "entities").iter())
            .filter_map(|(key, item)| Some(read_entity(key, object(item)?)))
            .collect();
        let sections = (pairs(root, "sections").iter())
            .filter_map(|(key, item)| Some((hash_of(key)?, read_section(object(item)?))))
            .collect();
        let playlists = (pairs(root, "playLists").iter())
            .filter_map(|(key, item)| {
                let list = object(item)?;
                let ids = items(list, "sections").iter().filter_map(hash_of);
                Some((hash_of(key)?, ids.filter(|h| *h != 0).collect()))
            })
            .collect();
        Self {
            origin,
            entities,
            sections,
            playlists,
            events: events_of(root, "events"),
        }
    }

    /// The play list a scene starts on: the one keyed by its own name's hash, else its first.
    pub fn default_playlist(&self, own_name: Option<u32>) -> Option<usize> {
        let own = own_name.and_then(|h| self.playlists.iter().position(|(key, _)| *key == h));
        own.or((!self.playlists.is_empty()).then_some(0))
    }

    pub fn section(&self, id: u32) -> Option<&Section> {
        (self.sections.iter())
            .find(|(key, _)| *key == id)
            .map(|(_, s)| s)
    }

    pub fn entity(&self, id: u32) -> Option<&SceneEntity> {
        self.entities.iter().find(|e| e.id == id)
    }

    /// The hashes of the scenes this one's reference sections name, each once.
    pub fn referenced_scenes(&self) -> Vec<u32> {
        let mut scenes: Vec<u32> = (self.sections.iter())
            .filter_map(|(_, s)| match s {
                Section::Reference { scene, .. } => Some(*scene),
                _ => None,
            })
            .collect();
        scenes.sort_unstable();
        scenes.dedup();
        scenes
    }
}

/// A clip played over a window of the cutscene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Play {
    pub clip: ClipRef,
    /// The window, in seconds of the cutscene.
    pub start: f32,
    pub end: f32,
    pub rate: f32,
    pub offset: f32,
    /// Where the window starts on the clock of the scene that states it.
    pub base: f32,
}

impl Play {
    /// Seconds into the clip at cutscene time `t`, for a clip `length` seconds long.
    // A clip at least as long as its scene's clock up to the window's end plays on that clock (a
    // cast member's clip spans the whole play list); a shorter one plays from the window's start
    // (a camera's clip spans its shot). Inferred from the measured clip lengths.
    pub fn clip_time(&self, t: f32, length: f32) -> f32 {
        let elapsed = (t - self.start).max(0.0) * self.rate;
        let window = (self.end - self.start).max(0.0);
        let synced = self.base > 0.0 && length + SYNC_SLACK >= self.base + window;
        let from = if synced { self.base } else { 0.0 };
        (from + self.offset + elapsed).clamp(0.0, length.max(0.0))
    }
}

/// A clip a cast member plays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Track {
    pub entity: u32,
    pub play: Play,
}

/// A camera shot: from one cut to the next.
#[derive(Debug, Clone, PartialEq)]
pub struct Shot {
    pub start: f32,
    pub end: f32,
    /// The camera entity the shot's camera clip moves.
    pub camera: Option<u32>,
    pub play: Option<Play>,
    /// The time-cycle modifiers the shot's time-cycle events name.
    pub modifiers: Vec<u32>,
    /// The lights the shot's light events switch on.
    pub lights: Vec<u32>,
}

/// A play list laid out: its length, the cast's clips and the camera's shots, each in start order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cutscene {
    pub duration: f32,
    pub tracks: Vec<Track>,
    pub shots: Vec<Shot>,
    /// The scenes a reference section names that were not found, by name hash.
    pub unresolved: Vec<u32>,
}

impl Cutscene {
    /// The shot on screen at `t`: the last to start at or before it, a cut taking effect on its
    /// first instant; the first shot before any starts.
    pub fn shot_at(&self, t: f32) -> Option<usize> {
        let started = self.shots.partition_point(|s| s.start <= t);
        (!self.shots.is_empty()).then(|| started.saturating_sub(1))
    }

    /// The clip `entity` plays at `t`: the last of its clips to start at or before it, else its first.
    pub fn track_at(&self, entity: u32, t: f32) -> Option<&Track> {
        let mut own = self.tracks.iter().filter(|k| k.entity == entity);
        let first = own.next()?;
        let later = own.take_while(|k| k.play.start <= t).last();
        Some(later.unwrap_or(first))
    }
}

/// The scene a reference section names, by the hash of its name.
pub type Resolve<'r> = dyn Fn(u32) -> Option<Arc<SceneFile>> + 'r;

/// The play list `playlist` of `scene` laid out, reference sections read through `resolve`.
pub fn lay_out(scene: &SceneFile, playlist: usize, resolve: &Resolve<'_>) -> Cutscene {
    let mut walk = Walk {
        resolve,
        held: HashMap::new(),
        out: Cutscene::default(),
    };
    let mut at = 0.0;
    for event in &scene.events {
        walk.place_event(event, 0.0, 0.0);
    }
    for entity in &scene.entities {
        for event in &entity.events {
            walk.place_event(event, 0.0, 0.0);
        }
    }
    let list = (scene.playlists.get(playlist)).map_or(&[][..], |(_, l)| l.as_slice());
    for id in list {
        at += walk.section(scene, *id, at, at, 0, true);
    }
    walk.out.duration = at;
    walk.out
        .tracks
        .sort_by(|a, b| a.play.start.total_cmp(&b.play.start));
    walk.out.shots.sort_by(|a, b| a.start.total_cmp(&b.start));
    walk.out.unresolved.sort_unstable();
    walk.out.unresolved.dedup();
    walk.out
}

struct Walk<'r, 'f> {
    resolve: &'r Resolve<'f>,
    held: HashMap<u32, Option<Arc<SceneFile>>>,
    out: Cutscene,
}

impl Walk<'_, '_> {
    fn scene(&mut self, hash: u32) -> Option<Arc<SceneFile>> {
        let resolve = self.resolve;
        let found = self
            .held
            .entry(hash)
            .or_insert_with(|| resolve(hash))
            .clone();
        if found.is_none() {
            self.out.unresolved.push(hash);
        }
        found
    }

    /// Lay out section `id` of `scene` from cutscene time `at`, `base` its start on `scene`'s own
    /// clock, placing its events where `emit`; how long it lasts.
    fn section(
        &mut self,
        scene: &SceneFile,
        id: u32,
        at: f32,
        base: f32,
        depth: u8,
        emit: bool,
    ) -> f32 {
        if depth > MOST_NESTED {
            return 0.0;
        }
        match scene.section(id) {
            None => 0.0,
            Some(Section::Events(events)) => {
                if emit {
                    for event in events {
                        self.place_event(event, at, base);
                    }
                }
                events.iter().map(SceneEvent::extent).fold(0.0, f32::max)
            }
            Some(Section::Composite(ids)) => (ids.iter())
                .map(|child| self.section(scene, *child, at, base, depth + 1, emit))
                .fold(0.0, f32::max),
            Some(Section::Reference {
                scene: other,
                section,
            }) => {
                let (other, section) = (*other, *section);
                let Some(found) = self.scene(other) else {
                    return 0.0;
                };
                let own = self.start_in(&found, other, section, depth + 1);
                self.section(&found, section, at, own, depth + 1, emit)
            }
        }
    }

    /// Where section `target` starts on the clock of `scene` (whose name hashes to `name`), by its
    /// default play list; 0 where that list does not play it.
    fn start_in(&mut self, scene: &SceneFile, name: u32, target: u32, depth: u8) -> f32 {
        let Some(list) = scene
            .default_playlist(Some(name))
            .map(|p| &scene.playlists[p].1)
        else {
            return 0.0;
        };
        let mut at = 0.0;
        for id in list {
            if holds(scene, *id, target, depth) {
                return at;
            }
            at += self.section(scene, *id, at, at, depth, false);
        }
        0.0
    }

    /// Place `event` held by something that starts at cutscene time `at`, `base` on its scene's clock.
    fn place_event(&mut self, event: &SceneEvent, at: f32, base: f32) {
        let start = at + event.start;
        let play = |e: &SceneEvent, at: f32, base: f32| {
            e.clip.map(|clip| Play {
                clip,
                start: at + e.start,
                end: at + e.end,
                rate: e.rate,
                offset: e.offset,
                base: base + e.start,
            })
        };
        match event.kind {
            EventKind::PlayAnim => {
                if let (Some(entity), Some(p)) = (event.entity, play(event, at, base)) {
                    self.out.tracks.push(Track { entity, play: p });
                }
            }
            EventKind::PlayCamera => self.out.shots.push(Shot {
                start,
                end: at + event.end,
                camera: event.entity,
                play: play(event, at, base),
                modifiers: Vec::new(),
                lights: Vec::new(),
            }),
            EventKind::CameraCut => {
                let camera = (event.children.iter()).find(|c| c.kind == EventKind::PlayCamera);
                let of = |kind: EventKind| event.children.iter().filter(move |c| c.kind == kind);
                self.out.shots.push(Shot {
                    start,
                    end: at + event.end,
                    camera: camera.and_then(|c| c.entity).or(event.entity),
                    play: camera.and_then(|c| play(c, start, base + event.start)),
                    modifiers: of(EventKind::TimeCycle)
                        .flat_map(|c| c.modifiers.iter().copied())
                        .collect(),
                    lights: of(EventKind::LightUpdate)
                        .filter_map(|c| c.entity)
                        .collect(),
                });
            }
            EventKind::TimeCycle | EventKind::LightUpdate | EventKind::Other => {}
        }
        for c in &event.children {
            if event.kind == EventKind::CameraCut && c.kind == EventKind::PlayCamera {
                continue;
            }
            self.place_event(c, start, base + event.start);
        }
    }
}

/// Whether section `id` of `scene` is `target` or holds it side by side.
fn holds(scene: &SceneFile, id: u32, target: u32, depth: u8) -> bool {
    if id == target {
        return true;
    }
    match scene.section(id) {
        Some(Section::Composite(ids)) if depth <= MOST_NESTED => {
            ids.iter().any(|c| holds(scene, *c, target, depth + 1))
        }
        _ => false,
    }
}
