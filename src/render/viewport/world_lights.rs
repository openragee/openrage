//! The lights a Shaded world of GTA V is lit by, gathered for a frame: the lights the models on the device carry, each on its entities, and the far lights of the maps the selection stands on, culled to what the camera's view can show and held to a cap.
//!
//! ⚠ Host code: it picks which lights a frame draws and hands each to the game's own pass for a light of its shape. What a light is, when it is lit and how it fades is `or_world_gta5::lights`.

use std::collections::HashSet;

use glam::{Mat4, Vec3};
use or_renderer::world::WorldLights;
use or_renderer::{CapsuleLight, Corona, CoronaLook, Frustum, PointLight, SpotLight};
use or_world::model::{Instances, Light, LightKind};
use or_world_gta5::lights::{self, CoronaScales, FrameLight, LitFor, ModelLight};
use or_world_gta5::profile::EntityWord;

/// The most lights a frame draws as volumes, the nearest kept: the game holds a frame to a number of its own, which no rule read states.
pub(super) const MOST_LIGHTS: usize = 1024;

/// The most glows a frame draws, the nearest kept.
pub(super) const MOST_GLOWS: usize = 1024;

/// What the day and the install's settings give a frame's lights.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::render::viewport) struct LitBy {
    /// The hours of the day.
    pub clock: f32,
    /// What the time cycle scales the reach of a light out of doors by.
    pub falloff_multiplier: f32,
    pub coronas: CoronaScales,
}

impl LitBy {
    /// What `get` reads of the time cycle at `clock` hours and `setting` of the install's visual settings, each at one where it states none.
    pub fn of(
        clock: f32,
        get: &dyn Fn(&str, f32) -> f32,
        setting: &dyn Fn(&str, f32) -> f32,
    ) -> Self {
        Self {
            clock,
            falloff_multiplier: get(lights::FALLOFF_MULTIPLIER, 1.0),
            coronas: CoronaScales {
                sprite_size: get(lights::SPRITE_SIZE, 1.0),
                sprite_brightness: get(lights::SPRITE_BRIGHTNESS, 1.0),
                size: setting(lights::CORONA_SIZE_SCALE, 1.0),
                intensity: setting(lights::CORONA_INTENSITY_SCALE, 1.0),
            },
        }
    }
}

impl LitBy {
    /// A number that changes with anything a frame's lights are worked out from.
    pub fn stamp(&self) -> u64 {
        let scales = &self.coronas;
        let numbers = [
            self.clock,
            self.falloff_multiplier,
            scales.sprite_size,
            scales.sprite_brightness,
            scales.size,
            scales.intensity,
        ];
        numbers
            .iter()
            .fold(0xcbf2_9ce4_8422_2325, |stamp: u64, number| {
                (stamp ^ u64::from(number.to_bits())).wrapping_mul(0x0100_0000_01b3)
            })
    }
}

/// What the last Shaded frame of a world was lit by.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LightsDrawn {
    /// Lights of models that are lit and seen, and far lights of maps that are.
    pub of_models: usize,
    pub far: usize,
    /// Far lights left out because a light of a model on the device has their number.
    pub given_way: usize,
    /// Lights drawn as volumes by the game's passes, and those left out past [`MOST_LIGHTS`].
    pub drawn: usize,
    pub past_the_cap: usize,
    /// Glows drawn about the sources of lights.
    pub glows: usize,
}

/// How the game's corona pass is told to read the depth about a glow and to fade it at the screen's edge.
// ⚠ The install's settings state none of the three: the depth is read at a glow's middle alone, and no glow fades at the edge.
const GLOW_LOOK: CoronaLook = CoronaLook {
    occlusion_share: 0.0,
    occlusion_pixels: 0.0,
    screen_edge: 1.0,
};

/// The lights a model carries, and the box they are matched against a map's far lights by.
pub(super) type Carried<'a> = (&'a [ModelLight], Option<(Vec3, Vec3)>);

