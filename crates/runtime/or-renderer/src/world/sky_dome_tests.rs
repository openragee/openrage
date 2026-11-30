use super::*;

fn assert_close(actual: f32, expected: f32, tolerance: f32) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} is not within {tolerance} of {expected}"
    );
}

fn assert_close3(actual: Vec3, expected: Vec3, tolerance: f32) {
    assert!(
        (actual - expected).abs().max_element() <= tolerance,
        "{actual:?} is not within {tolerance} of {expected:?}"
    );
}

fn read_f32(bytes: &[u8; BLOCK_BYTES], offset: usize) -> f32 {
    let mut lane = [0u8; 4];
    lane.copy_from_slice(&bytes[offset..offset + 4]);
    f32::from_le_bytes(lane)
}

/// The variable table's defaults, except a sun size of 2.0 so that the sun and the moon differ.
fn variables() -> SkyVariables {
    SkyVariables {
        sun_disc_gate: 1.0,
        moon_disc_gate: 1.0,
        row_fc: 0.0,
        atmosphere_a_colour: Vec3::new(0.184, 1.0, 0.494),
        atmosphere_a_scale: 0.2,
        atmosphere_b_colour: Vec3::new(0.072, 0.35, 1.0),
        atmosphere_b_scale: 0.1,
        atmosphere_boost: 1.0,
        sun_size: 2.0,
        row_194: 1.0,
        moon_colour: Vec3::ONE,
        moon_size: 2.5,
        row_164: 1.0,
        stars_on: 1.0,
        point_star_strength: 1.0,
        point_star_size: 1.0,
        layer_strength: [1.0; 3],
        twinkle_rate: 1.0,
        row_ec: 1.0,
        row_10c: 1.0,
        point_star_strength_boost: 1.0,
        point_star_size_boost: 1.0,
        layer_boost: [1.0; 3],
    }
}

fn identity_sky() -> SkyMatrix {
    SkyMatrix {
        rotation_rows: [Vec4::X, Vec4::Y, Vec4::Z, Vec4::W],
        fourth_row: Vec4::W,
    }
}

fn view(camera: Vec3, ground_height: f32) -> DomeView {
    DomeView {
        camera,
        ground_height,
        sky: identity_sky(),
        texture_width: None,
    }
}

fn bodies(sun: Vec3, moon: Vec3, night_weight: f32) -> Bodies {
    Bodies {
        sun,
        moon,
        night_weight,
    }
}

fn main_call() -> DomeCall {
    DomeCall::from_words(0, MAIN_VIEW_FLAGS)
}

#[test]
fn the_sky_inverse_is_by_cofactors_not_a_transpose() {
    // 90 degrees about z: rows (0, -1, 0), (1, 0, 0), (0, 0, 1); inverse rows (0, 1, 0), (-1, 0, 0), (0, 0, 1).
    let turn = [
        Vec4::new(0.0, -1.0, 0.0, 0.0),
        Vec4::new(1.0, 0.0, 0.0, 0.0),
        Vec4::Z,
        Vec4::W,
    ];
    let inverse = inverse_rows(&turn);
    assert_close3(inverse[0], Vec3::Y, 1e-6);
    assert_close3(inverse[1], -Vec3::X, 1e-6);
    assert_close3(inverse[2], Vec3::Z, 1e-6);
    // diag(2, 4, 8): inverse diag(0.5, 0.25, 0.125); a transpose would leave diag(2, 4, 8).
    let scaled = [
        Vec4::new(2.0, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 4.0, 0.0, 0.0),
        Vec4::new(0.0, 0.0, 8.0, 0.0),
        Vec4::W,
    ];
    let inverse = inverse_rows(&scaled);
    assert_close3(inverse[0], Vec3::new(0.5, 0.0, 0.0), 1e-6);
    assert_close3(inverse[1], Vec3::new(0.0, 0.25, 0.0), 1e-6);
    assert_close3(inverse[2], Vec3::new(0.0, 0.0, 0.125), 1e-6);
    // A singular matrix gives zero rows, not infinities.
    assert_eq!(inverse_rows(&[Vec4::ZERO; 4]), [Vec3::ZERO; 3]);
}

#[test]
fn the_bytes_sit_at_the_block_offsets() {
    let mut v = view(Vec3::new(100.0, 200.0, 50.0), 10.0);
    v.sky.fourth_row = Vec4::new(1.0, 2.0, 3.0, 4.0);
    let block = fill_dome_block(
        &variables(),
        &SkyTunables::image_defaults(),
        &bodies(Vec3::Z, Vec3::Y, 0.0),
        &v,
        main_call(),
        0,
    );
    let bytes = block.to_bytes();
    assert_eq!(bytes.len(), 0x1a0);
    // sun (0, 0, 1) at 0x00..0x0c; moon (0, 1, 0): y at 0x14.
    assert_eq!(read_f32(&bytes, 0x08), 1.0);
    assert_eq!(read_f32(&bytes, 0x14), 1.0);
    // Rotation row 1 = (0, 1, 0, 0): y at 0x64; inverse row 2 z at 0xb8; fourth row w at 0xcc.
    assert_eq!(read_f32(&bytes, 0x64), 1.0);
    assert_eq!(read_f32(&bytes, 0xb8), 1.0);
    assert_eq!(read_f32(&bytes, 0xcc), 4.0);
    // P0 = (100, 200, 10) at 0xd0..0xdc, the point-star switch at 0xdc.
    assert_eq!(read_f32(&bytes, 0xd0), 100.0);
    assert_eq!(read_f32(&bytes, 0xd8), 10.0);
    assert_eq!(read_f32(&bytes, 0xdc), 1.0);
    // 1/4000 at 0xec, the sun's z 20010 at 0x108, 0.8 at 0x190, 1 / 500^2 = 4.0e-6 at 0x198.
    assert_eq!(read_f32(&bytes, 0xec), 2.5e-4);
    assert_close(read_f32(&bytes, 0x108), 20010.0, 1e-2);
    assert_eq!(read_f32(&bytes, 0x190), 0.8);
    assert_eq!(read_f32(&bytes, 0x198), 4.0e-6);
    // 0x150..0x160 is no row: zero.
    assert!(bytes[0x150..0x160].iter().all(|byte| *byte == 0));
}
