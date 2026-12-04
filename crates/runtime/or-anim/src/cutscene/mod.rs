//! A GTA V cutscene (`rage__cutfCutsceneFile2`) read from its decoded `.cut`: the objects it casts,
//! its events, its sections and where it stands in the world; [`play`] answers what is shown at a time.
//!
//! ⚠ Every name is looked up as itself and as `hash_` and the literal hash of it, so a `.cut` read
//! with no schema snapshot reads the same.

pub mod play;

use glam::{EulerRot, Quat, Vec3};
use or_io::meta::{MetaInstance, Value};

pub use play::{camera_at, clip_key, mover_at, played_time, CameraSample, Frame};

/// The frames a cutscene's ranges count, per second.
pub const FPS: f32 = 30.0;

/// The event ids of `ECutsceneEvent` this reads; stored in files, so never renumbered.
pub mod event {
    pub const LOAD_MODELS: i32 = 6;
    pub const UNLOAD_MODELS: i32 = 7;
    pub const HIDE_OBJECTS: i32 = 14;
    pub const SHOW_OBJECTS: i32 = 15;
    pub const SET_VARIATION: i32 = 34;
    pub const CAMERA_CUT: i32 = 43;
}

/// The bits of the first word of `iCutsceneFlags` that say how the clips are sectioned.
pub mod flag {
    pub const IS_SECTIONED: u32 = 1 << 14;
    pub const SECTION_BY_CAMERA_CUTS: u32 = 1 << 15;
    pub const SECTION_BY_DURATION: u32 = 1 << 16;
    pub const SECTION_BY_SPLIT: u32 = 1 << 17;
}

#[derive(Debug, thiserror::Error)]
pub enum CutsceneError {
    #[error("the root is `{0}`, not a cutscene")]
    NotACutscene(String),
}

/// What a cut object is, by its structure's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectKind {
    Ped,
    Prop,
    Vehicle,
    Camera,
    Light,
    Audio,
    Subtitle,
    Overlay,
    ParticleEffect,
    Other(String),
}

impl ObjectKind {
    fn of(short: &str) -> Self {
        match short {
            "cutfPedModelObject" => Self::Ped,
            "cutfPropModelObject" | "cutfWeaponModelObject" | "cutfHiddenModelObject" => Self::Prop,
            "cutfVehicleModelObject" => Self::Vehicle,
            "cutfCameraObject" => Self::Camera,
            "cutfLightObject" | "cutfAnimatedLightObject" => Self::Light,
            "cutfAudioObject" => Self::Audio,
            "cutfSubtitleObject" => Self::Subtitle,
            "cutfOverlayObject" | "cutfScreenFadeObject" => Self::Overlay,
            "cutfParticleEffectObject" | "cutfAnimatedParticleEffectObject" => Self::ParticleEffect,
            other => Self::Other(other.to_string()),
        }
    }

    /// Whether a model of the install stands for the object.
    pub fn is_model(&self) -> bool {
        matches!(self, Self::Ped | Self::Prop | Self::Vehicle)
    }

    /// The structure's name less its `cutf` and `Object`, as a list shows it.
    pub fn label(&self) -> &str {
        match self {
            Self::Ped => "ped",
            Self::Prop => "prop",
            Self::Vehicle => "vehicle",
            Self::Camera => "camera",
            Self::Light => "light",
            Self::Audio => "audio",
            Self::Subtitle => "subtitle",
            Self::Overlay => "overlay",
            Self::ParticleEffect => "particle effect",
            Self::Other(name) => name,
        }
    }
}

/// One object of `pCutsceneObjects`.
#[derive(Debug, Clone)]
pub struct CutObject {
    pub id: i32,
    pub kind: ObjectKind,
    /// `cName`: its name where the reader knew it, else empty.
    pub name: String,
    pub name_hash: u32,
    /// `StreamingName`: the hash of the model's file name.
    pub model: Option<u32>,
    /// `AnimStreamingBase`: the partial hash its clip keys continue.
    pub anim_base: Option<u32>,
}

impl CutObject {
    /// Its name, or its hash spelled as a reader without a name spells it.
    pub fn display_name(&self) -> String {
        if self.name.is_empty() {
            format!("hash_{:08X}", self.name_hash)
        } else {
            self.name.clone()
        }
    }
}

