//! The sun's shadow over a world: four cascades about what the camera sees, each cast into a tile of the game's map and read by the game's own pass.

use std::collections::BTreeMap;

use glam::{Mat4, Vec3, Vec4};

use crate::fly::slice_sphere;
use crate::game_shaders::deferred::Sun;
use crate::game_shaders::engine::EngineConstants;
use crate::game_shaders::shadow::{Fit, TILE};
use crate::viewport::OrbitCamera;

/// How many cascades the game's pass reads, each a tile of its map.
pub(crate) const CASCADES: usize = 4;

/// The cycle's variable every cascade's end is multiplied by.
pub const DISTANCE_MULTIPLIER: &str = "dir_shadow_distance_multiplier";

/// The cycle's variable the first cascade's sphere is scaled by about its centre.
pub const CASCADE0_SCALE: &str = "dir_shadow_cascade0_scale";

/// The cycle's variable of how soft the shadow's edge is, from −1 to 1.
pub const SOFTNESS: &str = "dir_shadow_softness";

/// The ends of the game's split ahead of the camera before the cycle's multiplier, in metres.
const SPLIT_NEAR: f32 = 0.5;
const SPLIT_FAR: f32 = 256.0;

/// How far ahead of the camera the sun's shadow of a world is cast at a multiplier of one by a camera that rides nothing, in metres.
pub const SHADOW_FAR: f32 = SPLIT_FAR;

/// What the game's split is stretched by for what the camera rides: every end times `scale`, and each end between the first and the last drawn `weight` of the way from the even split towards the geometric one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowFocus {
    pub scale: f32,
    pub weight: f32,
}

impl ShadowFocus {
    /// A camera that rides nothing, as the game's free camera.
    pub const FREE: Self = Self {
        scale: 1.0,
        weight: 0.9,
    };
    /// A camera that rides an aircraft: the least the game stretches an aircraft's split by, that of a craft of a sphere of 5 m or less, and its weight.
    pub const AIRCRAFT: Self = Self {
        scale: 5.0,
        weight: 0.99,
    };
}

impl Default for ShadowFocus {
    fn default() -> Self {
        Self::FREE
    }
}

/// How far ahead of the camera each cascade ends at the cycle's `multiplier` for a camera of `focus`, in metres: the game's split of four, each end between an even and a geometric split from half a metre to [`SHADOW_FAR`], stretched as `focus` says.
pub fn ends(multiplier: f32, focus: ShadowFocus) -> [f32; CASCADES] {
    std::array::from_fn(|at| {
        let along = (at + 1) as f32 / CASCADES as f32;
        let even = SPLIT_NEAR + (SPLIT_FAR - SPLIT_NEAR) * along;
        let geometric = SPLIT_NEAR * (SPLIT_FAR / SPLIT_NEAR).powf(along);
        multiplier * focus.scale * (even + (geometric - even) * focus.weight)
    })
}

/// How far ahead of the camera the sun's shadow of a world is cast at the cycle's `multiplier` for a camera of `focus`, in metres.
pub fn shadow_reach(multiplier: f32, focus: ShadowFocus) -> f32 {
    ends(multiplier, focus)[CASCADES - 1]
}

/// The part of the reach from which the shadow starts to fade, to none at its end.
const FADE_START: f32 = 0.5;

/// What the receiving pass reads in the fourth word of the third axis: above one, the shadow past where it starts to fade is kept inside the last tile and let go towards that tile's edge, where at one or less it goes by the distance alone.
const FADE_BY_THE_LAST_TILE: f32 = 2.7;

/// What the cycle gives the cascades of a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CycleShadow {
    /// What every cascade's end is multiplied by.
    pub distance: f32,
    /// What the first cascade's sphere is scaled by.
    pub cascade0: f32,
    /// How soft the shadow's edge is, from −1 to 1.
    pub softness: f32,
}

impl Default for CycleShadow {
    /// What a frame with no day is given: the split as it is, and an edge neither softened nor hardened.
    fn default() -> Self {
        Self {
            distance: 1.0,
            cascade0: 1.0,
            softness: 0.0,
        }
    }
}

impl CycleShadow {
    /// The radius the receiving pass scatters its taps over, as a multiple of each cascade's own: a half at the hardest, two and a half at the softest.
    pub fn dither_scale(&self) -> f32 {
        let along = self.softness * 0.5 + 0.5;
        0.5 + (2.5 - 0.5) * along
    }
}

