//! The lights of a GTA V world as the game's light passes are given them: the lights a model carries, the rules a light is lit, faded and matched by, and what the bytes of a map's far lights count in.
//!
//! ⚠ What a light's flags say (indoors or out, a glow alone, a plane that cuts it), its flashing, and the lights an archetype's own file gives it are read by nothing here: every light a model carries is steady and lights all round its shape.

use glam::{Affine3A, Mat4, Quat, Vec3};
use or_io::gta5::{CLightAttr, CrSkeletonData};
use or_world::model::LightKind;

/// The numbers `light_type` names a light's shape by.
const POINT: u8 = 1;
const SPOT: u8 = 2;
const CAPSULE: u8 = 4;

/// One light a model carries, in the model's own space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelLight {
    pub kind: LightKind,
    /// Where it stands, its bone's place at rest taken in.
    pub position: Vec3,
    /// The way it shines, a unit vector; unread for a point.
    pub direction: Vec3,
    /// Red, green and blue, each a byte over the most it holds, before its intensity.
    pub colour: [f32; 3],
    pub intensity: f32,
    /// How far it lights, in metres, before what the time cycle scales it by.
    pub falloff: f32,
    /// How fast it fades out to that distance.
    pub exponent: f32,
    /// The hours it is lit in, a bit an hour, bit 0 for midnight.
    pub hours: u32,
    /// `flags`, as the one word the file states.
    pub flags: u32,
    pub flashiness: u8,
    /// How far from the eye its light is cut off, in metres; nought where it states none.
    pub cutoff: u8,
    /// The size of the glow about its source, and how bright that is before the light's intensity.
    pub corona_size: f32,
    pub corona_intensity: f32,
}

/// Where each bone of `skeleton` stands at rest in its model, by the tag a light names it by.
fn bones_at_rest(skeleton: &CrSkeletonData) -> Vec<(u16, Affine3A)> {
    let mut placed: Vec<Affine3A> = Vec::with_capacity(skeleton.bones.len());
    for bone in &skeleton.bones {
        let (r, t, s) = (&bone.rotation, &bone.translation, &bone.scale);
        let own = Affine3A::from_scale_rotation_translation(
            Vec3::new(s.x, s.y, s.z),
            Quat::from_xyzw(r.x, r.y, r.z, r.w).normalize(),
            Vec3::new(t.x, t.y, t.z),
        );
        // A bone follows its parent in the file, so the parent is placed already; a root has none.
        let parent = usize::try_from(bone.parent_index).ok();
        let under = parent.and_then(|at| placed.get(at)).copied();
        placed.push(under.map_or(own, |under| under * own));
    }
    let tags = skeleton.bones.iter().map(|bone| bone.bone_id);
    tags.zip(placed).collect()
}

/// The lights `stated` are, each where its bone of `skeleton` stands at rest; one of no shape the game names is left out.
pub fn model_lights(stated: &[CLightAttr], skeleton: Option<&CrSkeletonData>) -> Vec<ModelLight> {
    let bones = skeleton.map(bones_at_rest).unwrap_or_default();
    let lights = stated.iter().filter_map(|light| {
        let kind = match light.light_type {
            POINT => LightKind::Point,
            SPOT => LightKind::Spot {
                inner: light.cone_inner_angle.to_radians(),
                outer: light.cone_outer_angle.to_radians(),
            },
            CAPSULE => LightKind::Capsule {
                length: light.extents.x,
            },
            _ => return None,
        };
        let tag = u16::try_from(light.bone_tag).ok();
        let bone = tag.and_then(|tag| bones.iter().find(|(of, _)| *of == tag));
        let at = bone.map_or(Affine3A::IDENTITY, |(_, at)| *at);
        let vector = |v: &or_io::gta5::VectorData| Vec3::new(v.x, v.y, v.z);
        let byte = |byte: u8| f32::from(byte) / 255.0;
        Some(ModelLight {
            kind,
            position: at.transform_point3(vector(&light.position)),
            direction: (at.transform_vector3(vector(&light.direction))).normalize_or_zero(),
            colour: [
                byte(light.colour.red),
                byte(light.colour.green),
                byte(light.colour.blue),
            ],
            intensity: light.intensity,
            falloff: light.falloff,
            exponent: light.falloff_exponent,
            hours: light.time_flags & HOURS,
            flags: light.flags,
            flashiness: light.flashiness,
            cutoff: light.light_fade_distance,
            corona_size: light.corona_size,
            corona_intensity: light.corona_intensity,
        })
    });
    lights.collect()
}