/// What an event's arguments say, of what this reads.
#[derive(Debug, Clone, PartialEq)]
pub enum EventArgs {
    None,
    ObjectId(i32),
    ObjectIds(Vec<i32>),
    Name(u32),
    CameraCut {
        name: String,
        name_hash: u32,
    },
    Variation {
        object: i32,
        component: i32,
        drawable: i32,
        texture: i32,
    },
}

/// One event of the load list or the playback list.
#[derive(Debug, Clone, PartialEq)]
pub struct CutEvent {
    pub time: f32,
    pub id: i32,
    pub object: i32,
    pub args: EventArgs,
}

/// One scene a concatenated cutscene is made of, from the time it starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConcatSection {
    pub start: f32,
    pub offset: Vec3,
    pub rotation: f32,
    pub pitch: f32,
    pub roll: f32,
}

/// A camera cut, at the time its event fires.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraCut {
    pub time: f32,
    pub name: String,
}

/// A decoded `.cut`.
#[derive(Debug, Clone, Default)]
pub struct Cutscene {
    pub duration: f32,
    /// Where the scene stands in the world.
    pub offset: Vec3,
    /// Its heading, pitch and roll, in degrees.
    pub rotation: f32,
    pub pitch: f32,
    pub roll: f32,
    /// The first word of `iCutsceneFlags`.
    pub flags: u32,
    pub range_start: i32,
    pub range_end: i32,
    pub section_slice: f32,
    pub camera_cut_list: Vec<f32>,
    pub section_split_list: Vec<f32>,
    pub objects: Vec<CutObject>,
    /// The load and playback events, by time, each list's order kept among equal times.
    pub events: Vec<CutEvent>,
    /// The concatenated scenes valid for playback; empty for a cutscene of one scene.
    pub concat: Vec<ConcatSection>,
}

impl Cutscene {
    /// Whether `root` is a `rage__cutfCutsceneFile2`, without reading it.
    pub fn is_root(root: &MetaInstance) -> bool {
        is_type(root, "cutfCutsceneFile2")
    }

    /// The cutscene `root` states, which is a `rage__cutfCutsceneFile2`.
    pub fn from_meta(root: &MetaInstance) -> Result<Self, CutsceneError> {
        if !Self::is_root(root) {
            return Err(CutsceneError::NotACutscene(root.type_name.clone()));
        }
        let float = |name: &str| field(root, name).and_then(number).unwrap_or(0.0) as f32;
        let int = |name: &str| field(root, name).and_then(number).unwrap_or(0.0) as i32;
        let floats = |name: &str| -> Vec<f32> {
            array(field(root, name))
                .iter()
                .filter_map(number)
                .map(|v| v as f32)
                .collect()
        };
        let objects: Vec<CutObject> = array(field(root, "pCutsceneObjects"))
            .iter()
            .filter_map(record)
            .map(object_of)
            .collect();
        let arguments: Vec<EventArgs> = array(field(root, "pCutsceneEventArgsList"))
            .iter()
            .map(|v| record(v).map_or(EventArgs::None, args_of))
            .collect();
        let mut events: Vec<CutEvent> = ["pCutsceneLoadEventList", "pCutsceneEventList"]
            .iter()
            .flat_map(|list| array(field(root, list)).iter().filter_map(record))
            .map(|e| event_of(e, &arguments))
            .collect();
        events.sort_by(|a, b| a.time.total_cmp(&b.time));

        let range_start = int("iRangeStart");
        let fps_offset = range_start as f32 / FPS;
        let concat = array(field(root, "concatDataList"))
            .iter()
            .filter_map(record)
            .filter(|c| {
                field(c, "bValidForPlayBack")
                    .and_then(boolean)
                    .unwrap_or(false)
            })
            .enumerate()
            .map(|(at, c)| {
                let f = |name: &str| field(c, name).and_then(number).unwrap_or(0.0) as f32;
                ConcatSection {
                    start: if at == 0 {
                        0.0
                    } else {
                        f("fStartTime") - fps_offset
                    },
                    offset: field(c, "vOffset").and_then(vec3).unwrap_or(Vec3::ZERO),
                    rotation: f("fRotation"),
                    pitch: f("fPitch"),
                    roll: f("fRoll"),
                }
            })
            .collect();

        Ok(Self {
            duration: float("fTotalDuration"),
            offset: field(root, "vOffset").and_then(vec3).unwrap_or(Vec3::ZERO),
            rotation: float("fRotation"),
            pitch: float("fPitch"),
            roll: float("fRoll"),
            flags: field(root, "iCutsceneFlags").map_or(0, first_word),
            range_start,
            range_end: int("iRangeEnd"),
            section_slice: float("fSectionByTimeSliceDuration"),
            camera_cut_list: floats("cameraCutList"),
            section_split_list: floats("sectionSplitList"),
            objects,
            events,
            concat,
        })
    }

