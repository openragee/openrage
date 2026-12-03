//! The wind a tree and a batch of grass of a level are bent by, as the game hands it to their programs: the registers it sets for a draw of a tree from the wind at it, and the numbers they are made of.
//!
//! ⚠ The game works its wind out on the CPU: a speed that walks between its weather's least and most, a direction that walks about the compass, gusts, and what a passing car stirs. None of that is done here: the wind blows steadily, as its weather's least, the way the game's begins.

use glam::{Mat4, Vec3};
use or_io::gta5::data::branch_bend::BranchBendAndTriWaveMicroMovementsGlobals;
use or_io::gta5::data::weather::CWeatherTypeFromXmlFile;

/// The four winds a tree's vertices are blended between, with what rides in the fourth number of each: how far between a low and a high wind the leaves move, the two rates a vertex moves between the winds at, and the tree's own shift of phase.
pub const WIND_VECTOR: &str = "branchBendEtc_WindVector";
/// The speed a bend is not held back under, the width of the band it is held back over, and how stiff a tree whose cards alone move is.
pub const WIND_SPEED_SOFT_CLAMP: &str = "branchBendEtc_WindSpeedSoftClamp";
/// What turns a vertex of the tree into how far above the water it stands, over the height a tree goes from its movement under water to the wind's.
pub const UNDER_WATER_TRANSITION: &str = "branchBendEtc_UnderWaterTransition";
/// The variable whose fourth number is a tree's own shift of phase; the others are where the player stands.
pub const PHASE_SHIFT: &str = "_worldPlayerPos_umGlobalPhaseShift";
/// The variable of the time cycle the weather's wind is multiplied by.
pub const CYCLE_SPEED_MULT: &str = "wind_speed_mult";

/// The speed of the strongest wind a weather blows, in metres a second.
pub const SPEED_MAX: f32 = 12.0;
/// The compass angle the game's wind blows along before it has walked anywhere.
pub const FIRST_ANGLE: f32 = 0.0;
/// The wind under which a tree is not bent at all.
const STILL: f32 = 0.01;

/// The speed of the wind of `weather`, in metres a second: how far `along` it stands between its least and its most, of the strongest wind, times what the time cycle multiplies it by.
pub fn speed(weather: &CWeatherTypeFromXmlFile, along: f32, cycle_mult: f32) -> f32 {
    weather.wind(along).min(1.0) * SPEED_MAX * cycle_mult
}

/// The wind of `speed` that blows along the compass angle `angle`, in the world.
pub fn velocity(speed: f32, angle: f32) -> Vec3 {
    Vec3::new(angle.sin(), angle.cos(), 0.0) * speed
}

/// The wind of a world's frame and the numbers its trees are bent with.
#[derive(Debug, Clone, PartialEq)]
pub struct WorldWind {
    /// The wind in the world, in metres a second.
    pub velocity: Vec3,
    pub globals: BranchBendAndTriWaveMicroMovementsGlobals,
}

impl WorldWind {
    /// The wind of a world held under `weather`, whose time cycle multiplies it by `cycle_mult`: its least, along the angle the game's wind begins with.
    pub fn held_under(
        weather: &CWeatherTypeFromXmlFile,
        cycle_mult: f32,
        globals: BranchBendAndTriWaveMicroMovementsGlobals,
    ) -> Self {
        Self {
            velocity: velocity(speed(weather, 0.0, cycle_mult), FIRST_ANGLE),
            globals,
        }
    }
}

/// The game's generator of numbers that look random, which gives a tree the same three winds every frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Random {
    seeds: [u32; 2],
}

/// What the generator multiplies by.
const MULTIPLIER: u64 = 1_557_985_959;

impl Random {
    pub fn seeded(seed: u32) -> Self {
        Self {
            // Nought is never a seed.
            seeds: [seed + u32::from(seed == 0), seed.rotate_left(16) ^ seed],
        }
    }

    /// The next whole number, under two to the thirty-first.
    pub fn int(&mut self) -> u32 {
        let product = MULTIPLIER * u64::from(self.seeds[0]) + u64::from(self.seeds[1]);
        self.seeds = [product as u32, (product >> 32) as u32];
        self.seeds[0] & (u32::MAX >> 1)
    }

    /// The next number from nought to under one: the low 23 bits of a whole one.
    pub fn float(&mut self) -> f32 {
        (self.int() & ((1 << 23) - 1)) as f32 / (1u32 << 23) as f32
    }