/// The hours of a light's time flags, a bit an hour.
pub const HOURS: u32 = (1 << 24) - 1;

/// How far a light whose hours are the bits `hours` is on at `clock` hours of the day, from nought to one: on through each hour whose bit is set, and over the last minute of an hour moving to what the next hour's bit says.
pub fn lit_at(hours: u32, clock: f32) -> f32 {
    let clock = clock.rem_euclid(24.0);
    let hour = clock.floor() as u32 % 24;
    let on = |hour: u32| f32::from(u8::from(hours >> (hour % 24) & 1 != 0));
    let turning = ((clock - clock.floor()) * 60.0 - 59.0).clamp(0.0, 1.0);
    on(hour) + (on(hour + 1) - on(hour)) * turning
}

/// How far from the eye a light that states no cutoff is cut off, in metres: what the visual settings give where they state none, and the Legacy install's file states none.
pub const CUTOFF_UNSTATED: f32 = 1000.0;
/// The metres short of its cutoff a light fades out over.
pub const CUTOFF_BAND: f32 = 10.0;

/// How much of a light whose cutoff byte is `stated` an eye `distance` metres away sees: whole until [`CUTOFF_BAND`] short of the cutoff, and gone at it.
pub fn cutoff_fade(stated: u8, distance: f32) -> f32 {
    let cutoff = match stated {
        0 => CUTOFF_UNSTATED,
        stated => f32::from(stated),
    };
    ((cutoff - distance) / CUTOFF_BAND).clamp(0.0, 1.0)
}

/// The variable of the time cycle that scales how far a light out of doors reaches.
pub const FALLOFF_MULTIPLIER: &str = "light_falloff_mult";

/// How far a light of the falloff `falloff` reaches where the cycle's multiplier is `multiplier`: scaled out of doors, and its own within.
pub fn reach(falloff: f32, multiplier: f32, out_of_doors: bool) -> f32 {
    match out_of_doors {
        true => falloff * multiplier,
        false => falloff,
    }
}

/// The variables of the time cycle and the visual settings a glow about a light's source is scaled by.
pub const SPRITE_SIZE: &str = "sprite_size";
pub const SPRITE_BRIGHTNESS: &str = "sprite_brightness";
pub const CORONA_SIZE_SCALE: &str = "misc.coronas.sizeScaleGlobal";
pub const CORONA_INTENSITY_SCALE: &str = "misc.coronas.intensityScaleGlobal";

/// How many times its stated size a glow is drawn at.
pub const CORONA_SIZE: f32 = 2.5;

/// What the day and the settings scale every glow by.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoronaScales {
    /// [`SPRITE_SIZE`] and [`SPRITE_BRIGHTNESS`].
    pub sprite_size: f32,
    pub sprite_brightness: f32,
    /// [`CORONA_SIZE_SCALE`] and [`CORONA_INTENSITY_SCALE`].
    pub size: f32,
    pub intensity: f32,
}

/// The size and the brightness of the glow about a light of the intensity `intensity` that states a glow of `stated` (its size, then its brightness), seen `fade` of the way in: the size [`CORONA_SIZE`] times the stated one, and the brightness the stated one times the light's, each by what the day and the settings scale it by.
pub fn corona(stated: (f32, f32), intensity: f32, fade: f32, scales: &CoronaScales) -> (f32, f32) {
    let size = stated.0 * CORONA_SIZE * scales.sprite_size * scales.size;
    let brightness = stated.1 * intensity * scales.sprite_brightness * fade * scales.intensity;
    (size, brightness)
}

/// What a byte of a far light counts in: its intensity, the half angles of its cone in degrees, the length of its capsule in metres, and the brightness of its glow.
pub const FAR_INTENSITY: f32 = 48.0 / 255.0;
pub const FAR_CONE_DEGREES: f32 = 180.0 / 255.0;
pub const FAR_CAPSULE: f32 = 140.0 / 255.0;
pub const FAR_CORONA: f32 = 32.0 / 255.0;

