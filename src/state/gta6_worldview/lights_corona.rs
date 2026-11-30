//! The coronas of the placed lights about the camera, worked out as GTA VI works them out: a size
//! kept constant on the screen and an intensity that falls with the square of the distance along
//! the view, faded across a spot's cone and pulled toward the eye by the light's own bias.

use glam::Vec3;
use or_io::gta5::data::visual_settings::VisualSettings;
use or_io::gta6::map::light_ext::LightKind;
use or_renderer::world::light_math::corona_cone;
use or_renderer::{Corona, CoronaLook};

use super::lights_frame::{hour_strength, Lamp};

/// How a corona is sized and lit, as the install's visual settings state it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoronaReach {
    /// Whether a corona keeps its size on the screen, its intensity then falling with the distance squared.
    pub constant: bool,
    /// What a light's corona size and intensity are multiplied by, kept on the screen or not.
    pub size: f32,
    pub intensity: f32,
    /// The tangent of half the reference lens's angle, which a narrower lens grows a corona by where `fov_scaled`.
    pub reference_tan: f32,
    pub fov_scaled: bool,
    /// The distances along the view over which a light's bias comes in, and the least and most it pulls by.
    pub bias_ramp: [f32; 2],
    pub bias_range: [f32; 2],
    /// What every corona of the frame's own view is pulled by beside its light's bias.
    pub bias_added: f32,
    /// The most a corona's intensity is, where the settings hold it to one.
    pub most: Option<f32>,
    pub look: CoronaLook,
}

impl CoronaReach {
    /// As the install's visual settings state it, with the defaults the game takes for a setting it does not find.
    pub fn of(settings: &VisualSettings) -> Self {
        let get =
            |name: &str, default: f32| settings.get_f32(&format!("misc.coronas.{name}"), default);
        let constant = get("useConstantSizeOnScreen", 0.0) == 1.0;
        let (size, intensity) = match constant {
            true => (
                get("constantSizeScaleGlobal", 0.03),
                get("constantSizeIntensityGlobal", 100.0),
            ),
            false => (
                get("sizeScaleGlobal", 1.0),
                get("intensityScaleGlobal", 1.0),
            ),
        };
        let edge = get("screenEdgeMinDistForFade", 0.95);
        Self {
            constant,
            size,
            intensity,
            reference_tan: (get("referenceFOV", 50.0).to_radians() * 0.5).tan(),
            fov_scaled: get("useFOVScale", 1.0) == 1.0,
            bias_ramp: [
                get("zBias.nearScalingStartDist", 1.0),
                get("zBias.nearScalingEndDist", 2.0),
            ],
            bias_range: [get("zBias.min", 0.0), get("zBias.max", 1.0)],
            bias_added: get("zBias.additionalBias.Default", 0.0),
            // What passes the threshold the game draws again into its bloom, which this frame's own bloom stands for
            most: (get("renderExcessEnergyInBloom", 0.0) == 1.0)
                .then(|| get("bloomEnergyThreshold", 0.0)),
            look: CoronaLook {
                occlusion_share: get("occlusionSizeScale", 0.5),
                occlusion_pixels: get("occlusionSizeMax", 32.0),
                screen_edge: if edge < 0.0 { 0.0 } else { edge.min(1.0) },
            },
        }
    }
}

/// Where the camera stands and looks, and the tangent of half its lens's upright angle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub eye: Vec3,
    pub forward: Vec3,
    pub tan_half: f32,
}

/// The coronas of `lamps` lit at `hour`, seen from `view`, their radiance times `exposure`.
pub fn coronas<'a>(
    lamps: impl IntoIterator<Item = &'a Lamp>,
    view: &View,
    hour: f32,
    exposure: f32,
    reach: &CoronaReach,
) -> Vec<Corona> {
    let fov = match reach.constant && reach.fov_scaled && reach.reference_tan > 0.0 {
        true => view.tan_half / reach.reference_tan,
        false => 1.0,
    };
    let mut out = Vec::new();
    for lamp in lamps {
        let l = &lamp.light;
        let [size, intensity, bias] = l.corona;
        let lit = hour_strength(l.hours, hour);
        if !(size > 0.0 && intensity > 0.0 && lit > 0.0) {
            continue;
        }
        let position = Vec3::from(l.position);
        let toward = position - view.eye;
        let z = toward.dot(view.forward);
        if z <= 0.0 {
            continue;
        }
        // A spot's corona shows as the eye stands within its cones, and grows with them; the item's remap width is not known, and one leaves the cone weight as it is.
        let fade = match l.kind {
            LightKind::Spot => {
                let to_eye = -toward.normalize_or_zero();
                let cones = [l.cone_inner, l.cone_outer];
                corona_cone(Vec3::from(l.direction), to_eye, cones, 1.0).1
            }
            _ => 1.0,
        };
        let mut glow = intensity * reach.intensity * fade * lit;
        let mut side = size * reach.size * fade;
        side *= match reach.constant {
            true => fov * z,
            false => 0.5,
        };
        if reach.constant {
            glow /= z * z;
        }
        let ramp = ((z - reach.bias_ramp[0]) / (reach.bias_ramp[1] - reach.bias_ramp[0]).max(1e-3))
            .clamp(0.0, 1.0);
        // ⚠ Not `clamp`: the bounds are the install's own numbers, which may stand reversed.
        let held = (ramp * bias)
            .max(reach.bias_range[0])
            .min(reach.bias_range[1]);
        let pull = (held + reach.bias_added) / z;
        side -= side * pull;
        if let Some(most) = reach.most {
            glow = glow.min(most);
        }
        if side > 0.0 && glow > 0.0 {
            out.push(Corona {
                position: position - toward * pull,
                size: side,
                colour: Vec3::from(l.colour),
                intensity: glow * exposure,
            });
        }
    }
    out
}