/// How far below the surface that casts it the shadow is held in a cascade, as a part of the width of its tile in the world, so that a surface does not shade itself.
const DEPTH_BIAS: f32 = 0.0015;

/// The variable the receiving pass reads the axes, the fade and each cascade's tile from, and where the scales and the offsets of the tiles start in it, a register of four a cascade.
const SHARED: &str = "gCSMShaderVars_shared";
const SCALES: usize = 16;
const OFFSETS: usize = 32;

/// The cascades of one frame, the nearest first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Cascades {
    /// Where each tile lies across the light.
    fits: [Fit; CASCADES],
    // ⚠ One depth for all four: the receiving pass gives a pixel the first tile it lies across whatever its depth, so a tile that held only the depths of its own sphere would shade everything past them.
    /// What a point of the world is multiplied by for its depth in every tile, from nought at the nearest the sun any cascade reaches to one at the furthest.
    depth: Vec4,
    /// How far ahead of the camera the last ends.
    far: f32,
    /// The multiple of each cascade's own radius the receiving pass scatters its taps over.
    dither_scale: f32,
}

impl Cascades {
    /// The cascades about what `camera` sees in a frame of `aspect`, cast by the sun of `engine` as the `cycle` says for a camera of `focus`; none where it does not shine.
    pub(crate) fn about(
        engine: &EngineConstants,
        camera: &OrbitCamera,
        aspect: f32,
        (cycle, focus): (CycleShadow, ShadowFocus),
    ) -> Option<Self> {
        let multiplier = cycle.distance;
        let sun = Sun::of(engine);
        if !sun.shines() {
            return None;
        }
        let eye = camera.eye();
        let forward = (camera.target - eye).normalize_or(Vec3::Y);
        let ends = ends(multiplier, focus);
        let far = ends[CASCADES - 1].min(camera.far);
        if far.is_nan() || far <= 0.0 {
            return None;
        }
        let mut near = camera.near.min(far);
        let mut first = true;
        let spheres = ends.map(|end| {
            let end = end.min(far).max(near);
            let (centre, radius) = slice_sphere(eye, forward, camera.fov_y, aspect, near, end);
            near = end;
            // The first cascade's sphere is scaled about its centre as the cycle says.
            let scale = match std::mem::take(&mut first) {
                true if cycle.cascade0.is_finite() && cycle.cascade0 > 0.0 => cycle.cascade0,
                _ => 1.0,
            };
            snapped(sun.travel, centre, radius * scale)
        });
        let fits = spheres.map(|(centre, radius)| Fit::of(sun.travel, centre, radius));
        // The third row of a caster's view is the way the light travels
        let along = fits[0].caster().view.row(2).truncate();
        let reach = |side: f32| spheres.map(|(centre, radius)| centre.dot(along) + side * radius);
        let first = reach(-1.0).into_iter().fold(f32::INFINITY, f32::min);
        let last = reach(1.0).into_iter().fold(f32::NEG_INFINITY, f32::max);
        let span = (last - first).max(1e-3);
        Some(Self {
            fits,
            depth: (along / span).extend(-first / span),
            far,
            dither_scale: cycle.dither_scale(),
        })
    }

    /// The way the light travels, along which the one depth of the tiles is measured.
    pub(crate) fn along(&self) -> Vec3 {
        self.depth.truncate().normalize_or(-Vec3::Z)
    }

    /// The same cascades with their one depth reaching from `nearest` to `furthest` along the light as well, both as a point's place times [`Self::along`]: what a frame draws lies in it whole.
    // ⚠ The pass that receives the shadow gives a pixel the first tile it lies across whatever its depth, and one past the depths of the tiles reads as shadowed: under a camera high in the air the ground lies across a tile and far below every sphere.
    pub(crate) fn spanning(self, (nearest, furthest): (f32, f32)) -> Self {
        let (along, deep) = (self.along(), self.depth.truncate().length());
        if deep <= 0.0 || !nearest.is_finite() || !furthest.is_finite() {
            return self;
        }
        // The depth of a point is its place along the light less the first, over the span.
        let first = -self.depth.w / deep;
        let last = first + 1.0 / deep;
        let (first, last) = (first.min(nearest), last.max(furthest));
        let span = (last - first).max(1e-3);
        Self {
            depth: (along / span).extend(-first / span),
            ..self
        }
    }