/// How far from the eye a far light of each category is drawn, small, medium and large, in metres: what the visual settings give where they state none, and the Legacy install's file states none.
pub const FAR_RANGES: [f32; 3] = [150.0, 450.0, 1250.0];
/// The metres short of its range a far light fades out over.
pub const FAR_FADE: f32 = 50.0;

/// How far from the eye a far light of the category `category` is whole, and how far gone; one of a category past the last is of the last.
pub fn far_fade(category: u32) -> (f32, f32) {
    let range = FAR_RANGES[(category as usize).min(FAR_RANGES.len() - 1)];
    (range - FAR_FADE, range)
}

/// The hours of the day between which the game holds no far light.
pub const FAR_UNHELD: (f32, f32) = (7.0, 19.0);

/// Whether the game holds its far lights at `clock` hours of the day.
pub fn far_lights_held(clock: f32) -> bool {
    let clock = clock.rem_euclid(24.0);
    !(FAR_UNHELD.0..FAR_UNHELD.1).contains(&clock)
}

/// What a frame's lights are worked out for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LitFor {
    pub eye: Vec3,
    /// The hours of the day.
    pub clock: f32,
    /// [`FALLOFF_MULTIPLIER`] of the day.
    pub falloff_multiplier: f32,
    pub coronas: CoronaScales,
}

/// One light of a frame, as an eye sees it at a moment of the day.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameLight {
    pub kind: LightKind,
    pub position: Vec3,
    pub direction: Vec3,
    pub colour: [f32; 3],
    /// What its hours, its cutoff and its entity's fade leave of its intensity.
    pub intensity: f32,
    pub reach: f32,
    pub exponent: f32,
    /// The size and the brightness of the glow about its source, where it has one.
    pub corona: Option<(f32, f32)>,
    /// What it is matched by: [`light_id`] for a model's, the number a far light states.
    pub id: u32,
}

/// The lights `lights` of a model on an entity that stands at `to_world` and is `alpha` opaque, each with the number it is matched by, which `streamed` takes whether the light is lit or not; those an eye sees lit go to `out`.
pub fn entity_lights(
    (lights, light_box): (&[ModelLight], Option<(Vec3, Vec3)>),
    (to_world, alpha, out_of_doors): (&Mat4, f32, bool),
    lit_for: &LitFor,
    streamed: &mut Vec<u32>,
    out: &mut Vec<FrameLight>,
) {
    let of = light_box.map(|of| world_box(of, to_world));
    for (index, light) in lights.iter().enumerate() {
        let id = of.map_or(0, |of| light_id(of, index as u32));
        streamed.push(id);
        let position = to_world.transform_point3(light.position);
        let seen = cutoff_fade(light.cutoff, position.distance(lit_for.eye));
        let fade = lit_at(light.hours, lit_for.clock) * seen * alpha.clamp(0.0, 1.0);
        if fade <= 0.0 || light.intensity <= 0.0 {
            continue;
        }
        let stated = (light.corona_size, light.corona_intensity);
        let glow = corona(stated, light.intensity, fade, &lit_for.coronas);
        out.push(FrameLight {
            kind: light.kind,
            position,
            direction: to_world
                .transform_vector3(light.direction)
                .normalize_or_zero(),
            colour: light.colour,
            intensity: light.intensity * fade,
            reach: reach(light.falloff, lit_for.falloff_multiplier, out_of_doors),
            exponent: light.exponent,
            corona: Some(glow).filter(|(size, brightness)| *size > 0.0 && *brightness > 0.0),
            id,
        });
    }
}

/// The far lights `stated` of a map an eye sees lit, added to `out`: none while the game holds none, and none whose number is among `streamed`, the lights of the models on the device, which stand in its place. How many were left out for a streamed light.
pub fn far_lights(
    stated: &[or_world::model::Light],
    lit_for: &LitFor,
    streamed: &std::collections::HashSet<u32>,
    out: &mut Vec<FrameLight>,
) -> usize {
    if !far_lights_held(lit_for.clock) {
        return 0;
    }
    let mut matched = 0;
    for light in stated {
        let (whole, gone) = light.fade;
        let away = light.position.distance(lit_for.eye);
        let seen = ((gone - away) / (gone - whole).max(f32::EPSILON)).clamp(0.0, 1.0);
        let fade = lit_at(light.hours, lit_for.clock) * seen;
        if fade <= 0.0 || light.intensity <= 0.0 {
            continue;
        }
        if light.id != 0 && streamed.contains(&light.id) {
            matched += 1;
            continue;
        }
        out.push(FrameLight {
            kind: light.kind,
            position: light.position,
            direction: light.direction,
            colour: light.colour,
            intensity: light.intensity * fade,
            // ⚠ A far light is out of doors, and is scaled as a model's light there is: inferred, no rule read states it.
            reach: reach(light.range, lit_for.falloff_multiplier, true),
            exponent: light.exponent,
            // ⚠ A far light states how bright its glow is and no size for it: none is drawn.
            corona: None,
            id: light.id,
        });
    }
    matched
}