/// The lights of a frame of `instances` seen through `seen` from `eye`, lit by `lit_by`: `carried` gives the lights the model of an instance carries with their box, and `far` the far lights of the maps.
pub(super) fn gathered<'a>(
    instances: &Instances,
    carried: &dyn Fn(u32) -> Option<Carried<'a>>,
    far: &mut dyn Iterator<Item = &[Light]>,
    lit_by: &LitBy,
    (seen, eye): (&Frustum, Vec3),
) -> (WorldLights, LightsDrawn) {
    let lit_for = LitFor {
        eye,
        clock: lit_by.clock,
        falloff_multiplier: lit_by.falloff_multiplier,
        coronas: lit_by.coronas,
    };
    let width = instances.width();
    let (mut streamed, mut lit): (Vec<u32>, Vec<FrameLight>) = (Vec::new(), Vec::new());
    for (place, model) in instances.model.iter().enumerate() {
        let Some(of) = carried(*model).filter(|(lights, _)| !lights.is_empty()) else {
            continue;
        };
        let [x, y, z] = instances.rows[place];
        let to_world = Mat4::from_cols_array_2d(&[x, y, z, [0.0, 0.0, 0.0, 1.0]]).transpose();
        let word = instances
            .words
            .get(place * width + or_world_gta5::WORDS - 1);
        let within = word.is_some_and(|word| EntityWord::of(*word).interior);
        let on = (&to_world, instances.fade[place].abs(), !within);
        lights::entity_lights(of, on, &lit_for, &mut streamed, &mut lit);
    }
    let mut drawn = LightsDrawn {
        of_models: lit.len(),
        ..LightsDrawn::default()
    };
    let streamed: HashSet<u32> = streamed.into_iter().collect();
    for stated in far {
        drawn.given_way += lights::far_lights(stated, &lit_for, &streamed, &mut lit);
    }
    drawn.far = lit.len() - drawn.of_models;
    // What the view cannot show lights nothing in it; the nearest are kept.
    lit.retain(|light| seen.sees_sphere(light.position, light.reach));
    lit.sort_by(|a, b| {
        let away = |light: &FrameLight| light.position.distance_squared(eye);
        away(a).total_cmp(&away(b))
    });
    drawn.past_the_cap = lit.len().saturating_sub(MOST_LIGHTS);
    let mut out = WorldLights::default();
    let mut glows = Vec::new();
    for light in &lit {
        if let Some((size, intensity)) = light.corona.filter(|_| glows.len() < MOST_GLOWS) {
            glows.push(Corona {
                position: light.position,
                size,
                colour: Vec3::from(light.colour),
                intensity,
            });
        }
    }
    for light in lit.iter().take(MOST_LIGHTS) {
        let (position, colour) = (light.position, Vec3::from(light.colour));
        let (intensity, radius, falloff) = (light.intensity, light.reach, light.exponent);
        match light.kind {
            LightKind::Point => out.points.push(PointLight {
                position,
                colour,
                intensity,
                radius,
                falloff,
            }),
            LightKind::Spot { inner, outer } => out.spots.push(SpotLight {
                position,
                direction: light.direction,
                colour,
                intensity,
                radius,
                falloff,
                outer_degrees: outer.to_degrees(),
                inner_degrees: inner.to_degrees(),
            }),
            LightKind::Capsule { length } => out.capsules.push(CapsuleLight {
                position,
                direction: light.direction,
                length,
                colour,
                intensity,
                radius,
                falloff,
            }),
        }
    }
    drawn.drawn = out.points.len() + out.spots.len() + out.capsules.len();
    drawn.glows = glows.len();
    out.coronas = (!glows.is_empty()).then_some((GLOW_LOOK, glows));
    (out, drawn)
}

