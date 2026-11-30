//! The lights and the fog the effects of the last update gave, as what the renderer draws in the air of Shaded.

use or_renderer::{FogLight, FogVolume, PointLight, SpotLight, ViewportRenderer};
use or_simulation::sinks::{FogLighting, FogVolumeInfo, LightInfo};

use crate::state::sinks::EditorSinks;

/// The volume the renderer draws for what an effect asked for.
pub fn volume_of(info: &FogVolumeInfo) -> FogVolume {
    FogVolume {
        position: info.pos,
        scale: info.scale,
        rotation: info.rotation,
        range: info.range,
        density: info.density,
        falloff: info.falloff,
        tint: info.colour.truncate(),
        hdr_mult: info.hdr_mult,
        light: match info.lighting {
            FogLighting::FogHdr => FogLight::DayFog,
            FogLighting::Directional => FogLight::Sun,
            FogLighting::None => FogLight::None,
        },
        ground_tint: info.use_ground_fog_colour,
    }
}

/// The lights that shine all round and the ones that shine in a cone, of what the effects gave: a light with an axis and an angle is a cone, and one without reaches no way.
pub fn lights_of(infos: Vec<LightInfo>) -> (Vec<PointLight>, Vec<SpotLight>) {
    let (mut points, mut spots) = (Vec::new(), Vec::new());
    for light in infos.into_iter().filter(|light| light.range > 0.0) {
        if light.cone_half_angle > 0.0 && light.direction != glam::Vec3::ZERO {
            spots.push(SpotLight {
                position: light.pos,
                direction: light.direction,
                colour: light.colour,
                intensity: light.intensity,
                radius: light.range,
                falloff: light.falloff,
                outer_degrees: light.cone_half_angle,
                inner_degrees: 0.0,
            });
        } else {
            points.push(PointLight {
                position: light.pos,
                colour: light.colour,
                intensity: light.intensity,
                radius: light.range,
                falloff: light.falloff,
            });
        }
    }
    (points, spots)
}

/// Give the renderer the lights and the fog of the last update that ran.
pub fn give(renderer: &mut ViewportRenderer, sinks: &EditorSinks) {
    let (points, spots) = lights_of(sinks.lights.lights());
    renderer.set_point_lights(points);
    renderer.set_spot_lights(spots);
    renderer.set_fog_volumes(sinks.fog.volumes().iter().map(volume_of).collect());
}

/// Leave the air of Shaded empty.
pub fn clear(renderer: &mut ViewportRenderer) {
    renderer.set_point_lights(Vec::new());
    renderer.set_spot_lights(Vec::new());
    renderer.set_fog_volumes(Vec::new());
}
