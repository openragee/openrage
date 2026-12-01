use glam::{Vec3, Vec4};

/// What lights a fog volume's colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FogLighting {
    /// The timecycle's fog brightness.
    #[default]
    FogHdr,
    /// The sun's colour and how far overhead it stands.
    Directional,
    None,
}

impl FogLighting {
    /// What the rule's `lighting_type` states; a number it does not know is the fog brightness.
    pub fn of(rule: u32) -> Self {
        match rule {
            1 => Self::Directional,
            2 => Self::None,
            _ => Self::FogHdr,
        }
    }
}

/// A sphere of fog the effect asks for: scaled and turned into an ellipsoid, `range` the radius before the scale.
#[derive(Debug, Clone, Copy)]
pub struct FogVolumeInfo {
    pub pos: Vec3,
    pub scale: Vec3,
    /// Euler angles about X, Y and Z, in radians.
    pub rotation: Vec3,
    pub range: f32,
    /// The tint, its alpha as the rule gives it.
    pub colour: Vec4,
    pub density: f32,
    /// How fast the fog thins towards the edge of the volume.
    pub falloff: f32,
    pub hdr_mult: f32,
    pub lighting: FogLighting,
    pub use_ground_fog_colour: bool,
    pub sort_with_particles: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct LightInfo {
    pub pos: Vec3,
    pub colour: Vec3,
    pub intensity: f32,
    pub range: f32,
    pub direction: Vec3,
    pub cone_half_angle: f32,
    pub falloff: f32,
    pub corona_size: f32,
}

#[derive(Debug, Clone, Copy)]
pub enum AudioEvent<'a> {
    Start { name: &'a str, pos: Vec3 },
    Stop { name: &'a str, pos: Vec3 },
    Recycle { name: &'a str, pos: Vec3 },
}

pub trait FogVolumeSink: Send + Sync + std::fmt::Debug {
    /// An update of the effects is about to add the volumes of its step, in place of the last one's.
    fn begin(&self) {}
    fn add_fog_volume(&self, info: FogVolumeInfo);
}
pub trait LightSink: Send + Sync + std::fmt::Debug {
    /// An update of the effects is about to add the lights of its step, in place of the last one's.
    fn begin(&self) {}
    fn add_light(&self, info: LightInfo);
}
pub trait AudioSink: Send + Sync + std::fmt::Debug {
    fn on_event(&self, event: AudioEvent<'_>);
}

#[derive(Clone, Copy)]
pub struct PtfxSinks<'a> {
    pub fog_volume: Option<&'a (dyn FogVolumeSink + 'a)>,
    pub light: Option<&'a (dyn LightSink + 'a)>,
    pub audio: Option<&'a (dyn AudioSink + 'a)>,
}

impl<'a> PtfxSinks<'a> {
    /// An update of the effects is about to add what it gives, in place of the last one's.
    pub fn begin(&self) {
        if let Some(light) = self.light {
            light.begin();
        }
        if let Some(fog) = self.fog_volume {
            fog.begin();
        }
    }

    pub const fn none() -> Self {
        Self {
            fog_volume: None,
            light: None,
            audio: None,
        }
    }
}

impl<'a> Default for PtfxSinks<'a> {
    fn default() -> Self {
        Self::none()
    }
}
