use std::path::PathBuf;

use or_io::gta6::headerless::{Bound, BoundChild, BoundGeometry, Bvh, ChildBound, Primitive};

use super::*;
use crate::state::document::Document;

const OPEN: u16 = 0xFFFF;
const IDENTITY: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 0.0],
];

/// A state holding `resource` as its one document, at `path`.
fn holding(resource: Resource, path: &str) -> AppState {
    let mut state = AppState::new();
    let payload = DocPayload::Gta6Drawable(Arc::new(resource));
    state.documents.push(Document::new(
        crate::state::DocumentId(1),
        Some(PathBuf::from(path)),
        payload,
    ));
    state.active_document = Some(crate::state::DocumentId(1));
    state
}

fn resource(state: &AppState) -> &Resource {
    match state
        .document(crate::state::DocumentId(1))
        .map(|d| &d.payload)
    {
        Some(DocPayload::Gta6Drawable(r)) => r,
        _ => panic!("a GTA VI body"),
    }
}

fn bound_of(state: &AppState) -> &Bound {
    match resource(state) {
        Resource::Bound(b) => b,
        Resource::DrawableWithBound(r) => r.bound.as_ref().expect("a composite"),
        other => panic!("a bound, not {other:?}"),
    }
}

fn primitives(state: &AppState) -> Vec<Primitive> {
    match &bound_of(state).children[0].bound {
        Some(Ok(ChildBound::Geometry(g))) => g.primitives.clone(),
        other => panic!("a geometry, not {other:?}"),
    }
}

/// A composite of one geometry child over a right triangle and a fourth vertex below its first
/// edge: triangle 0 over 0, 1, 2 and triangle 1 over 1, 3, 2, linked across their edge from 1 to 2.
fn two_triangles(bvh: bool) -> Resource {
    let geometry = BoundGeometry {
        box_min: [-1.0; 3],
        box_max: [1.0; 3],
        vertices: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.5, -1.0, -0.5],
        ],
        primitives: vec![
            Primitive::Triangle {
                vertices: [0, 1, 2],
                neighbours: [OPEN, 1, OPEN],
                edges: [0xFF, 9, 0xFF],
            },
            Primitive::Triangle {
                vertices: [1, 3, 2],
                neighbours: [OPEN, OPEN, 0],
                edges: [0xFF, 0xFF, 9],
            },
        ],
        material_ids: Vec::new(),
        primitive_materials: Vec::new(),
        bvh: bvh.then_some(Bvh {
            box_min: [-1.0; 3],
            box_max: [1.0; 3],
            nodes: 3,
            leaves: 2,
        }),
        unknown_shapes: Vec::new(),
    };
    Resource::Bound(Bound {
        radius: 2.0,
        box_min: [-1.0; 3],
        box_max: [1.0; 3],
        centroid: [0.0; 3],
        children: vec![BoundChild {
            matrix: IDENTITY,
            flags: Some([0x13, 0]),
            bound: Some(Ok(ChildBound::Geometry(geometry))),
            material_id: None,
        }],
        bvh: None,
    })
}

#[test]
fn a_rewired_triangle_links_across_its_new_edge_and_undoes_whole() {
    let mut state = holding(two_triangles(true), "0x1010.bound");
    let read = primitives(&state);
    let rewire = CollisionEdit::Rewire {
        child: 0,
        primitive: 1,
        vertices: [1, 0, 3],
    };
    state
        .edit_gta6_collision(crate::state::DocumentId(1), rewire)
        .expect("a triangle of a geometry with a BVH");
    let now = primitives(&state);
    assert!(
        matches!(
            now[1],
            Primitive::Triangle {
                vertices: [1, 0, 3],
                neighbours: [0, OPEN, OPEN],
                ..
            }
        ),
        "{now:?}"
    );
    assert!(
        matches!(
            now[0],
            Primitive::Triangle {
                neighbours: [1, OPEN, OPEN],
                ..
            }
        ),
        "the first triangle now links across 0 to 1 and no longer across 1 to 2: {now:?}"
    );
    let twice = CollisionEdit::Rewire {
        child: 0,
        primitive: 1,
        vertices: [1, 1, 3],
    };
    assert!(
        state
            .edit_gta6_collision(crate::state::DocumentId(1), twice)
            .is_err(),
        "a vertex twice"
    );
    assert_eq!(state.undo().as_deref(), Some("Rewired a triangle"));
    assert_eq!(primitives(&state), read);
    assert!(state.redo().is_some());
    assert_eq!(primitives(&state), now);

    let mut plain = holding(two_triangles(false), "0x1010.bound");
    assert!(
        plain
            .edit_gta6_collision(crate::state::DocumentId(1), rewire)
            .is_err(),
        "no BVH: shrunk vertices"
    );
    assert!(plain.undo().is_none(), "a refused edit made no step");
}