    pub fn object(&self, id: i32) -> Option<&CutObject> {
        self.objects.iter().find(|o| o.id == id)
    }

    /// The peds, props and vehicles, which a model of the install stands for.
    pub fn cast(&self) -> impl Iterator<Item = &CutObject> {
        self.objects.iter().filter(|o| o.kind.is_model())
    }

    /// The camera object whose clip the cutscene is seen through.
    pub fn camera(&self) -> Option<&CutObject> {
        self.objects.iter().find(|o| o.kind == ObjectKind::Camera)
    }

    /// The time each section of the clips starts at, the first at zero, as the game sections them.
    pub fn sections(&self) -> Vec<f32> {
        let mut starts = vec![0.0];
        if self.flags & flag::IS_SECTIONED == 0 {
            return starts;
        }
        let start = self.range_start as f32 / FPS;
        let end = self.range_end as f32 / FPS - start;
        let within = |list: &[f32], starts: &mut Vec<f32>| {
            for time in list {
                let at = time - start;
                if at > 0.0 && at < end {
                    starts.push(at);
                }
            }
        };
        if self.flags & flag::SECTION_BY_CAMERA_CUTS != 0 {
            within(&self.camera_cut_list, &mut starts);
        } else if self.flags & flag::SECTION_BY_SPLIT != 0 {
            within(&self.section_split_list, &mut starts);
        } else if self.flags & flag::SECTION_BY_DURATION != 0 && self.section_slice > 0.0 {
            // In whole frames, as the game counts them, so no float sum drifts past the last frame.
            let step = self.section_slice as i32 * FPS as i32;
            let target = self.range_end - self.range_start;
            let (mut frame, mut time) = (step, self.section_slice);
            while step > 0 && frame < target {
                starts.push(time);
                frame += step;
                time += self.section_slice;
            }
        }
        starts
    }

    /// The camera cuts, by the time each fires.
    pub fn camera_cuts(&self) -> Vec<CameraCut> {
        self.events
            .iter()
            .filter(|e| e.id == event::CAMERA_CUT)
            .map(|e| CameraCut {
                time: e.time,
                name: match &e.args {
                    EventArgs::CameraCut { name, name_hash } if name.is_empty() => {
                        format!("hash_{name_hash:08X}")
                    }
                    EventArgs::CameraCut { name, .. } => name.clone(),
                    _ => String::new(),
                },
            })
            .collect()
    }

    /// The drawable each component of `object` wears, by component, from the first variation event of each.
    pub fn variation(&self, object: i32) -> std::collections::BTreeMap<i32, (i32, i32)> {
        let mut chosen = std::collections::BTreeMap::new();
        for e in self.events.iter().filter(|e| e.id == event::SET_VARIATION) {
            if let EventArgs::Variation {
                object: of,
                component,
                drawable,
                texture,
            } = e.args
            {
                if of == object {
                    chosen.entry(component).or_insert((drawable, texture));
                }
            }
        }
        chosen
    }

    /// Where concatenated scene `at` stands, its translation from `offset` so a scene far from the world's origin is drawn near it.
    pub fn scene_transform(&self, at: usize) -> (Vec3, Quat) {
        let (offset, rotation, pitch, roll) = match self.concat.get(at).filter(|_| at > 0) {
            Some(c) => (c.offset, c.rotation, c.pitch, c.roll),
            None => (self.offset, self.rotation, self.pitch, self.roll),
        };
        let turn = Quat::from_euler(
            EulerRot::ZYX,
            rotation.to_radians(),
            roll.to_radians(),
            pitch.to_radians(),
        );
        (offset - self.offset, turn)
    }
}

