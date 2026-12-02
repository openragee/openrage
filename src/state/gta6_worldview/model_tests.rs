use or_io::gta6::headerless::{
    Geometry, HeaderlessError, Model, Palette, Parameter, ParameterValue, Shader, Vertices,
};

use super::*;

const DIFFUSE: u32 = or_io::gta6::hash::name_hash32(b"DiffuseTex");

/// A triangle drawn with shader `shader`; its positions refused where `read` is false.
fn geometry(shader: u16, read: bool) -> Geometry {
    Geometry {
        shader,
        vertex_count: 3,
        channels: Vec::new(),
        triangles: vec![[0, 1, 2]],
        positions: match read {
            true => Ok(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]),
            false => Err(HeaderlessError::Positions {
                why: "the decoded vertices do not reach the geometry's box",
            }),
        },
        vertices: Vertices::default(),
        vertex_data: Vec::new(),
        index_data: Vec::new(),
    }
}

fn level(geometries: Vec<Geometry>) -> Option<Vec<Model>> {
    Some(vec![Model {
        geometries: geometries.into_iter().map(Ok).collect(),
        palette: Ok(Palette::Own),
        matrix_index: 0,
        render_mask: 1,
    }])
}

fn drawable(
    shaders: Vec<Shader>,
    levels: [Option<Vec<Model>>; 4],
    distances: [f32; 4],
) -> Drawable {
    Drawable {
        name: "box.#dr".to_string(),
        box_min: [0.0; 3],
        box_max: [1.0, 1.0, 0.0],
        shaders,
        levels,
        lod_distances: distances,
        bound: None,
        embedded: None,
        extra_skeletons: Vec::new(),
    }
}

/// A shader whose texture records state `records`, each with its key.
fn shader(records: &[(u32, Option<u64>)]) -> Shader {
    let textures = (records.iter().zip(0u8..)).map(|((hash, _), slot)| Parameter {
        hash: *hash,
        value: ParameterValue::Texture { slot },
    });
    Shader {
        name_hash: 1,
        texture_keys: records.iter().map(|(_, key)| *key).collect(),
        parameters: textures.collect(),
    }
}

const FAR: f32 = 9998.0;

#[test]
fn a_mesh_takes_its_first_colour_map_and_the_bucket_its_byte_states_and_a_mask_is_dropped() {
    let four = or_io::gta6::hash::name_hash32(b"DiffuseTexture_layer0");
    let normal = or_io::gta6::hash::name_hash32(b"BumpTex");
    let shaders = vec![
        shader(&[(DIFFUSE, Some(0xA))]),
        shader(&[(four, Some(0xB))]),
        // No record names a colour: the key no record names is taken for it, never the normal map.
        shader(&[(normal, Some(0xC)), (1, Some(0xD))]),
        shader(&[(DIFFUSE, Some(0xE))]),
    ];
    let geometries = (0..4).map(|shader| geometry(shader, true)).collect();
    let levels = [level(geometries), None, None, None];
    // Opaque, cutout, blended in batches, and a mask that keeps water out of a hull.
    let buckets = [0, 3, 0x81, 6];
    let model = model_of(&drawable(shaders, levels, [FAR; 4]), &buckets, &|_| None);
    let drawn: Vec<(Option<u64>, Bucket)> = (model.lods[0].meshes.iter())
        .map(|mesh| (mesh.material.colour, mesh.bucket))
        .collect();
    assert_eq!(
        drawn,
        [
            (Some(0xA), Bucket::Opaque),
            (Some(0xB), Bucket::Cutout),
            (Some(0xD), Bucket::Blend),
        ]
    );
}