    /// The world to the clip space of each tile, which whatever casts is drawn through into it: across and down the tile as its own fit lays it, and the one depth of all the tiles.
    pub(crate) fn views(&self) -> [Mat4; CASCADES] {
        self.fits.map(|fit| {
            let caster = fit.caster();
            let rows = (caster.projection * caster.view).transpose();
            Mat4::from_cols(rows.x_axis, rows.y_axis, self.depth, rows.w_axis).transpose()
        })
    }

    /// The constants whatever casts into each tile is drawn with: its fit's view, and the projection that takes that view to the tile at the one depth of them all.
    pub(crate) fn casters(&self) -> [EngineConstants; CASCADES] {
        let views = self.views();
        std::array::from_fn(|at| {
            let fitted = self.fits[at].caster();
            EngineConstants {
                // The view is a turn and a move, and the projection whatever takes it to the tile
                projection: views[at] * fitted.view.inverse(),
                ..fitted
            }
        })
    }

    /// How whole the cascades' shadow is at a distance ahead: that distance times the first plus the second, whole at one and more, gone at nought. It is whole to [`FADE_START`] of the reach and gone at its end.
    pub(crate) fn fade(&self) -> [f32; 2] {
        let over = (self.far * (1.0 - FADE_START)).max(1e-3);
        [-1.0 / over, self.far / over]
    }

    /// The variables the receiving pass reads of the shadow for a viewer at `eye`: what one fit gives, with each cascade's own tile, the one depth of them all, and a fade to no shadow at the end of the reach.
    pub(crate) fn values(&self, eye: Vec3) -> BTreeMap<&'static str, Vec<f32>> {
        let tiles = self.fits.map(|fit| tile_of(&fit, eye));
        let mut values = self.fits[0].values(eye);
        let Some(shared) = values.get_mut(SHARED) else {
            return values;
        };
        // The pass works a place out from the eye, so the depth of the eye is part of the offset
        let deep = self.depth.truncate().length();
        let at_eye = self.depth.dot(eye.extend(1.0));
        for (cascade, tile) in tiles.iter().enumerate() {
            let Some((mut scale, mut offset)) = *tile else {
                continue;
            };
            // A tile's scale is one over its width in the world
            let bias = DEPTH_BIAS * deep / scale[0].max(f32::MIN_POSITIVE);
            (scale[2], offset[2]) = (deep, at_eye - bias);
            for (at, register) in [(SCALES, scale), (OFFSETS, offset)] {
                let from = at + cascade * 4;
                if let Some(place) = shared.get_mut(from..from + 4) {
                    place.copy_from_slice(&register);
                }
            }
        }
        let [fade_by, fade_from] = self.fade();
        for (at, word) in [(3, fade_by), (7, fade_from), (11, FADE_BY_THE_LAST_TILE)] {
            if let Some(place) = shared.get_mut(at) {
                *place = word;
            }
        }
        values.insert("shadowParams2", vec![self.dither_scale, 0.0, 0.0, 0.0]);
        values
    }
}

/// The tiles the cascades of a frame cast into, for a host to keep what casts into them though the camera does not see it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CasterTiles {
    tiles: [Mat4; CASCADES],
}

impl CasterTiles {
    /// Whether a sphere at `centre` of `radius` casts into one of the tiles.
    pub fn reach(&self, centre: Vec3, radius: f32) -> bool {
        self.tiles.iter().any(|tile| reaches(tile, centre, radius))
    }

    /// What tells these tiles from those of another camera or another sun.
    pub fn stamp(&self) -> u64 {
        let words = self.tiles.iter().flat_map(Mat4::to_cols_array);
        words.fold(0u64, |sum, word| {
            sum.wrapping_mul(1_000_003)
                .wrapping_add(u64::from(word.to_bits()))
        })
    }
}

impl Cascades {
    /// The tiles these cascades cast into.
    pub(crate) fn tiles(&self) -> CasterTiles {
        CasterTiles {
            tiles: self.views(),
        }
    }
}

