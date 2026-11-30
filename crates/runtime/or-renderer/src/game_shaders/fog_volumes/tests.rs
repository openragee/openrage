use super::*;

fn volume() -> FogVolume {
    FogVolume {
        position: Vec3::new(1.0, 2.0, 3.0),
        scale: Vec3::ONE,
        rotation: Vec3::ZERO,
        range: 4.0,
        density: 50.0,
        falloff: 2.0,
        tint: Vec3::new(0.5, 0.25, 1.0),
        hdr_mult: 2.0,
        light: FogLight::DayFog,
        ground_tint: false,
    }
}

fn sky() -> FogSky {
    FogSky {
        sun: Vec3::new(4.0, 2.0, 1.0),
        sun_height: 0.5,
        day_fog: 3.0,
        ground: Vec3::new(0.5, 1.0, 0.0),
    }
}

#[test]
fn the_registers_hold_the_rows_of_the_matrix_the_pass_takes_a_point_by() {
    let fog = FogVolume {
        scale: Vec3::new(3.0, 1.0, 2.0),
        rotation: Vec3::new(0.2, -0.4, 0.7),
        ..volume()
    };
    let values: BTreeMap<_, _> = fog.values(&sky()).into_iter().collect();
    // The pass dots a point with each register to find a coordinate of the point it moves to
    let moved = |name: &str, point: Vec3| {
        let registers = &values[name];
        Vec3::from_array([0, 1, 2].map(|j| {
            let row = &registers[4 * j..4 * j + 3];
            point.dot(Vec3::from_slice(row))
        }))
    };
    let point = Vec3::new(0.3, -0.8, 1.1);
    assert!((moved("fogVolumeTransform", point) - fog.transform() * point).length() < 1e-5);
    assert!(
        (moved("fogVolumeInvTransform", fog.transform() * point) - point).length() < 1e-5,
        "the inverse does not take a point back"
    );
}
