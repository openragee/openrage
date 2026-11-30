use super::*;
use crate::particle_models::ModelVertex;

fn vertex(x: f32, y: f32) -> ModelVertex {
    ModelVertex {
        position: [x, y, 0.0],
        normal: [0.0, 0.0, 1.0],
        uv: [0.0, 0.0],
    }
}

/// A square of side one as two triangles.
fn square() -> Arc<ModelGeometry> {
    Arc::new(ModelGeometry {
        vertices: vec![
            vertex(-0.5, -0.5),
            vertex(0.5, -0.5),
            vertex(0.5, 0.5),
            vertex(-0.5, 0.5),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        size: [1.0; 3],
    })
}

fn instance(x: f32, y: f32) -> ModelInstance {
    ModelInstance {
        position: [x, y, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
        color: [1.0, 0.0, 0.0, 1.0],
    }
}

fn laid_out(instances: &[ModelInstance]) -> Vec<WorldVertex> {
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    lay_out(&square(), instances, &mut vertices, &mut indices);
    vertices
}

#[test]
fn an_instance_puts_the_mesh_in_the_world_scaled_then_turned_then_moved() {
    let turn = std::f32::consts::FRAC_1_SQRT_2;
    let moved = ModelInstance {
        position: [10.0, 0.0, 0.0],
        rotation: [0.0, 0.0, turn, turn],
        scale: [2.0, 1.0, 1.0],
        color: [0.1, 0.2, 0.3, 0.4],
    };
    let vertices = laid_out(&[moved]);
    // The corner (0.5, -0.5) is stretched to (1, -0.5), then a quarter turn about z takes it to (0.5, 1)
    assert!(
        vertices[1]
            .position
            .abs_diff_eq(Vec3::new(10.5, 1.0, 0.0), 1e-5),
        "{:?}",
        vertices[1].position
    );
    assert!(vertices[1].normal.abs_diff_eq(Vec3::Z, 1e-5));
    assert_eq!(vertices[1].colour, [0.1, 0.2, 0.3, 0.4]);
}
#[test]
fn a_normal_of_a_stretched_model_follows_the_surface() {
    // A slope of one stretched twice as wide in x leans half as far
    let geometry = ModelGeometry {
        vertices: vec![ModelVertex {
            position: [0.0; 3],
            normal: Vec3::new(1.0, 0.0, 1.0).normalize().into(),
            uv: [0.0; 2],
        }],
        indices: vec![0],
        size: [1.0; 3],
    };
    let stretched = ModelInstance {
        scale: [2.0, 1.0, 1.0],
        ..instance(0.0, 0.0)
    };
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    lay_out(&geometry, &[stretched], &mut vertices, &mut indices);
    let expected = Vec3::new(0.5, 0.0, 1.0).normalize();
    assert!(vertices[0].normal.abs_diff_eq(expected, 1e-5));
}
