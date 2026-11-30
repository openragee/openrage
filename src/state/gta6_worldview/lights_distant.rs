//! The distant lights the frame draws as sprites: every light of the distant lists within its size
//! class's reach, beside the volume that may light around it, as GTA VI's distant light pass draws it.

use glam::Vec3;
use or_io::gta5::data::visual_settings::VisualSettings;
use or_renderer::game_shaders::distant_lights::SpriteLook;
use or_renderer::DistantLight;

use super::lights_lod::Distant;
use super::lights_vars::LightVars;

/// How far the distant lights of each size class (small, medium, large) are drawn, the distances they fade in over, what their stated intensity is multiplied by, and how a sprite is drawn; the default draws nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DistantReach {
    pub range: [f32; 3],
    pub near: [f32; 3],
    pub far: [f32; 3],
    pub gain: f32,
    pub look: SpriteLook,
}

impl DistantReach {
    /// As the install's visual settings state it, with the defaults the game takes for a setting it does not find; a range of nought, which draws no sprite, where they do not state one.
    pub fn of(settings: &VisualSettings) -> Self {
        let size = ["small", "medium", "large"];
        let class =
            |s: &str, what: &str| settings.get_f32(&format!("lodlight.distant.{s}.{what}"), 0.0);
        let get =
            |what: &str, default: f32| settings.get_f32(&format!("distantlights.{what}"), default);
        let cos = |what: &str, default: f32| get(what, default).to_radians().cos();
        Self {
            range: size.map(|s| class(s, "range")),
            near: size.map(|s| class(s, "fadeNear")),
            far: size.map(|s| class(s, "fadeFar")),
            gain: get("streetlight.HDRIntensity", 4.0),
            look: SpriteLook {
                coverage: get("lightScreenCoverage", 0.011_111),
                area: get("lightWorldArea", 0.1),
                // The settings state it a kilometre.
                extinction: get("transmittanceScale", 0.7) * 0.001,
                exposure: 1.0,
                offset: get("offsetAlongLightDirection", 0.0),
                cones: [
                    cos("fadeInnerAngleStart", 0.0),
                    cos("fadeOuterAngleStart", 180.0),
                    cos("fadeInnerAngleEnd", 0.0),
                    cos("fadeOuterAngleEnd", 180.0),
                ],
                cone_distances: [
                    get("angularFadeOutDistanceStart", 0.0),
                    get("angularFadeOutDistanceEnd", 1.0),
                ],
                twinkle: [
                    get("twinkleDistanceMin", 0.0),
                    get("twinkleDistanceMax", 1.0),
                    get("twinkleAmount", 0.0),
                ],
            },
        }
    }
}

/// The light types of a point and a spot in a distant list, the spot the one kind whose sprite shines one way: the only two the frame's list of distant lights takes.
const POINT: u8 = 1;
const SPOT: u8 = 2;
/// The flag that keeps a light out of that list.
const LEFT_OUT: u8 = 1;

/// The sprites of the distant lights `lists` hold, each list with its size class and the way each of its lights points where the map of its level-of-detail lights is read, seen from `eye`: the points and spots the frame's list takes, their stated intensity times the settings' gain and the frame's intensity of `vars`, their colour tinted and overridden by its set 0. A light drawn as a volume keeps its sprite: the volume lights what stands around it, the sprite is the glow of its source.
// ⚠ The list also takes a light by a per-object float and a state byte the viewer has neither of: every light is taken as powered and whole.
pub fn sprites<'a>(
    lists: impl IntoIterator<Item = (&'a [Distant], u16, Option<&'a [[f32; 3]]>)>,
    eye: Vec3,
    reach: &DistantReach,
    vars: &LightVars,
) -> Vec<DistantLight> {
    let set = &vars.sets[0];
    let gain = reach.gain * vars.intensity * set.intensity;
    if reach.gain <= 0.0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (list, category, directions) in lists {
        // The two lists stand one for one, or not at all.
        let directions = directions.filter(|d| d.len() == list.len());
        let c = usize::from(category).min(2);
        let (range, near, far) = (reach.range[c], reach.near[c], reach.far[c]);
        for (i, light) in list.iter().enumerate() {
            let position = Vec3::from(light.position);
            let distance = position.distance(eye);
            let kept = matches!(light.light_type, POINT | SPOT) && light.flags & LEFT_OUT == 0;
            if !kept || distance > range || light.intensity <= 0.0 {
                continue;
            }
            // The pass fades a light in by the square of how far it has come across its class's fade.
            let across = ((distance - near) / (far - near).max(1e-3)).clamp(0.0, 1.0);
            let fade = across * across;
            if fade <= 0.0 {
                continue;
            }
            let direction = match (light.light_type, directions) {
                (SPOT, Some(d)) => Vec3::from(d[i]).normalize_or_zero(),
                _ => Vec3::ZERO,
            };
            let base =
                Vec3::from(light.rgb.map(|c| f32::from(c) / 255.0)) * vars.lod_gain * set.tint;
            out.push(DistantLight {
                position,
                colour: base + (set.colour - base) * set.amount,
                strength: light.intensity * gain * fade,
                direction,
            });
        }
    }
    out
}
