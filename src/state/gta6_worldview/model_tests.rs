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

/// A shader whose texture records state `records`, each with its key, then `constants`.
fn shader(records: &[(u32, Option<u64>)], constants: &[(u32, f32)]) -> Shader {
    let textures = (records.iter().zip(0u8..)).map(|((hash, _), slot)| Parameter {
        hash: *hash,
        value: ParameterValue::Texture { slot },
    });
    let constants = constants.iter().map(|(hash, value)| Parameter {
        hash: *hash,
        value: ParameterValue::Constant {
            buffer: 0,
            offset: 0,
            words: vec![value.to_bits()],
        },
    });
    Shader {
        name_hash: 1,
        texture_keys: records.iter().map(|(_, key)| *key).collect(),
        parameters: textures.chain(constants).collect(),
    }
}

const FAR: f32 = 9998.0;

#[test]
fn a_four_layer_mesh_takes_its_weights_from_colour_channel_25_and_every_mesh_its_second_coordinate()
{
    let four = or_io::gta6::hash::name_hash32(b"DiffuseTexture_layer0");
    let shaders = vec![
        shader(&[(DIFFUSE, Some(0xA))], &[]),
        shader(&[(four, Some(0xB))], &[]),
    ];
    let painted = |shader: u16| {
        let mut geometry = geometry(shader, true);
        geometry.vertices.colours = vec![
            (24, vec![[1.0, 0.0, 0.0, 1.0]; 3]),
            (25, vec![[0.0, 0.0, 1.0, 1.0]; 3]),
        ];
        geometry.vertices.uvs = vec![(28, vec![[0.0, 0.0]; 3]), (29, vec![[0.5, 0.25]; 3])];
        geometry
    };
    let levels = [level(vec![painted(0), painted(1)]), None, None, None];
    let model = model_of(&drawable(shaders, levels, [FAR; 4]), &[0, 0], &|_| None);
    let first = |mesh: usize| {
        model.lods[0].meshes[mesh].vertices[0].colour[2]
            .to_bits()
            .to_le_bytes()
    };
    // The one-layer mesh's first colour is channel 24, the four-layer mesh's channel 25
    assert_eq!(first(0), [255, 0, 0, 255]);
    assert_eq!(first(1), [0, 0, 255, 255]);
    assert_eq!(model.lods[0].meshes[1].vertices[0].colour[..2], [0.5, 0.25]);
}
