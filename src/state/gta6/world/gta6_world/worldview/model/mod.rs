//! A model as a worker read it: every level of detail its body holds, each mesh with the colour map
//! and the bucket its shader states.

use std::collections::HashMap;
use std::fs::File;
use std::sync::Arc;

use or_io::container::rpf::{read_rpf9_body, Rpf9BodyKind, Rpf9ZlibRun};
use or_io::gta6::headerless::{self, Drawable, Entry, Resource};
use or_renderer::MeshVertex;
use or_world::pick::{Shape, ShapeLod};
use or_world_gta6::index::{ModelRef, WorldIndex};

use super::texture::Places;

use or_world_gta6::material::material_of;
pub use or_world_gta6::material::CpuMaterial;

/// The bytes a model's body is read to.
const BODY_LIMIT: u64 = 512 << 20;
/// What the name of a drawable that is a far stand-in of a plant holds: it is never drawn as a model.
const STAND_IN: &str = "_imposter";

/// A model on the CPU: its levels of detail, from the highest down.
pub struct CpuModel {
    pub lods: Vec<CpuLod>,
    /// Its levels as the triangles a click is tested against, kept while the device holds the model.
    pub shape: Arc<Shape>,
}

/// One level of a model, drawn while its instance is nearer than `until` metres; the last is drawn for ever.
pub struct CpuLod {
    pub until: f32,
    pub meshes: Vec<CpuMesh>,
}

/// One mesh of a level, before it is on the device.
pub struct CpuMesh {
    pub vertices: Vec<MeshVertex>,
    pub indices: Vec<u32>,
    pub material: CpuMaterial,
    pub bucket: Bucket,
}

/// How a mesh is drawn, as its material states it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Bucket {
    #[default]
    Opaque,
    Cutout,
    Blend,
    Decal,
}

impl Bucket {
    /// The bucket of a material whose draw bucket byte is `byte`; `None` for one that draws no colour.
    fn of(byte: u8) -> Option<Self> {
        // ⚠ The high bit marks a material drawn in batches: it is no part of the bucket.
        match byte & 0x7F {
            1 => Some(Self::Blend),
            2 => Some(Self::Decal),
            3 => Some(Self::Cutout),
            // Masks that keep water out of a hull, and a surface that marks water for the game's own pass.
            4..=6 => None,
            _ => Some(Self::Opaque),
        }
    }
}

impl CpuModel {
    /// The bytes of its vertices and indices.
    pub fn bytes(&self) -> u64 {
        let meshes = self.lods.iter().flat_map(|lod| &lod.meshes);
        meshes
            .map(|m| (size_of_val(&*m.vertices) + size_of_val(&*m.indices)) as u64)
            .sum()
    }
}

