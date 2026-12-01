//! A model as a title hands it, the game's own vertex bytes with their layout, made ready for the
//! device's store, which takes those bytes as they are: done on a reading thread, never on the
//! frame's.

use glam::Vec3;
use or_io::half::half_to_f32;
use std::sync::Arc;

use or_world::model::{Element, ElementFormat, Mesh, Model, Semantic, Surface, VertexLayout};
use or_world::pick::{Shape, ShapeLod};

/// One mesh as the device's store takes it: its file's vertex bytes with their layout.
#[derive(Debug, Clone)]
pub struct ArrivedMesh {
    pub layout: VertexLayout,
    pub vertices: Vec<u8>,
    /// Three a triangle.
    pub indices: Vec<u32>,
    pub surface: Surface,
}

/// One level of detail, drawn while the camera is nearer than `until` metres.
#[derive(Debug, Clone)]
pub struct ArrivedLod {
    pub until: f32,
    pub meshes: Vec<ArrivedMesh>,
}

/// A model read, the most detailed level first.
#[derive(Debug, Clone, Default)]
pub struct ArrivedModel {
    pub lods: Vec<ArrivedLod>,
    /// The same levels as the triangles a pick tests, which the session keeps while the device holds the model.
    pub shape: Arc<Shape>,
}

impl ArrivedModel {
    /// The bytes its vertices and indices take on the device.
    pub fn bytes(&self) -> u64 {
        let meshes = self.lods.iter().flat_map(|lod| &lod.meshes);
        meshes
            .map(|mesh| (mesh.vertices.len() + std::mem::size_of_val(&*mesh.indices)) as u64)
            .sum()
    }
}

/// The position the element `element` of the vertex that starts at `vertex` states; `None` where the bytes end before it does or it is stored as no three numbers.
fn position_of(vertex: &[u8], element: &Element) -> Option<Vec3> {
    let at = element.offset as usize;
    let bytes = vertex.get(at..at + element.format.size() as usize)?;
    let float = |n: usize| f32::from_le_bytes([bytes[n], bytes[n + 1], bytes[n + 2], bytes[n + 3]]);
    let half = |n: usize| half_to_f32(u16::from_le_bytes([bytes[n], bytes[n + 1]]));
    match element.format {
        ElementFormat::F32x3 | ElementFormat::F32x4 => {
            Some(Vec3::new(float(0), float(4), float(8)))
        }
        ElementFormat::F16x3 | ElementFormat::F16x4 => Some(Vec3::new(half(0), half(2), half(4))),
        _ => None,
    }
}

/// Where each vertex of `mesh` stands; `None` where it states no position, no vertex, a position that is no number, or an index past its vertices.
// ⚠ The mesh itself is not decoded: the device reads its file's bytes, and what a mesh lacks (a normal, a coordinate) the plain program is fed a default for.
pub fn positions(mesh: &Mesh) -> Option<Vec<Vec3>> {
    let stride = mesh.layout.stride as usize;
    let position = (mesh.layout.elements.iter()).find(|e| e.semantic == Semantic::Position)?;
    let count = mesh.vertex_count();
    if count == 0 || mesh.indices.is_empty() || !mesh.indices.len().is_multiple_of(3) {
        return None;
    }
    if mesh.indices.iter().any(|index| *index as usize >= count) {
        return None;
    }
    let mut positions = Vec::with_capacity(count);
    for vertex in mesh.vertices.chunks_exact(stride) {
        let at = position_of(vertex, position)?;
        if !at.is_finite() {
            return None;
        }
        positions.push(at);
    }
    Some(positions)
}

/// `model` as the store takes it, a level that holds no mesh a pick can stand on left out; `None` where no level is left.
pub fn arrived(model: Model) -> Option<ArrivedModel> {
    let (mut lods, mut shapes) = (Vec::new(), Vec::new());
    for lod in model.lods {
        let mut shape = ShapeLod::until(lod.distance);
        let mut meshes = Vec::with_capacity(lod.meshes.len());
        for mesh in lod.meshes {
            let Some(at) = positions(&mesh) else {
                continue;
            };
            shape.push(at.into_iter(), &mesh.indices);
            meshes.push(ArrivedMesh {
                layout: mesh.layout,
                vertices: mesh.vertices,
                indices: mesh.indices,
                surface: mesh.surface,
            });
        }
        if !meshes.is_empty() {
            lods.push(ArrivedLod {
                until: lod.distance,
                meshes,
            });
            shapes.push(shape);
        }
    }
    (!lods.is_empty()).then_some(ArrivedModel {
        lods,
        shape: Arc::new(Shape { lods: shapes }),
    })
}