/// The box that holds the box from `min` to `max` once `to_world` has placed it.
pub fn world_box((min, max): (Vec3, Vec3), to_world: &Mat4) -> (Vec3, Vec3) {
    let corners = (0..8).map(|corner| {
        let pick = |bit: u32, low: f32, high: f32| match corner >> bit & 1 {
            0 => low,
            _ => high,
        };
        to_world.transform_point3(Vec3::new(
            pick(0, min.x, max.x),
            pick(1, min.y, max.y),
            pick(2, min.z, max.z),
        ))
    });
    corners.fold(
        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
        |(low, high), corner| (low.min(corner), high.max(corner)),
    )
}

/// The number a far light is matched by against the light `index` of a model whose entity's box in the world is `of`: a hash of the box's corners in tenths of a metre, each cut to a whole number, and of the light's place among its model's.
// ⚠ The game counts a light's place after the extensions its archetype states, which the index does not keep: a light of an archetype that states any is given another number here, and is not matched.
pub fn light_id((min, max): (Vec3, Vec3), index: u32) -> u32 {
    let tenths = |metres: f32| (metres * 10.0) as i32 as u32;
    let words = [
        tenths(min.x),
        tenths(min.y),
        tenths(min.z),
        tenths(max.x),
        tenths(max.y),
        tenths(max.z),
        index,
    ];
    hash_of_words(&words)
}

/// Bob Jenkins's `lookup3` hash of a run of words, from a seed of nought.
fn hash_of_words(words: &[u32]) -> u32 {
    let start = 0xdead_beef_u32.wrapping_add((words.len() as u32) << 2);
    let (mut a, mut b, mut c) = (start, start, start);
    let mut rest = words;
    while rest.len() > 3 {
        a = a.wrapping_add(rest[0]);
        b = b.wrapping_add(rest[1]);
        c = c.wrapping_add(rest[2]);
        a = a.wrapping_sub(c) ^ c.rotate_left(4);
        c = c.wrapping_add(b);
        b = b.wrapping_sub(a) ^ a.rotate_left(6);
        a = a.wrapping_add(c);
        c = c.wrapping_sub(b) ^ b.rotate_left(8);
        b = b.wrapping_add(a);
        a = a.wrapping_sub(c) ^ c.rotate_left(16);
        c = c.wrapping_add(b);
        b = b.wrapping_sub(a) ^ a.rotate_left(19);
        a = a.wrapping_add(c);
        c = c.wrapping_sub(b) ^ b.rotate_left(4);
        b = b.wrapping_add(a);
        rest = &rest[3..];
    }
    if rest.is_empty() {
        return c;
    }
    if rest.len() == 3 {
        c = c.wrapping_add(rest[2]);
    }
    if rest.len() >= 2 {
        b = b.wrapping_add(rest[1]);
    }
    a = a.wrapping_add(rest[0]);
    c = (c ^ b).wrapping_sub(b.rotate_left(14));
    a = (a ^ c).wrapping_sub(c.rotate_left(11));
    b = (b ^ a).wrapping_sub(a.rotate_left(25));
    c = (c ^ b).wrapping_sub(b.rotate_left(16));
    a = (a ^ c).wrapping_sub(c.rotate_left(4));
    b = (b ^ a).wrapping_sub(a.rotate_left(14));
    (c ^ b).wrapping_sub(b.rotate_left(24))
}

#[cfg(test)]
mod tests {
    use super::*;

    // ⚠ These hold the code to the rules as the feed notes give them, in other words than the code's: none of them holds the code to the game.