    /// The next number from `least` to under `most`.
    pub fn ranged(&mut self, least: f32, most: f32) -> f32 {
        self.float() * (most - least) + least
    }
}

/// How far the grass leans in the wind `wind`, along each of the two axes across: the share of the way its speed across the ground stands from the least to the most the grass answers to, times how far it leans at the most, along the wind, each part without its sign.
// ⚠ The game eases towards this from frame to frame; a wind that blows steadily has come to it.
pub fn grass_bending(wind: Vec3) -> [f32; 2] {
    let across = wind.truncate();
    let answer = ((across.length() - GRASS_LEAST) / (GRASS_MOST - GRASS_LEAST)).clamp(0.0, 1.0);
    // A wind of no speed across the ground is taken to blow along the first axis.
    let along = across.try_normalize().unwrap_or(glam::Vec2::X);
    (along * answer * GRASS_LEAN).abs().to_array()
}

/// The wind speeds, in metres a second, the grass begins to lean at and leans the most at, and how far it leans then.
const GRASS_LEAST: f32 = 1.5;
const GRASS_MOST: f32 = 22.0;
const GRASS_LEAN: f32 = 0.75;

/// A tree's own shift of phase, from where it stands: the low seven bits of ten times each of its two coordinates across, added, over 255, less one.
pub fn phase_shift(position: Vec3) -> f32 {
    let bits = |along: f32| (along * 10.0).abs() as u32 & 0x7f;
    (bits(position.x) + bits(position.y)) as f32 / 255.0 - 1.0
}

/// What [`WIND_VECTOR`] holds for a tree of the phase `phase` in the wind `wind`: the wind, and three more that the tree's own generator turns from it and slows.
pub fn wind_vectors(
    wind: Vec3,
    phase: f32,
    globals: &BranchBendAndTriWaveMicroMovementsGlobals,
) -> [[f32; 4]; 4] {
    let [first, second] = globals.wind_variation_blend_wave_freq;
    let speed = wind.length();
    let mut vectors = [[0.0; 4]; 4];
    let mut blend = 0.0;
    if speed > STILL {
        let band = globals.um_high_wind - globals.um_low_wind;
        blend = ((speed - globals.um_low_wind) / band).clamp(0.0, 1.0);
        vectors[0] = wind.extend(0.0).to_array();
        let towards = wind / speed;
        let mut random = Random::seeded(phase.to_bits());
        let range = globals.wind_variation_range;
        for (vector, scale) in vectors[1..].iter_mut().zip(globals.wind_variation_scales) {
            let mut turned = [0.0; 3];
            for part in &mut turned {
                *part = random.ranged(-range, range);
            }
            let turned = (Vec3::from(turned) + towards).normalize();
            *vector = (turned * speed * scale).extend(0.0).to_array();
        }
    }
    vectors[0][3] = blend;
    vectors[1][3] = first;
    vectors[2][3] = second;
    vectors[3][3] = phase;
    vectors
}

/// What [`WIND_SPEED_SOFT_CLAMP`] holds.
pub fn soft_clamp(globals: &BranchBendAndTriWaveMicroMovementsGlobals) -> [f32; 4] {
    let free = globals.wind_speed_soft_clamp_unrestricted_proportion;
    [
        free * globals.wind_speed_soft_clamp,
        (1.0 - free) * globals.wind_speed_soft_clamp,
        globals.alpha_card_only_global_stiffness,
        0.0,
    ]
}

/// What [`UNDER_WATER_TRANSITION`] holds for a tree whose matrix is `to_world`, where the water stands at `water_height`: the row of the matrix that gives a vertex its height in the world, less the water's, over the height the change takes.
pub fn under_water_transition(to_world: &Mat4, water_height: f32, range: f32) -> [f32; 4] {
    let mut height = to_world.row(2);
    height.w -= water_height;
    (height / range).to_array()
}

/// What the game sets for a draw of one tree beside what it sets for any entity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreeWind {
    pub vectors: [[f32; 4]; 4],
    pub soft_clamp: [f32; 4],
    pub under_water: [f32; 4],
    pub phase: f32,
}

