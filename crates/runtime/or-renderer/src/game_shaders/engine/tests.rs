use super::*;

#[test]
fn the_world_view_and_projection_compose_in_that_order() {
    let scene = EngineConstants {
        world: Mat4::from_scale(Vec3::splat(2.0)),
        view: Mat4::from_translation(Vec3::new(0.0, 0.0, -5.0)),
        projection: Mat4::IDENTITY,
        ..EngineConstants::default()
    };
    let values = scene.values();
    // Scaled first, then moved: a point at one lands at two, then at minus three
    let point = scene.view * scene.world * glam::Vec4::new(0.0, 0.0, 1.0, 1.0);
    assert_eq!(point.z, -3.0);
    assert_eq!(values["gWorldViewProj"], columns(scene.view * scene.world));
    assert_ne!(
        values["gWorldViewProj"],
        columns(scene.world * scene.view),
        "the order matters"
    );
}

#[test]
fn how_near_and_how_far_a_projection_sees_is_read_back_from_it_whichever_way_it_maps_depth() {
    let standard = Mat4::perspective_rh(1.0, 1.0, 0.1, 250.0);
    let (near, far) = near_far(&standard);
    assert!(
        (near - 0.1).abs() < 1e-4 && (far - 250.0).abs() < 0.05,
        "{near} {far}"
    );
    // The projection the viewport draws with: a nearer surface has the greater depth
    let (n, f) = (0.25_f32, 80.0_f32);
    let reversed = Mat4::from_cols(
        glam::Vec4::new(1.0, 0.0, 0.0, 0.0),
        glam::Vec4::new(0.0, 1.0, 0.0, 0.0),
        glam::Vec4::new(0.0, 0.0, n / (f - n), -1.0),
        glam::Vec4::new(0.0, 0.0, n * f / (f - n), 0.0),
    );
    let (near, far) = near_far(&reversed);
    assert!(
        (near - n).abs() < 1e-4 && (far - f).abs() < 0.01,
        "{near} {far}"
    );
}

#[test]
fn a_cut_out_surface_is_discarded_below_the_engines_alpha_references() {
    let values = EngineConstants::default().values();
    assert_eq!(values["gAlphaRefVec0"][0], 90.0 / 255.0);
    assert_eq!(values["gAlphaRefVec0"][1], 128.0 / 255.0);
    assert_eq!(values["gAlphaRefVec1"][3], 32.0 / 255.0);
}
