//! A model as a title hands it, the game's own vertex bytes with their layout, made ready for the
//! device's store, which takes those bytes as they are: done on a reading thread, never on the
//! frame's.

use glam::Vec3;
use or_io::half::half_to_f32;
use std::sync::Arc;

use or_world::model::{
    Element, ElementFormat, Mesh, Model, Semantic, Surface, TextureAsk, VertexLayout,
};
use or_world::pick::{Shape, ShapeLod};

/// GTA V shader and material bindings for a mesh drawn by the game's own programs.
#[derive(Debug, Clone, Default)]
pub struct Gta5ShadedMesh {
    /// Every texture its material binds, each by the hash of its sampler's name, where its title's record states them.
    pub maps: Vec<(u32, TextureAsk)>,
    /// Its shader as its file states it, where its title's record does: what the game's own programs draw it with.
    pub shader: Option<Arc<or_renderer::game_shaders::gta5::Shader>>,
}

/// GTA V lights carried by a model, and the box they are matched against a map's far lights by.
#[derive(Debug, Clone, Default)]
pub struct Gta5ShadedModel {
    pub lights: Arc<[or_world_gta5::lights::ModelLight]>,
    pub light_box: Option<(Vec3, Vec3)>,
}

/// One mesh as the device's store takes it: its file's vertex bytes with their layout.
#[derive(Debug, Clone)]
pub struct ArrivedMesh {
    pub layout: VertexLayout,
    pub vertices: Vec<u8>,
    /// Three a triangle.
    pub indices: Vec<u32>,
    pub surface: Surface,
    /// GTA V shaded-mode payload, present when the title's record supplies maps or a shader.
    pub gta5: Option<Gta5ShadedMesh>,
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
    /// GTA V shaded-mode model lights, present when the title's record carries lights or a light box.
    pub gta5: Option<Gta5ShadedModel>,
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
pub fn arrived(mut model: Model) -> Option<ArrivedModel> {
    let (mut lods, mut shapes) = (Vec::new(), Vec::new());
    for (level, lod) in std::mem::take(&mut model.lods).into_iter().enumerate() {
        let mut shape = ShapeLod::until(lod.distance);
        let mut meshes = Vec::with_capacity(lod.meshes.len());
        for (place, mesh) in lod.meshes.into_iter().enumerate() {
            let Some(at) = positions(&mesh) else {
                continue;
            };
            shape.push(at, &mesh.indices);
            // By its place in the model as its title read it, whatever meshes were left out before it.
            let maps = or_renderer::game_shaders::gta5::maps(&model, level, place);
            let shader =
                or_renderer::game_shaders::gta5::shader(&model, level, place).map(Arc::new);
            let gta5 =
                (!maps.is_empty() || shader.is_some()).then_some(Gta5ShadedMesh { maps, shader });
            meshes.push(ArrivedMesh {
                layout: mesh.layout,
                vertices: mesh.vertices,
                indices: mesh.indices,
                surface: mesh.surface,
                gta5,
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
    let record = model.title.as_ref();
    let record = record.and_then(|title| title.downcast_ref::<or_world_gta5::Materials>());
    let gta5 = record.map(|record| Gta5ShadedModel {
        lights: record.lights.clone().into(),
        light_box: record.light_box,
    });
    (!lods.is_empty()).then_some(ArrivedModel {
        lods,
        shape: Arc::new(Shape { lods: shapes }),
        gta5,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use or_world::model::{AssetKey, Lod};
    use or_world_gta5::{Bound, DrawnBy, Material, Materials};

    /// A triangle of three floats a position, drawn by `indices`.
    fn triangle(indices: [u32; 3]) -> Mesh {
        let corners = [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        Mesh {
            layout: VertexLayout {
                stride: 12,
                elements: vec![Element {
                    semantic: Semantic::Position,
                    format: ElementFormat::F32x3,
                    offset: 0,
                }],
            },
            vertices: (corners.iter().flatten())
                .flat_map(|n| n.to_le_bytes())
                .collect(),
            indices: indices.to_vec(),
            surface: Surface::default(),
        }
    }

    #[test]
    fn a_mesh_arrives_with_its_files_bytes_and_the_maps_its_own_shader_binds() {
        let ask = |name: u64| TextureAsk {
            scope: AssetKey(9),
            name,
            pixels: u32::MAX,
        };
        let shader = |sampler: u32, name: u64| Material {
            shader: 1,
            preset: 0,
            draw_bucket: 0,
            parameters: Vec::new(),
            textures: vec![Bound {
                parameter: sampler,
                texture: String::new(),
                embedded: false,
                ask: ask(name),
            }],
        };
        let drawn_by = |material: u16| DrawnBy {
            material: Some(material),
            ..DrawnBy::default()
        };
        // Three meshes of one level, each drawn by a shader of its own; the first names a vertex past its last and is left out.
        let whole = triangle([0, 1, 2]);
        let model = Model {
            lods: vec![Lod {
                distance: 80.0,
                meshes: vec![triangle([0, 1, 3]), whole.clone(), whole.clone()],
            }],
            title: Some(Arc::new(Materials {
                materials: vec![shader(10, 100), shader(11, 101), shader(12, 102)],
                of: vec![vec![drawn_by(0), drawn_by(1), drawn_by(2)]],
                ..Materials::default()
            })),
        };
        let arrived = arrived(model).expect("two meshes arrive");
        let meshes = &arrived.lods[0].meshes;
        assert_eq!(meshes.len(), 2);
        // The bytes are the file's, and each mesh's maps are its own shader's, whatever was left out before it.
        assert_eq!(meshes[0].vertices, whole.vertices);
        assert_eq!(meshes[0].layout, whole.layout);
        let first = meshes[0].gta5.as_ref().expect("first shaded payload");
        let second = meshes[1].gta5.as_ref().expect("second shaded payload");
        assert_eq!(first.maps, [(11, ask(101))]);
        assert_eq!(second.maps, [(12, ask(102))]);
        // And each carries its shader as the file states it.
        let shader = first.shader.as_ref().expect("its shader");
        assert_eq!(
            (shader.effect, shader.bucket, shader.skinned),
            (1, 0, false)
        );
        assert_eq!(arrived.bytes(), 2 * (36 + 12));
        // A model of a title that states no such record binds none, and one no mesh of which stands arrives as nothing.
        let bare = Model {
            lods: vec![Lod {
                distance: 80.0,
                meshes: vec![whole],
            }],
            title: None,
        };
        let plain = super::arrived(bare).expect("it arrives");
        assert!(plain.lods[0].meshes[0].gta5.is_none());
        let none = Model {
            lods: vec![Lod {
                distance: 80.0,
                meshes: vec![triangle([0, 1, 3])],
            }],
            title: None,
        };
        assert!(super::arrived(none).is_none());
    }
}