/// Whether a sphere at `centre` of `radius` reaches the tile `view` casts into, one of [`Cascades::views`]: its square across the light, at any depth along it.
// ⚠ Exact for what a cascade draws: a caster wholly outside its square leaves no fragment in its tile, whose viewport and scissor are the square.
pub(crate) fn reaches(view: &Mat4, centre: Vec3, radius: f32) -> bool {
    let clip = *view * centre.extend(1.0);
    // A tile's view is orthographic; anything else is taken as reaching it
    if (clip.w - 1.0).abs() > 1e-3 || !radius.is_finite() {
        return true;
    }
    let across = |row: usize| view.row(row).truncate().length() * radius;
    !(clip.x.abs() > 1.0 + across(0) || clip.y.abs() > 1.0 + across(1))
}

/// The scale and the offset a fit gives the tile of every cascade, which are its own tile's.
fn tile_of(fit: &Fit, eye: Vec3) -> Option<([f32; 4], [f32; 4])> {
    let values = fit.values(eye);
    let shared = values.get(SHARED)?;
    let register = |at: usize| <[f32; 4]>::try_from(shared.get(at..at + 4)?).ok();
    Some((register(SCALES)?, register(OFFSETS)?))
}

/// A sphere a little larger than this one, its centre moved to a whole texel of the tile a fit about it has: the texels then stay where they are in the world as the camera moves, and a shadow's edge does not crawl.
fn snapped(travel: Vec3, centre: Vec3, radius: f32) -> (Vec3, f32) {
    // Room for the move, of half a texel at most each way
    let radius = radius * (1.0 + 2.0 / TILE as f32);
    let texel = 2.0 * radius / TILE as f32;
    // The first two rows of a caster's view are the axes of its tile
    let view = Fit::of(travel, centre, radius).caster().view;
    let moved = [0, 1].into_iter().fold(centre, |centre, row| {
        let axis = view.row(row).truncate();
        let along = centre.dot(axis);
        centre + axis * ((along / texel).round() * texel - along)
    });
    (moved, radius)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_depth_of_the_tiles_spans_what_a_frame_draws_far_below_a_camera_in_the_air() {
        // A camera 420 m up looks down at ground no sphere of its cascades reaches; the sun is high and to one side.
        let camera = OrbitCamera {
            target: Vec3::new(0.0, 9.0, 416.0),
            distance: 10.0,
            yaw: -std::f32::consts::FRAC_PI_2,
            pitch: 0.4,
            ..OrbitCamera::default()
        };
        let engine = EngineConstants {
            sun_direction: Vec3::new(0.2, -0.5, 0.8).normalize(),
            ..EngineConstants::default()
        };
        let cycle = CycleShadow::default();
        let cascades = Cascades::about(&engine, &camera, 16.0 / 9.0, (cycle, ShadowFocus::FREE))
            .expect("the sun shines");
        let depth_of = |cascades: &Cascades, point: Vec3| cascades.depth.dot(point.extend(1.0));
        // The ground that lies across the last tile, straight along the light from its middle.
        let along = cascades.along();
        let middle = cascades.fits[CASCADES - 1]
            .caster()
            .view
            .inverse()
            .w_axis
            .truncate();
        let ground = middle + along * (middle.z / -along.z);
        assert!(ground.z.abs() < 1e-2, "{ground}");
        let (view, radius) = (cascades.views()[CASCADES - 1], 1.0);
        assert!(reaches(&view, ground, radius));
        assert!(
            depth_of(&cascades, ground) > 1.0,
            "the ground is past the tiles"
        );
        // Spanned to the ground and to a roof above it, both lie in the depth, in their order along the light, and what lay in it still does.
        let roof = ground + Vec3::Z * 300.0;
        let places = [ground, roof].map(|point| point.dot(along));
        let spanned = cascades.spanning((places[1] - 5.0, places[0] + 5.0));
        let (low, high) = (depth_of(&spanned, ground), depth_of(&spanned, roof));
        assert!(0.0 < high && high < low && low < 1.0, "{high} and {low}");
        let inside = depth_of(&spanned, middle);
        assert!(0.0 < inside && inside < 1.0);
        assert!(spanned.along().distance(along) < 1e-6);
        // A span inside the tiles' own changes nothing of it.
        let own = places[1].min(middle.dot(along));
        let kept = cascades.spanning((own, own));
        assert!((kept.depth - cascades.depth).abs().max_element() < 1e-6);
    }

    #[test]
    fn the_cascades_end_where_the_games_split_puts_them_scaled_by_the_cycles_multiplier() {
        let free = ShadowFocus::FREE;
        let one = ends(1.0, free);
        assert!(one.windows(2).all(|pair| pair[0] < pair[1]), "{one:?}");
        assert_eq!(one[CASCADES - 1], SHADOW_FAR);
        assert_eq!(shadow_reach(2.0, free), 2.0 * SHADOW_FAR);
        for (at, end) in one.iter().enumerate().take(CASCADES - 1) {
            let along = (at + 1) as f32 / CASCADES as f32;
            let even = SPLIT_NEAR + (SPLIT_FAR - SPLIT_NEAR) * along;
            let geometric = SPLIT_NEAR * (SPLIT_FAR / SPLIT_NEAR).powf(along);
            // Nine tenths of the way from the even split to the geometric one
            let drawn = (even - end) / (even - geometric);
            assert!((drawn - free.weight).abs() < 1e-4, "{at}: {drawn}");
            assert!((ends(2.0, free)[at] - 2.0 * end).abs() < 1e-3);
        }
    }
    /// The cascades of a camera on the ground looking level, under a sun high and to one side, as `cycle` says.
    fn level(cycle: CycleShadow) -> Cascades {
        let camera = OrbitCamera {
            target: Vec3::new(0.0, 10.0, 2.0),
            distance: 10.0,
            pitch: 0.0,
            far: 5000.0,
            ..OrbitCamera::default()
        };
        let engine = EngineConstants {
            sun_direction: Vec3::new(0.2, -0.5, 0.8).normalize(),
            ..EngineConstants::default()
        };
        Cascades::about(&engine, &camera, 16.0 / 9.0, (cycle, ShadowFocus::FREE))
            .expect("the sun shines")
    }

    // ⚠ This holds the code to the feed notes, not to the game: the numbers are the notes', worked out here from their rule.
    #[test]
    fn the_cascades_are_fed_the_split_the_first_scale_the_fade_and_the_softness_the_notes_give() {
        let plain = CycleShadow::default();
        // The split runs from half a metre to 256 m, each end between nine tenths of the way from the even split to the geometric one, times the cycle's multiplier.
        let (near, far, weight) = (0.5f32, 256.0f32, 0.9f32);
        let wanted: Vec<f32> = (1..=CASCADES)
            .map(|at| {
                let along = at as f32 / CASCADES as f32;
                let even = near + (far - near) * along;
                let geometric = near * (far / near).powf(along);
                1.5 * (even + (geometric - even) * weight)
            })
            .collect();
        let got = ends(1.5, ShadowFocus::FREE);
        for (got, wanted) in got.iter().zip(&wanted) {
            assert!((got - wanted).abs() < 1e-3, "{got} is not {wanted}");
        }
        assert_eq!(wanted[CASCADES - 1], 1.5 * 256.0);
        // The shadow is whole to half its reach and gone at its end, and past the half it is let go towards the last tile's edge: the word that says so is above one.
        let cascades = level(plain);
        let [by, from] = cascades.fade();
        let whole_at = |distance: f32| distance * by + from;
        assert!((whole_at(0.5 * cascades.far) - 1.0).abs() < 1e-4);
        assert!(whole_at(cascades.far).abs() < 1e-4);
        assert_eq!(cascades.far, 256.0);
        let eye = Vec3::new(0.0, 0.0, 2.0);
        let values = cascades.values(eye);
        let shared = &values[SHARED];
        assert_eq!((shared[3], shared[7]), (by, from));
        assert!(shared[11] > 1.0, "{}", shared[11]);
        // The taps are scattered over a half of each cascade's own radius at the hardest edge the cycle states, two and a half at the softest, and half way between at nought.
        for (softness, wanted) in [(-1.0, 0.5), (0.0, 1.5), (1.0, 2.5)] {
            let cycle = CycleShadow { softness, ..plain };
            assert_eq!(level(cycle).values(eye)["shadowParams2"][0], wanted);
        }
        // The cycle's scale of the first cascade widens its tile alone: a tile's scale is one over its width.
        let scaled = level(CycleShadow {
            cascade0: 2.0,
            ..plain
        });
        let width = |cascades: &Cascades, tile: usize| {
            1.0 / cascades.values(eye)[SHARED][SCALES + 4 * tile]
        };
        let ratio = width(&scaled, 0) / width(&cascades, 0);
        assert!((ratio - 2.0).abs() < 1e-3, "{ratio}");
        for tile in 1..CASCADES {
            assert_eq!(width(&scaled, tile), width(&cascades, tile));
        }
    }
}
