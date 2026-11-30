//! GTA VI's law of a local light, `E = I · w · a / d²` with the window `w = (1 − (d²/R²)²)²` and a
//! spot's angular factor `a`, drawn by passes that fade a light by `(1 − d²/r²)^e` and a straight
//! ramp across the cone: each light as a few nested volumes whose sum follows the law.

/// The exponent every nested volume fades by.
pub const SHELL_EXPONENT: f32 = 2.0;

/// Each nested volume: its radius squared as a share of the light's, and its strength times `R²`.
/// A least-squares fit of `(1 − t²)²/t`, `t = d²/R²`, between `R/32` and `R`; how near it keeps is
/// `the_shells_follow_the_window_over_the_distance_squared`.
pub const SHELLS: [(f32, f32); 8] = [
    (1.0, 4.426_201),
    (0.4, 7.504_387),
    (0.16, 16.259_49),
    (0.064, 43.694_015),
    (0.025_6, 106.876_38),
    (0.010_24, 267.191_7),
    (0.004_096, 683.169_2),
    (0.001_638_4, 1_558.555_3),
];

/// A spot's angular factor at `x`, how far a direction lies from the outer cone (0) to the inner (1).
pub fn angular(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * (x - x * x + x.powi(4) * (3.0 - 2.0 * x * x))
}

/// The cones a spot of half angles `inner` and `outer` (degrees) is drawn as, each fading straight
/// from its outer edge to `inner`, as its outer half angle and its share of the light: two ramps
/// whose sum meets [`angular`] at the cone's edge, half way across it and inside it.
pub fn spot_cones(inner: f32, outer: f32) -> [(f32, f32); 2] {
    let (cos_in, cos_out) = (inner.to_radians().cos(), outer.to_radians().cos());
    if cos_in <= cos_out {
        return [(outer, 1.0), (outer, 0.0)];
    }
    let half_way = (cos_out + (cos_in - cos_out) / 2.0).acos().to_degrees();
    let wide = 2.0 * angular(0.5);
    [(outer, wide), (half_way, 1.0 - wide)]
}
