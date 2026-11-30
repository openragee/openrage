use glam::Vec3;

use super::*;

#[test]
fn a_sphere_is_held_only_while_no_plane_cuts_it() {
    let frustum = Frustum::of(FlyCamera::default().view_proj(1.0));
    assert!(frustum.holds_sphere(Vec3::new(0.0, 10.0, 0.0), 1.0));
    let edge = -10.0 * 30f32.to_radians().tan();
    // On the left plane it is seen and not held; behind the camera it is neither
    assert!(frustum.sees_sphere(Vec3::new(edge, 10.0, 0.0), 1.0));
    assert!(!frustum.holds_sphere(Vec3::new(edge, 10.0, 0.0), 1.0));
    assert!(!frustum.holds_sphere(Vec3::new(0.0, -10.0, 0.0), 1.0));
}