/// What the game sets for a draw of the tree whose matrix is `to_world` in the wind `wind`, where the water stands at `water_height`.
pub fn tree_wind(wind: &WorldWind, to_world: &Mat4, water_height: f32) -> TreeWind {
    let phase = phase_shift(to_world.w_axis.truncate());
    let range = wind.globals.under_water_transition_range;
    TreeWind {
        vectors: wind_vectors(wind.velocity, phase, &wind.globals),
        soft_clamp: soft_clamp(&wind.globals),
        under_water: under_water_transition(to_world, water_height, range),
        phase,
    }
}

// These tests hold the code to the private notes of how the game feeds a tree its wind, not to the game.
#[cfg(test)]
mod tests {
    use super::*;

    fn globals() -> BranchBendAndTriWaveMicroMovementsGlobals {
        BranchBendAndTriWaveMicroMovementsGlobals::default()
    }

    #[test]
    fn a_weathers_wind_is_its_share_of_the_strongest_times_the_cycles_and_blows_north_at_first() {
        let weather = CWeatherTypeFromXmlFile {
            wind_min: 0.25,
            wind_max: 0.75,
            ..CWeatherTypeFromXmlFile::default()
        };
        assert_eq!(speed(&weather, 0.0, 1.0), 0.25 * SPEED_MAX);
        assert_eq!(speed(&weather, 1.0, 0.5), 0.75 * SPEED_MAX * 0.5);
        // A weather that states more than the strongest blows the strongest.
        let gale = CWeatherTypeFromXmlFile {
            wind_min: 1.5,
            ..CWeatherTypeFromXmlFile::default()
        };
        assert_eq!(speed(&gale, 0.0, 1.0), SPEED_MAX);
        assert_eq!(velocity(3.0, FIRST_ANGLE), Vec3::new(0.0, 3.0, 0.0));
        let east = velocity(2.0, std::f32::consts::FRAC_PI_2);
        assert!((east - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-6);
        let held = WorldWind::held_under(&weather, 2.0, globals());
        assert_eq!(held.velocity, Vec3::new(0.0, 0.25 * SPEED_MAX * 2.0, 0.0));
    }

    #[test]
    fn the_grass_leans_by_the_share_of_the_wind_between_what_it_answers_to_and_never_backwards() {
        assert_eq!(grass_bending(Vec3::new(0.0, GRASS_LEAST, 5.0)), [0.0, 0.0]);
        // Half way from the least to the most, blowing south-west: each part positive.
        let half = (GRASS_LEAST + GRASS_MOST) / 2.0;
        let wind = Vec3::new(-0.6, -0.8, 0.0) * half;
        let lean = grass_bending(wind);
        assert!((lean[0] - 0.6 * 0.5 * GRASS_LEAN).abs() < 1e-6, "{lean:?}");
        assert!((lean[1] - 0.8 * 0.5 * GRASS_LEAN).abs() < 1e-6, "{lean:?}");
        // Past the most it leans no further.
        assert_eq!(grass_bending(Vec3::Y * 100.0), [0.0, GRASS_LEAN]);
        assert_eq!(grass_bending(Vec3::ZERO), [0.0, 0.0]);
    }

    #[test]
    fn the_generator_multiplies_its_first_seed_and_carries_into_its_second() {
        let seed = 7u32;
        let mut random = Random::seeded(seed);
        let second = seed.rotate_right(16) ^ seed;
        let product = MULTIPLIER * u64::from(seed) + u64::from(second);
        let first_drawn = product as u32 & 0x7fff_ffff;
        assert_eq!(random.int(), first_drawn);
        let product = MULTIPLIER * u64::from(product as u32) + (product >> 32);
        let low = product as u32 & 0x7f_ffff;
        assert_eq!(random.float(), low as f32 / 8_388_608.0);
        // Nought is seeded as one in its first half alone.
        assert_eq!(Random::seeded(0).seeds, [1, 0]);
        let mut ranged = Random::seeded(seed);
        let mut plain = Random::seeded(seed);
        assert_eq!(ranged.ranged(-2.0, 6.0), plain.float() * 8.0 - 2.0);
    }

    #[test]
    fn a_trees_phase_is_the_low_bits_of_where_it_stands() {
        // 123.4 and 56.7 as whole numbers, each under 128.
        let phase = phase_shift(Vec3::new(12.34, -5.67, 900.0));
        assert_eq!(phase, (123 + 56) as f32 / 255.0 - 1.0);
        // 3000 is 23 * 128 + 56.
        assert_eq!(phase_shift(Vec3::new(300.0, 0.0, 0.0)), 56.0 / 255.0 - 1.0);
    }

    #[test]
    fn a_tree_in_a_wind_is_given_it_and_three_turned_from_it_and_one_in_none_is_given_nought() {
        let globals = globals();
        let wind = Vec3::new(0.0, 6.0, 0.0);
        let phase = -0.25;
        let vectors = wind_vectors(wind, phase, &globals);
        assert_eq!(vectors[0][..3], [0.0, 6.0, 0.0]);
        // Six metres a second is past the high wind: the leaves move as in one.
        assert_eq!(vectors[0][3], 1.0);
        assert_eq!(vectors[1][3], globals.wind_variation_blend_wave_freq[0]);
        assert_eq!(vectors[2][3], globals.wind_variation_blend_wave_freq[1]);
        assert_eq!(vectors[3][3], phase);
        let mut random = Random::seeded(phase.to_bits());
        for (vector, scale) in vectors[1..].iter().zip(globals.wind_variation_scales) {
            let turned = Vec3::new(vector[0], vector[1], vector[2]);
            assert!((turned.length() - 6.0 * scale).abs() < 1e-4);
            let range = globals.wind_variation_range;
            let by: [f32; 3] = std::array::from_fn(|_| random.ranged(-range, range));
            let expected = (Vec3::from(by) + Vec3::Y).normalize() * 6.0 * scale;
            assert!((turned - expected).length() < 1e-5);
            assert!(turned != wind * scale, "it is turned from the wind");
        }
        // Half way between the low and the high wind.
        let half = (globals.um_low_wind + globals.um_high_wind) / 2.0;
        assert_eq!(wind_vectors(Vec3::X * half, 0.0, &globals)[0][3], 0.5);
        let still = wind_vectors(Vec3::ZERO, phase, &globals);
        for (at, vector) in still.iter().enumerate() {
            assert_eq!(vector[..3], [0.0; 3], "wind {at}");
        }
        assert_eq!(
            [still[0][3], still[1][3], still[2][3], still[3][3]],
            [
                0.0,
                globals.wind_variation_blend_wave_freq[0],
                globals.wind_variation_blend_wave_freq[1],
                phase
            ]
        );
    }

    #[test]
    fn a_bend_is_held_back_over_the_last_share_of_the_clamp() {
        let globals = BranchBendAndTriWaveMicroMovementsGlobals {
            wind_speed_soft_clamp: 16.0,
            wind_speed_soft_clamp_unrestricted_proportion: 0.75,
            alpha_card_only_global_stiffness: 0.5,
            ..globals()
        };
        assert_eq!(soft_clamp(&globals), [12.0, 4.0, 0.5, 0.0]);
    }

    #[test]
    fn a_vertex_of_a_tree_is_as_far_into_the_wind_as_it_stands_above_the_water() {
        // A tree twice as tall as its model, standing 3 m up, by water at 2.5 m.
        let to_world = Mat4::from_scale_rotation_translation(
            Vec3::new(1.0, 1.0, 2.0),
            glam::Quat::from_rotation_z(0.7),
            Vec3::new(10.0, 20.0, 3.0),
        );
        let row = under_water_transition(&to_world, 2.5, 0.5);
        let blend =
            |vertex: Vec3| (Vec3::new(row[0], row[1], row[2]).dot(vertex) + row[3]).clamp(0.0, 1.0);
        // Its foot is half a metre over the water, which is the whole of the change.
        assert_eq!(blend(Vec3::ZERO), 1.0);
        // A root a quarter of a metre down the model is half a metre down the world: at the water.
        assert_eq!(blend(Vec3::new(5.0, -3.0, -0.25)), 0.0);
        assert!((blend(Vec3::new(0.0, 0.0, -0.125)) - 0.5).abs() < 1e-6);
        let wind = WorldWind {
            velocity: Vec3::new(0.0, 4.0, 0.0),
            globals: globals(),
        };
        let fed = tree_wind(&wind, &to_world, 2.5);
        assert_eq!(fed.phase, phase_shift(Vec3::new(10.0, 20.0, 3.0)));
        assert_eq!(
            fed.vectors,
            wind_vectors(wind.velocity, fed.phase, &wind.globals)
        );
        assert_eq!(fed.soft_clamp, soft_clamp(&wind.globals));
        assert_eq!(fed.under_water, under_water_transition(&to_world, 2.5, 1.0));
    }
}