/// `name` of `record`, as itself, with an `m_` prefix, or as its literal hash spelled.
fn field<'a>(record: &'a MetaInstance, name: &str) -> Option<&'a Value> {
    record
        .get(name)
        .or_else(|| record.get(&format!("m_{name}")))
        .or_else(|| record.get(&spelled(name)))
}

fn spelled(name: &str) -> String {
    format!("hash_{:08X}", or_io::literal_string_hash(name.as_bytes()))
}

/// Whether `record` is structure `short`, named with or without its namespace, or by the hash of `rage__short`.
fn is_type(record: &MetaInstance, short: &str) -> bool {
    short_type(record) == short || record.type_name == spelled(&format!("rage__{short}"))
}

fn short_type(record: &MetaInstance) -> &str {
    let name = record.type_name.as_str();
    name.strip_prefix("rage::")
        .or_else(|| name.strip_prefix("rage__"))
        .unwrap_or(name)
}

/// The short structure name a cut object's type spells, also for a type named by its hash.
fn kind_of(record: &MetaInstance) -> ObjectKind {
    const KNOWN: [&str; 15] = [
        "cutfPedModelObject",
        "cutfPropModelObject",
        "cutfWeaponModelObject",
        "cutfHiddenModelObject",
        "cutfVehicleModelObject",
        "cutfCameraObject",
        "cutfLightObject",
        "cutfAnimatedLightObject",
        "cutfAudioObject",
        "cutfSubtitleObject",
        "cutfOverlayObject",
        "cutfScreenFadeObject",
        "cutfParticleEffectObject",
        "cutfAnimatedParticleEffectObject",
        "cutfAnimationManagerObject",
    ];
    let named = KNOWN.iter().find(|short| is_type(record, short));
    ObjectKind::of(named.copied().unwrap_or_else(|| short_type(record)))
}

fn object_of(record: &MetaInstance) -> CutObject {
    let (name, name_hash) = field(record, "cName").map_or((String::new(), 0), named);
    CutObject {
        id: field(record, "iObjectId").and_then(number).unwrap_or(-1.0) as i32,
        kind: kind_of(record),
        name,
        name_hash,
        model: field(record, "StreamingName")
            .map(named)
            .map(|(_, h)| h)
            .filter(|h| *h != 0),
        anim_base: field(record, "AnimStreamingBase")
            .and_then(number)
            .map(|v| v as u32)
            .filter(|h| *h != 0),
    }
}

fn args_of(record: &MetaInstance) -> EventArgs {
    let int = |name: &str| field(record, name).and_then(number).map(|v| v as i32);
    if let Some(component) = int("iComponent") {
        return EventArgs::Variation {
            object: int("iObjectId").unwrap_or(-1),
            component,
            drawable: int("iDrawable").unwrap_or(0),
            texture: int("iTexture").unwrap_or(0),
        };
    }
    if is_type(record, "cutfCameraCutEventArgs") || field(record, "vRotationQuaternion").is_some() {
        let (name, name_hash) = field(record, "cName").map_or((String::new(), 0), named);
        return EventArgs::CameraCut { name, name_hash };
    }
    if let Some(list) = field(record, "iObjectIdList") {
        return EventArgs::ObjectIds(
            array(Some(list))
                .iter()
                .filter_map(number)
                .map(|v| v as i32)
                .collect(),
        );
    }
    if let Some(id) = int("iObjectId") {
        return EventArgs::ObjectId(id);
    }
    match field(record, "cName").map(named) {
        Some((_, hash)) => EventArgs::Name(hash),
        None => EventArgs::None,
    }
}

