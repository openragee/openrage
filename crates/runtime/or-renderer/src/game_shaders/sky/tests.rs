use super::*;

/// The coordinate the lighting shaders look a direction up at: the two paraboloids side by side.
fn shader_coord(reflection: Vec3) -> glam::Vec2 {
    let scale = 1.0 + reflection.z.abs();
    if reflection.z > 0.0 {
        glam::Vec2::new(
            0.75 + 0.25 * reflection.x / scale,
            0.5 - 0.5 * reflection.y / scale,
        )
    } else {
        glam::Vec2::new(
            0.25 - 0.25 * reflection.x / scale,
            0.5 - 0.5 * reflection.y / scale,
        )
    }
}

#[test]
fn a_texel_looks_where_the_shaders_look_it_up() {
    for direction in [
        Vec3::new(0.3, -0.5, 0.8),
        Vec3::new(-0.7, 0.1, 0.4),
        Vec3::new(0.2, 0.9, -0.3),
        Vec3::new(-0.5, -0.5, -0.7),
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::new(0.0, 0.0, -1.0),
    ] {
        let direction = direction.normalize();
        let at = shader_coord(direction);
        let back = paraboloid_direction(at.x, at.y).expect("inside a paraboloid");
        assert!(
            (back - direction).length() < 1e-4,
            "{direction} -> {at} -> {back}"
        );
    }
    // A corner of the map is outside both
    assert!(paraboloid_direction(0.0, 0.0).is_none());
}
