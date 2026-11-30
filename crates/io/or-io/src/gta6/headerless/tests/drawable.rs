use super::*;

fn only_geometry(d: &Drawable) -> &Geometry {
    let models = d.levels[0].as_ref().expect("level 0");
    models[0].geometries[0]
        .as_ref()
        .expect("the geometry reads")
}

/// The parameters [`shader_into`] states, from its tables.
fn expected_parameters() -> Vec<Parameter> {
    let textures = TEXTURES.iter().enumerate().map(|(k, hash)| Parameter {
        hash: *hash,
        value: ParameterValue::Texture { slot: k as u8 },
    });
    let constants = CONSTANTS
        .iter()
        .map(|(hash, buffer, offset, words)| Parameter {
            hash: *hash,
            value: ParameterValue::Constant {
                buffer: *buffer,
                offset: *offset,
                words: (0..usize::from(*words))
                    .map(|i| constant_word(*hash, i))
                    .collect(),
            },
        });
    textures.chain(constants).collect()
}

#[test]
fn a_drawable_reads_to_its_shader_keys_triangles_and_positions() {
    let (img, phys, _) = drawable([1.0, 1.0, 0.0]);
    let d = read_drawable(&img.bytes, Some(&phys)).expect("the drawable reads");
    assert_eq!(d.name, "box#dr");
    assert_eq!(
        d.shaders,
        [Shader {
            name_hash: SHADER_HASH,
            texture_keys: vec![Some(TEXTURE_KEY), None],
            parameters: expected_parameters(),
        }]
    );
    assert!(d.levels[1..].iter().all(Option::is_none));
    let g = only_geometry(&d);
    assert_eq!((g.shader, g.vertex_count), (0, 3));
    assert_eq!(g.triangles, [[0, 1, 2]]);
    assert_eq!(
        g.positions.as_ref().expect("positions"),
        &TRIANGLE_AT.to_vec()
    );
    assert!(d.embedded.is_none());
}

#[test]
fn quantised_positions_interleave_their_lanes_bytes_in_the_order_the_axis_word_names() {
    let (mut img, mut phys, parts) = drawable([1.0, 1.0, 1.0]);
    let origin = [-1.0f32, 0.5, 2.0];
    let step = [0.25f32, 2f32.powi(-16), 2f32.powi(-8)];
    let mut block = [0u8; 0x20];
    for l in 0..3 {
        block[4 * l..4 * l + 4].copy_from_slice(&origin[l].to_le_bytes());
        block[0x10 + 4 * l..0x14 + 4 * l].copy_from_slice(&step[l].to_le_bytes());
    }
    block[0x1C..].copy_from_slice(&4.0f32.to_le_bytes());
    // Axis word 0: lane A is z, lane B is y, lane C is x. Lane B's low byte is the element's
    // first byte, which a reading of three contiguous bit fields gives to lane A.
    let lanes = [[0u32, 0, 0], [0x12_3456, 0, 0], [0, 0xAB_CD01, 0x0203]];
    let stream = Stream {
        channel: 0,
        code: 0x10,
        size: 8,
        bytes: lanes
            .iter()
            .flat_map(|q| pack_lanes(*q).to_le_bytes())
            .collect(),
    };
    put_vertex_block(&mut img, &mut phys, &parts, 3, vec![stream], Some(block));
    let expected: Vec<[f32; 3]> = lanes
        .iter()
        .map(|q| {
            let at =
                |l: usize| (f64::from(origin[l]) + f64::from(q[l]) * f64::from(step[l])) as f32;
            [at(2), at(1), at(0)]
        })
        .collect();
    let corner = |pick: fn(f32, f32) -> f32| {
        std::array::from_fn(|a| {
            expected
                .iter()
                .map(|p| p[a])
                .reduce(pick)
                .expect("vertices")
        })
    };
    img.vec3(parts.geometry_box, corner(f32::min));
    img.vec3(parts.geometry_box + 0x10, corner(f32::max));
    let read = read_drawable(&img.bytes, Some(&phys)).expect("the drawable reads");
    assert_eq!(
        only_geometry(&read).positions.as_ref().expect("positions"),
        &expected
    );
}

#[test]
fn vertex_data_past_the_physical_section_refuses_its_geometry() {
    let (img, _, _) = drawable([1.0, 1.0, 0.0]);
    let d = read_drawable(&img.bytes, Some(&[])).expect("the drawable reads");
    let models = d.levels[0].as_ref().expect("level 0");
    assert!(matches!(
        models[0].geometries[0],
        Err(HeaderlessError::PastEnd {
            section: "physical",
            ..
        })
    ));
}