fn event_of(record: &MetaInstance, arguments: &[EventArgs]) -> CutEvent {
    let int = |name: &str| field(record, name).and_then(number).map(|v| v as i32);
    let args = int("iEventArgsIndex")
        .and_then(|at| usize::try_from(at).ok())
        .and_then(|at| arguments.get(at))
        .cloned()
        .unwrap_or(EventArgs::None);
    CutEvent {
        time: field(record, "fTime").and_then(number).unwrap_or(0.0) as f32,
        id: int("iEventId").unwrap_or(-1),
        object: int("iObjectId").unwrap_or(-1),
        args,
    }
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Int(v) => Some(*v as f64),
        Value::UInt(v) => Some(*v as f64),
        Value::Float(v) => Some(*v),
        Value::Bool(v) => Some(f64::from(u8::from(*v))),
        _ => None,
    }
}

fn boolean(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(v) => Some(*v),
        other => number(other).map(|v| v != 0.0),
    }
}

fn vec3(value: &Value) -> Option<Vec3> {
    match value {
        Value::Vec3([x, y, z]) | Value::Vec4([x, y, z, _]) => Some(Vec3::new(*x, *y, *z)),
        _ => None,
    }
}

/// A hashed name as its text where the reader knew it, and its hash.
fn named(value: &Value) -> (String, u32) {
    match value {
        Value::Hash(h) => {
            let known = !h.raw.is_empty() && !h.raw.starts_with("hash_");
            (if known { h.raw.clone() } else { String::new() }, h.hash)
        }
        Value::String(text) => match text
            .strip_prefix("hash_")
            .filter(|hex| hex.len() == 8)
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
        {
            Some(hash) => (String::new(), hash),
            None if text.is_empty() => (String::new(), 0),
            None => (text.clone(), or_io::string_hash(text.as_bytes())),
        },
        other => (String::new(), number(other).map_or(0, |v| v as u32)),
    }
}

fn record(value: &Value) -> Option<&MetaInstance> {
    match value {
        Value::Struct(record) | Value::Pointer(Some(record)) => Some(record),
        _ => None,
    }
}

fn array(value: Option<&Value>) -> &[Value] {
    match value {
        Some(Value::Array(items)) => items,
        _ => &[],
    }
}

/// The first 32 bits of a flag set, stated as an array of words or as a bit set.
fn first_word(value: &Value) -> u32 {
    match value {
        Value::Array(words) => words.first().and_then(number).map_or(0, |v| v as u32),
        Value::Bitset { bits, .. } => *bits as u32,
        other => number(other).map_or(0, |v| v as u32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(type_name: &str, fields: Vec<(&str, Value)>) -> Value {
        let mut record = MetaInstance::new(type_name);
        for (name, value) in fields {
            record.set(name, value);
        }
        Value::Pointer(Some(Box::new(record)))
    }

    #[test]
    fn a_cut_read_without_names_reads_as_one_read_with_them() {
        let named = {
            let mut root = MetaInstance::new("rage__cutfCutsceneFile2");
            root.set("fTotalDuration", Value::Float(12.5));
            root.set(
                "pCutsceneObjects",
                Value::Array(vec![item(
                    "rage__cutfPedModelObject",
                    vec![
                        ("iObjectId", Value::Int(4)),
                        ("AnimStreamingBase", Value::UInt(0xE17C_2229)),
                    ],
                )]),
            );
            root
        };
        let hashed = {
            let mut root = MetaInstance::new(spelled("rage__cutfCutsceneFile2"));
            root.set(spelled("fTotalDuration"), Value::Float(12.5));
            root.set(
                spelled("pCutsceneObjects"),
                Value::Array(vec![item(
                    &spelled("rage__cutfPedModelObject"),
                    vec![
                        (spelled("iObjectId").as_str(), Value::Int(4)),
                        (
                            spelled("AnimStreamingBase").as_str(),
                            Value::UInt(0xE17C_2229),
                        ),
                    ],
                )]),
            );
            root
        };
        for root in [named, hashed] {
            let cut = Cutscene::from_meta(&root).expect("a cutscene");
            assert_eq!(cut.duration, 12.5);
            assert_eq!(cut.objects.len(), 1);
            assert_eq!(cut.objects[0].kind, ObjectKind::Ped);
            assert_eq!(cut.objects[0].id, 4);
            assert_eq!(cut.objects[0].anim_base, Some(0xE17C_2229));
        }
    }
}
