use super::*;

fn quad(min: [i16; 2], max: [i16; 2], kind: u8) -> WaterQuad {
    WaterQuad {
        min,
        max,
        alpha: [26; 4],
        z: 0.0,
        kind,
        ocean: false,
        invisible: false,
        limited_depth: false,
        no_stencil: false,
    }
}

type Mesh = (Vec<MeshVertex>, Vec<u32>);

fn plain(quads: &[WaterQuad], eye: [f32; 2]) -> Mesh {
    mesh(quads, Vec3::new(eye[0], eye[1], 0.0), 10_000.0, None)
}

fn triangles(mesh: &Mesh) -> impl Iterator<Item = [Vec3; 3]> + '_ {
    (mesh.1.chunks(3)).map(|t| [t[0], t[1], t[2]].map(|k| Vec3::from(mesh.0[k as usize].position)))
}

/// The area the mesh covers from above, each of its triangles counter-clockwise.
fn area(mesh: &Mesh) -> f32 {
    triangles(mesh)
        .map(|[a, b, c]| {
            let twice = (b - a).cross(c - a).z;
            assert!(twice > 0.0, "a triangle faces down: {a} {b} {c}");
            twice / 2.0
        })
        .sum()
}

#[test]
fn a_quad_is_cut_along_one_grid_so_its_neighbour_shares_the_points_of_their_edge() {
    let (below, above) = (quad([0, 0], [100, 50], 0), quad([0, 50], [100, 100], 0));
    let edge = |mesh: &Mesh| {
        let mut xs: Vec<u32> = (mesh.0.iter())
            .filter(|v| v.position[1] == 50.0)
            .map(|v| v.position[0].to_bits())
            .collect();
        xs.sort_unstable();
        xs.dedup();
        xs
    };
    let near = plain(&[below], [50.0, 50.0]);
    assert!((area(&near) - 5_000.0).abs() < 0.1);
    let xs = edge(&near);
    assert_eq!(xs.len(), 8, "every 16 m and the two corners");
    assert_eq!(xs, edge(&plain(&[above], [50.0, 50.0])));
    // Farther from the camera the cells are coarse, and past the middle reach coarser, and the quad keeps its area.
    let middle = plain(&[below], [2_000.0, 0.0]);
    assert!((area(&middle) - 5_000.0).abs() < 0.1);
    assert_eq!(edge(&middle).len(), 3);
    let far = plain(&[below], [5_000.0, 0.0]);
    assert!((area(&far) - 5_000.0).abs() < 0.1);
    assert_eq!(edge(&far).len(), 2);
}