    #[test]
    fn a_light_is_on_through_the_hours_its_bits_state_and_turns_over_the_last_minute_of_an_hour() {
        // On from eight in the evening to six in the morning.
        let night = (0..24).filter(|hour| !(6..20).contains(hour));
        let hours = night.fold(0u32, |bits, hour| bits | 1 << hour);
        for hour in 0..24u32 {
            let on = !(6..20).contains(&hour);
            // Through the hour, up to its last minute, the light is what its bit says.
            for minutes in [0.0, 30.0, 58.9] {
                let clock = hour as f32 + minutes / 60.0;
                assert_eq!(lit_at(hours, clock), f32::from(u8::from(on)), "{clock}");
            }
        }
        // The last minute before six it goes out, and the last minute before eight in the evening it comes on: half way at the half minute.
        let half_past = |hour: f32| hour + 59.5 / 60.0;
        assert!((lit_at(hours, half_past(5.0)) - 0.5).abs() < 1e-3);
        assert!((lit_at(hours, half_past(19.0)) - 0.5).abs() < 1e-3);
        // Midnight is the next hour of the last, and a clock past the day's end is the day's own.
        assert!(lit_at(1, half_past(23.0)) > 0.4);
        assert_eq!(lit_at(hours, 24.0 + 3.0), lit_at(hours, 3.0));
        // A light of every hour never turns.
        assert_eq!(lit_at(HOURS, half_past(11.0)), 1.0);
    }

    #[test]
    fn a_light_is_cut_off_over_the_ten_metres_before_its_cutoff_and_at_a_thousand_where_it_states_none(
    ) {
        // Stated: gone at the byte's metres, whole ten short of them.
        for (distance, seen) in [
            (0.0, 1.0),
            (70.0, 1.0),
            (75.0, 0.5),
            (80.0, 0.0),
            (90.0, 0.0),
        ] {
            assert_eq!(cutoff_fade(80, distance), seen, "{distance}");
        }
        // Unstated: the settings' thousand metres.
        for (distance, seen) in [(900.0, 1.0), (995.0, 0.5), (1000.0, 0.0)] {
            assert_eq!(cutoff_fade(0, distance), seen, "{distance}");
        }
    }

    #[test]
    fn a_light_reaches_its_falloff_times_the_cycles_multiplier_out_of_doors_and_its_own_within() {
        assert_eq!(reach(12.0, 1.5, true), 18.0);
        assert_eq!(reach(12.0, 1.5, false), 12.0);
    }

    #[test]
    fn a_glow_is_two_and_a_half_times_its_size_and_as_bright_as_its_light_scaled_by_the_day_and_the_settings(
    ) {
        let scales = CoronaScales {
            sprite_size: 2.0,
            sprite_brightness: 3.0,
            size: 0.75,
            intensity: 0.5,
        };
        // A glow of size 0.4 and brightness 0.2 about a light of intensity 10, half faded.
        let (size, brightness) = corona((0.4, 0.2), 10.0, 0.5, &scales);
        assert!(
            (size - 0.4 * 5.0 / 2.0 * 2.0 * 3.0 / 4.0).abs() < 1e-6,
            "{size}"
        );
        assert!(
            (brightness - 0.2 * 10.0 * 3.0 / 2.0 / 2.0).abs() < 1e-6,
            "{brightness}"
        );
        // No glow stated, none drawn.
        assert_eq!(corona((0.0, 0.0), 10.0, 1.0, &scales), (0.0, 0.0));
    }

    #[test]
    fn a_byte_of_a_far_light_counts_in_what_the_rule_states() {
        // The most a byte holds is an intensity of 48, a half angle of a half turn, a capsule 140 m long and a glow of 32.
        let most = 255.0;
        assert!((most * FAR_INTENSITY - 48.0).abs() < 1e-4);
        assert!((most * FAR_CONE_DEGREES - 180.0).abs() < 1e-4);
        assert!((most * FAR_CAPSULE - 140.0).abs() < 1e-4);
        assert!((most * FAR_CORONA - 32.0).abs() < 1e-4);
        // A small light is whole to 100 m and gone at 150; a medium to 400 and 450; a large to 1,200 and 1,250.
        assert_eq!(far_fade(0), (100.0, 150.0));
        assert_eq!(far_fade(1), (400.0, 450.0));
        assert_eq!(far_fade(2), (1200.0, 1250.0));
        assert_eq!(far_fade(9), far_fade(2));
    }