/// `drawable` as a model: each level that holds a mesh, with the distance its body states, each
/// mesh's bucket from its shader's byte of `buckets`; a water mask's mesh is dropped, and so is
/// every mesh of a far stand-in.
pub(super) fn model_of(
    drawable: &Drawable,
    buckets: &[u8],
    srgb: &dyn Fn(u64) -> Option<bool>,
) -> CpuModel {
    // ⚠ A stand-in's texture is an atlas of views of its plant, one a cell: drawn as a mesh its coordinates span every cell, which shows as pale speckles.
    if drawable.name.contains(STAND_IN) {
        let nothing = CpuLod {
            until: f32::INFINITY,
            meshes: Vec::new(),
        };
        return CpuModel {
            lods: vec![nothing],
            shape: Arc::default(),
        };
    }
    let materials: Vec<Option<(CpuMaterial, Bucket)>> = (drawable.shaders.iter().enumerate())
        .map(|(at, shader)| {
            let byte = buckets.get(at).copied().unwrap_or(0);
            let bucket = Bucket::of(byte)?;
            Some((material_of(shader, srgb), bucket))
        })
        .collect();
    let mut lods = Vec::new();
    for (level, models) in drawable.levels.iter().enumerate() {
        let Some(models) = models.as_ref().filter(|models| !models.is_empty()) else {
            continue;
        };
        let gta6 = crate::state::gta6::session::Gta6Session::default();
        let read =
            crate::render::gta6_drawable::meshes_at(&gta6, drawable, level, None, None, &|_| None);
        // ⚠ One mesh comes back for each geometry whose positions read, in the models' order.
        let geometries = (models.iter())
            .flat_map(|model| model.geometries.iter().flatten())
            .filter(|geometry| geometry.positions.is_ok());
        let meshes: Vec<CpuMesh> = (read.into_iter().zip(geometries))
            .filter(|(mesh, _)| !mesh.vertices.is_empty() && !mesh.indices.is_empty())
            .filter_map(|(mesh, geometry)| {
                let (material, bucket) = materials.get(usize::from(geometry.shader))?.as_ref()?;
                Some(CpuMesh {
                    vertices: mesh.vertices,
                    indices: mesh.indices,
                    material: *material,
                    bucket: *bucket,
                })
            })
            .collect();
        if !meshes.is_empty() {
            lods.push(CpuLod {
                until: drawable.lod_distances[level],
                meshes,
            });
        }
    }
    // What cuts a model off is its entity's own distance, never its last level's.
    match lods.last_mut() {
        Some(last) => last.until = f32::INFINITY,
        None => lods.push(CpuLod {
            until: f32::INFINITY,
            meshes: Vec::new(),
        }),
    }
    CpuModel {
        shape: Arc::new(shape_of(&lods)),
        lods,
    }
}

/// The meshes of `lods` as the triangles a click is tested against, a level a level.
fn shape_of(lods: &[CpuLod]) -> Shape {
    let level = |lod: &CpuLod| {
        let mut shape = ShapeLod::until(lod.until);
        for mesh in &lod.meshes {
            let positions = mesh.vertices.iter().map(|v| glam::Vec3::from(v.position));
            shape.push(positions, &mesh.indices);
        }
        shape
    };
    Shape {
        lods: lods.iter().map(level).collect(),
    }
}

/// The model `model` names, read from its archive; `None` where it does not read.
///
/// A fragment is its one drawable: every part, its glass too, is a geometry of it at rest.
pub(super) fn read_model(
    files: &mut HashMap<u32, File>,
    index: &WorldIndex,
    places: Option<&Places>,
    model: ModelRef,
) -> Option<CpuModel> {
    let file = match files.entry(model.archive) {
        std::collections::hash_map::Entry::Occupied(open) => open.into_mut(),
        std::collections::hash_map::Entry::Vacant(slot) => {
            slot.insert(File::open(index.archives.get(model.archive as usize)?).ok()?)
        }
    };
    let (find, bytes) = read_rpf9_body(&*file, model.offset, BODY_LIMIT).ok()?;
    let Rpf9BodyKind::Zlib(Rpf9ZlibRun {
        resource: Some(resource),
        signature: Some(signature),
        ..
    }) = find.kind
    else {
        return None;
    };
    let (virtual_section, physical) = resource.sections(&bytes);
    let read = headerless::read(signature, virtual_section, Some(physical)).ok()?;
    let drawable = match (&read, model.entry) {
        (Resource::Drawable(d), None) => d,
        (Resource::DrawableWithBound(r), None) => &r.drawable,
        (Resource::Dictionary(dictionary), Some(code)) => {
            (dictionary.entries.iter()).find_map(|(c, e)| match e {
                Ok(Entry::Drawable(d)) if *c == code => Some(&**d),
                _ => None,
            })?
        }
        _ => return None,
    };
    // Bytes that do not read leave every mesh opaque.
    let buckets =
        headerless::shader_buckets(signature, virtual_section, model.entry).unwrap_or_default();
    // With the packs indexed a key is a colour map or it is not; with none nothing is known of it.
    let srgb = |key: u64| places.map(|places| places.is_colour(key));
    Some(model_of(drawable, &buckets, &srgb))
}

#[cfg(test)]
mod tests;