impl super::RenderBridge {
    /// What the last Shaded frame of the world was lit by; none where it is not drawn by the game's shaders.
    pub fn world_lights_drawn(&self) -> Option<LightsDrawn> {
        self.world_shaded().then_some(self.world.lights_drawn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use or_world::model::{AssetKey, Instance};

    /// A lamp of every hour of the night, a point of 6 that reaches 10 m, with a glow.
    fn lamp(kind: LightKind) -> ModelLight {
        let night = (0..24).filter(|hour| !(6..20).contains(hour));
        ModelLight {
            kind,
            position: Vec3::new(0.0, 0.0, 4.0),
            direction: Vec3::NEG_Z,
            colour: [1.0, 0.5, 0.25],
            intensity: 6.0,
            falloff: 10.0,
            exponent: 2.0,
            hours: night.fold(0u32, |bits, hour| bits | 1 << hour),
            flags: 0,
            flashiness: 0,
            cutoff: 0,
            corona_size: 0.4,
            corona_intensity: 0.5,
        }
    }

    fn lit_by(clock: f32) -> LitBy {
        LitBy::of(clock, &|_, default| default, &|_, default| default)
    }

    /// A camera at the origin that looks along +Y.
    fn view() -> (Frustum, Vec3) {
        let eye = Vec3::ZERO;
        let looks = Mat4::look_at_rh(eye, Vec3::Y, Vec3::Z);
        let lens = Mat4::perspective_rh(1.0, 1.0, 0.1, 5000.0);
        (Frustum::of(lens * looks), eye)
    }

    /// Entities of the model 0, one at each of `at`, out of doors and whole.
    fn entities(at: &[Vec3]) -> Instances {
        let mut instances = Instances::of_width(or_world_gta5::WORDS);
        for (place, at) in at.iter().enumerate() {
            instances.push(Instance {
                node: (0, place as u32),
                model: AssetKey(7),
                rows: [
                    [1.0, 0.0, 0.0, at.x],
                    [0.0, 1.0, 0.0, at.y],
                    [0.0, 0.0, 1.0, at.z],
                ],
                sphere: [at.x, at.y, at.z, 1.0],
                fade: 1.0,
                words: &[7, 0, EntityWord::UNSTATED.packed()],
            });
        }
        instances
    }

    #[test]
    fn a_lamp_is_handed_to_the_pass_of_its_shape_at_its_hours_where_the_view_can_show_it() {
        let (seen, eye) = view();
        let of = (Vec3::splat(-1.0), Vec3::splat(1.0));
        let ahead = Vec3::new(0.0, 30.0, 0.0);
        let behind = Vec3::new(0.0, -300.0, 0.0);
        let frame = |kind: LightKind, clock: f32, at: &[Vec3]| {
            let lamps = [lamp(kind)];
            let carried = |_: u32| Some((&lamps[..], Some(of)));
            let instances = entities(at);
            gathered(
                &instances,
                &carried,
                &mut std::iter::empty(),
                &lit_by(clock),
                (&seen, eye),
            )
        };
        // At midnight a lamp ahead of the camera is a light of the point pass, where its entity puts it, with its glow.
        let (lights, drawn) = frame(LightKind::Point, 0.0, &[ahead]);
        assert_eq!(lights.points.len(), 1);
        let point = lights.points[0];
        assert_eq!(point.position, Vec3::new(0.0, 30.0, 4.0));
        assert_eq!(
            (point.intensity, point.radius, point.falloff),
            (6.0, 10.0, 2.0)
        );
        assert_eq!(point.colour, Vec3::new(1.0, 0.5, 0.25));
        let (look, glows) = lights.coronas.as_ref().expect("its glow");
        assert_eq!((*look, glows.len()), (GLOW_LOOK, 1));
        assert_eq!((glows[0].size, glows[0].intensity), (1.0, 3.0));
        assert_eq!((drawn.of_models, drawn.drawn, drawn.glows), (1, 1, 1));
        // At noon it is not lit, and nothing is handed.
        let (lights, drawn) = frame(LightKind::Point, 12.0, &[ahead]);
        assert_eq!((lights, drawn), Default::default());
        // One behind the camera, further than it reaches, lights nothing in view: it is counted as lit and not drawn.
        let (lights, drawn) = frame(LightKind::Point, 0.0, &[ahead, behind]);
        assert_eq!(
            (lights.points.len(), drawn.of_models, drawn.drawn),
            (1, 2, 1)
        );
        // A cone goes to the spot pass with its two half angles in degrees, and a segment to the capsule pass with its length.
        let cone = LightKind::Spot {
            inner: 30f32.to_radians(),
            outer: 60f32.to_radians(),
        };
        let (lights, _) = frame(cone, 0.0, &[ahead]);
        let spot = lights.spots[0];
        assert!(
            (spot.inner_degrees - 30.0).abs() < 1e-3 && (spot.outer_degrees - 60.0).abs() < 1e-3
        );
        assert_eq!(spot.direction, Vec3::NEG_Z);
        let (lights, _) = frame(LightKind::Capsule { length: 3.0 }, 0.0, &[ahead]);
        assert_eq!(lights.capsules[0].length, 3.0);
        assert!(lights.points.is_empty() && lights.spots.is_empty());
    }

    #[test]
    fn a_far_light_gives_way_to_a_lamp_of_its_number_and_the_nearest_lights_are_kept_past_the_cap()
    {
        let (seen, eye) = view();
        let of = (Vec3::splat(-1.0), Vec3::splat(1.0));
        let ahead = Vec3::new(0.0, 30.0, 0.0);
        let lamps = [lamp(LightKind::Point)];
        let carried = |_: u32| Some((&lamps[..], Some(of)));
        let id = lights::light_id(lights::world_box(of, &Mat4::from_translation(ahead)), 0);
        let far = |id: u32, at: Vec3| Light {
            kind: LightKind::Point,
            position: at,
            direction: Vec3::NEG_Z,
            colour: [1.0; 3],
            intensity: 2.0,
            range: 8.0,
            fade: lights::far_fade(2),
            hours: lights::HOURS,
            exponent: 1.0,
            corona: 0.0,
            id,
        };
        let stated = [far(id, ahead), far(id ^ 1, ahead + Vec3::X * 20.0)];
        let instances = entities(&[ahead]);
        let mut maps = [&stated[..]].into_iter();
        let (lights, drawn) = gathered(&instances, &carried, &mut maps, &lit_by(0.0), (&seen, eye));
        // The lamp, and the far light of another number: the one of the lamp's number gives way.
        assert_eq!((drawn.of_models, drawn.far, drawn.given_way), (1, 1, 1));
        assert_eq!(lights.points.len(), 2);
        // With no lamp on the device both far lights are drawn.
        let none = |_: u32| None;
        let mut maps = [&stated[..]].into_iter();
        let bare = Instances::of_width(or_world_gta5::WORDS);
        let (lights, drawn) = gathered(&bare, &none, &mut maps, &lit_by(0.0), (&seen, eye));
        assert_eq!((lights.points.len(), drawn.given_way), (2, 0));
        // More than the cap: the nearest are drawn, and the rest counted.
        let many: Vec<Light> = (0..MOST_LIGHTS as u32 + 10)
            .map(|k| far(1000 + k, Vec3::new(0.0, 20.0 + k as f32 * 0.5, 0.0)))
            .collect();
        let mut maps = [&many[..]].into_iter();
        let (lights, drawn) = gathered(&bare, &none, &mut maps, &lit_by(0.0), (&seen, eye));
        assert_eq!((lights.points.len(), drawn.past_the_cap), (MOST_LIGHTS, 10));
        let furthest = lights.points.iter().map(|light| light.position.y);
        assert_eq!(
            furthest.fold(0.0, f32::max),
            20.0 + (MOST_LIGHTS as f32 - 1.0) * 0.5
        );
    }
}