    #[test]
    fn the_far_lights_are_held_by_night_and_let_go_from_seven_to_seven_in_the_evening() {
        for held in [0.0, 3.5, 6.99, 19.0, 23.9, 24.0 + 2.0] {
            assert!(far_lights_held(held), "{held}");
        }
        for let_go in [7.0, 12.0, 18.99] {
            assert!(!far_lights_held(let_go), "{let_go}");
        }
    }

    #[test]
    fn a_light_is_matched_by_the_hash_of_its_entitys_box_in_tenths_and_its_place() {
        // The hash is lookup3's of words: its own reference values for no word and for one run of three.
        assert_eq!(hash_of_words(&[]), 0xdead_beef);
        // One word past a multiple of three is mixed in by the last step alone, so two runs that differ in it differ.
        let of = ((Vec3::new(-1.25, 2.0, 0.0)), Vec3::new(3.0, 4.5, 6.0));
        let (first, second) = (light_id(of, 0), light_id(of, 1));
        assert_ne!(first, second);
        // Tenths cut towards nought: a box moved by less than a tenth within a tenth is the same light.
        let nudged = (of.0 + Vec3::splat(0.01), of.1 + Vec3::splat(0.01));
        assert_eq!(light_id(nudged, 0), first);
        let moved = (of.0 + Vec3::X, of.1 + Vec3::X);
        assert_ne!(light_id(moved, 0), first);
        // A model's box turned a quarter about the upright and moved is the box of its corners.
        let turned = Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0))
            * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let (low, high) = world_box(
            (Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 1.0, 3.0)),
            &turned,
        );
        assert!(
            (low - Vec3::new(9.0, 0.0, 0.0)).abs().max_element() < 1e-5,
            "{low}"
        );
        assert!(
            (high - Vec3::new(10.0, 2.0, 3.0)).abs().max_element() < 1e-5,
            "{high}"
        );
    }

    /// A lamp that is on from eight in the evening to six in the morning, cut off at 80 m, with a glow.
    fn lamp() -> ModelLight {
        let night = (0..24).filter(|hour| !(6..20).contains(hour));
        ModelLight {
            kind: LightKind::Point,
            position: Vec3::new(0.0, 0.0, 5.0),
            direction: Vec3::NEG_Z,
            colour: [1.0, 0.8, 0.6],
            intensity: 6.0,
            falloff: 12.0,
            exponent: 2.0,
            hours: night.fold(0u32, |bits, hour| bits | 1 << hour),
            flags: 0,
            flashiness: 0,
            cutoff: 80,
            corona_size: 0.2,
            corona_intensity: 0.5,
        }
    }

    fn lit_for(eye: Vec3, clock: f32) -> LitFor {
        LitFor {
            eye,
            clock,
            falloff_multiplier: 1.5,
            coronas: CoronaScales {
                sprite_size: 1.0,
                sprite_brightness: 1.0,
                size: 1.0,
                intensity: 1.0,
            },
        }
    }

    #[test]
    fn a_lamp_on_an_entity_is_lit_at_its_hours_where_its_entity_stands_and_a_far_light_of_its_number_gives_way(
    ) {
        let stands = Mat4::from_translation(Vec3::new(100.0, 50.0, 0.0));
        let of = (Vec3::splat(-1.0), Vec3::splat(1.0));
        let gathered = |clock: f32, eye: Vec3, alpha: f32| {
            let (mut streamed, mut out) = (Vec::new(), Vec::new());
            let on = (&stands, alpha, true);
            let lit_for = lit_for(eye, clock);
            entity_lights((&[lamp()], Some(of)), on, &lit_for, &mut streamed, &mut out);
            (streamed, out)
        };
        let near = Vec3::new(100.0, 40.0, 2.0);
        // At midnight it is lit, where its entity puts it, reaching its falloff times the cycle's multiplier, with its glow.
        let (streamed, lit) = gathered(0.0, near, 1.0);
        assert_eq!(lit.len(), 1);
        let light = lit[0];
        assert_eq!(light.position, Vec3::new(100.0, 50.0, 5.0));
        assert_eq!((light.intensity, light.reach), (6.0, 18.0));
        assert_eq!(light.corona, Some((0.5, 3.0)));
        let id = light_id(world_box(of, &stands), 0);
        assert_eq!((light.id, &streamed[..]), (id, &[id][..]));
        // At noon it is not, though it is on the device still; half a minute before eight in the evening it is half on; and its entity half faded halves it.
        let (streamed, unlit) = gathered(12.0, near, 1.0);
        assert_eq!((unlit.len(), streamed), (0, vec![id]));
        let turning = gathered(19.0 + 59.5 / 60.0, near, 1.0).1;
        assert!((turning[0].intensity - 3.0).abs() < 1e-2, "{turning:?}");
        assert_eq!(gathered(0.0, near, 0.5).1[0].intensity, 3.0);
        // Past its cutoff it is gone.
        let far = Vec3::new(100.0, 50.0 - 90.0, 5.0);
        assert_eq!(gathered(0.0, far, 1.0).1.len(), 0);
        // A far light of that number gives way to it, and one of another number is drawn, between seven in the evening and seven in the morning alone.
        let far_light = |id: u32| or_world::model::Light {
            kind: LightKind::Point,
            position: Vec3::new(100.0, 50.0, 5.0),
            direction: Vec3::NEG_Z,
            colour: [1.0; 3],
            intensity: 96.0 * FAR_INTENSITY,
            range: 10.0,
            fade: far_fade(1),
            hours: HOURS,
            exponent: 1.0,
            corona: 0.0,
            id,
        };
        let stated = [far_light(id), far_light(id ^ 1)];
        let streamed: std::collections::HashSet<u32> = [id].into();
        let mut out = Vec::new();
        let matched = far_lights(&stated, &lit_for(near, 0.0), &streamed, &mut out);
        assert_eq!((matched, out.len()), (1, 1));
        assert_eq!(out[0].id, id ^ 1);
        assert!((out[0].intensity - 96.0 * 48.0 / 255.0).abs() < 1e-4);
        assert_eq!(out[0].reach, 15.0);
        let mut by_day = Vec::new();
        let none = far_lights(&stated, &lit_for(near, 12.0), &streamed, &mut by_day);
        assert_eq!((none, by_day.len()), (0, 0));
        // 425 m off, a medium light is half way through the 50 m it fades over.
        let away = near + Vec3::new(0.0, -415.0, 0.0);
        let mut faded = Vec::new();
        far_lights(&stated[1..], &lit_for(away, 0.0), &streamed, &mut faded);
        let whole = 96.0 * 48.0 / 255.0;
        let share = faded[0].intensity / whole;
        let expected = (450.0 - faded[0].position.distance(away)) / 50.0;
        assert!(
            (share - expected).abs() < 1e-3 && share > 0.2 && share < 0.8,
            "{share}"
        );
    }

    #[test]
    fn a_models_light_stands_where_its_bone_stands_at_rest_and_one_of_no_shape_is_left_out() {
        let mut lamp = CLightAttr {
            light_type: SPOT,
            bone_tag: -1,
            ..CLightAttr::default()
        };
        (lamp.position.x, lamp.position.y, lamp.position.z) = (0.0, 0.0, 1.0);
        (lamp.direction.x, lamp.direction.y, lamp.direction.z) = (0.0, 0.0, -2.0);
        (lamp.colour.red, lamp.colour.green, lamp.colour.blue) = (255, 51, 0);
        (lamp.cone_inner_angle, lamp.cone_outer_angle) = (30.0, 60.0);
        (lamp.intensity, lamp.falloff, lamp.falloff_exponent) = (4.0, 9.0, 2.0);
        (lamp.time_flags, lamp.light_fade_distance) = (0xFF00_0003, 80);
        let odd = CLightAttr {
            light_type: 3,
            ..CLightAttr::default()
        };
        let read = model_lights(&[lamp, odd], None);
        assert_eq!(read.len(), 1);
        let light = &read[0];
        assert_eq!(light.position, Vec3::Z);
        assert_eq!(light.direction, Vec3::NEG_Z);
        assert_eq!(light.colour, [1.0, 0.2, 0.0]);
        // Only the 24 bits of the hours are kept.
        assert_eq!((light.hours, light.cutoff), (3, 80));
        let LightKind::Spot { inner, outer } = light.kind else {
            panic!("a spot")
        };
        assert!(
            (inner.to_degrees() - 30.0).abs() < 1e-4 && (outer.to_degrees() - 60.0).abs() < 1e-4
        );
    }
}
