use super::*;

/// The built drawable's one geometry, read.
fn geometry_of(img: &Image, phys: &[u8]) -> Result<Geometry> {
    let mut d = read_drawable(&img.bytes, Some(phys)).expect("the drawable reads");
    let mut models = d.levels[0].take().expect("level 0");
    models.remove(0).geometries.remove(0)
}

/// A stream of one 4-byte element a vertex.
fn words(channel: u8, code: u8, words: [u32; 3]) -> Stream {
    Stream {
        channel,
        code,
        size: 4,
        bytes: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
    }
}

/// The drawable of [`drawable`] whose geometry holds `streams` beside its float positions.
fn with_streams(streams: Vec<Stream>) -> (Image, Vec<u8>, DrawableParts) {
    let (mut img, mut phys, parts) = drawable([1.0, 1.0, 0.0]);
    let mut all = vec![float_positions()];
    all.extend(streams);
    put_vertex_block(&mut img, &mut phys, &parts, 3, all, None);
    (img, phys, parts)
}

fn near(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01)
}

#[test]
fn streams_that_do_not_follow_one_another_refuse_their_geometry() {
    let (mut img, phys, parts) = with_streams(vec![words(24, 0x1C, [0; 3])]);
    let at = parts.declaration + 4 * 24;
    let moved = u32_at(&img.bytes, at) + 4;
    img.u32(at, moved);
    assert!(matches!(
        geometry_of(&img, &phys),
        Err(HeaderlessError::Declaration {
            why: "its channels do not follow one another",
            ..
        })
    ));
}

#[test]
fn texcoords_weights_indices_and_tangents_decode_by_their_type() {
    let s16 = |u: i16, v: i16| u32::from(u as u16) | (u32::from(v as u16) << 16);
    let uv = words(28, 0x26, [s16(8192, -4096), 0, s16(i16::MIN, i16::MAX)]);
    let floats = Stream {
        channel: 29,
        code: 0x10,
        size: 8,
        bytes: [0.5f32, -2.0, 0.0, 0.0, 3.0, 4.0]
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect(),
    };
    let weights = words(16, 0x1C, [0xFF, 0x0080_007F, 0]);
    let joints = words(20, 0x1E, [0x0403_0201, 0, 0x00FF_0000]);
    // Bits 12 to 31 of each lane are not the index.
    let wide: Vec<u32> = [[0xB210_0005, 0x0001_2007, 0, 0xFFF], [0; 4], [1, 2, 3, 4]].concat();
    let wide = Stream {
        channel: 21,
        code: 0x03,
        size: 16,
        bytes: wide.iter().flat_map(|w| w.to_le_bytes()).collect(),
    };
    let tangent = words(
        9,
        0x18,
        [(3 << 30) | (511 << 20) | (511 << 10) | 1023, 1023, 1023],
    );
    // Channel 8 is texcoord 0's tangent in the same form, signs 0 and 3.
    let uv0_tangent = words(
        8,
        0x18,
        [(511 << 20) | (511 << 10) | 1023, (3 << 30) | 1023, 1023],
    );
    // Lane 0's bit 15 set on vertices 0 and 1 only: their lanes 1 to 3 are a reference position.
    let reference: [[u16; 4]; 3] = [
        [0x8000, 32768 + 8192, 32768 - 4096, 32768],
        [0x806F, 0, 0xFFFF, 32768 + 2048],
        [0x7FFF, 32768 + 8192, 32768 + 8192, 32768 + 8192],
    ];
    let data = Stream {
        channel: 33,
        code: 0x10,
        size: 8,
        bytes: reference
            .iter()
            .flatten()
            .flat_map(|q| q.to_le_bytes())
            .collect(),
    };
    let streams = vec![
        uv,
        floats,
        uv0_tangent,
        weights,
        joints,
        wide,
        tangent,
        data,
    ];
    let (img, phys, _) = with_streams(streams);
    let v = geometry_of(&img, &phys)
        .expect("the geometry reads")
        .vertices;
    assert_eq!(
        v.uvs,
        [
            (28, vec![[1.0, -0.5], [0.0, 0.0], [-4.0, 32767.0 / 8192.0]]),
            (29, vec![[0.5, -2.0], [0.0, 0.0], [3.0, 4.0]]),
        ]
    );
    assert_eq!(
        v.weights,
        [(
            16,
            vec![
                [1.0, 0.0, 0.0, 0.0],
                [127.0 / 255.0, 0.0, 128.0 / 255.0, 0.0],
                [0.0; 4]
            ]
        )]
    );
    assert_eq!(
        v.joints,
        [
            (20, vec![[1, 2, 3, 4], [0; 4], [0, 0, 0xFF, 0]]),
            (21, vec![[5, 7, 0, 0xFFF], [0; 4], [1, 2, 3, 4]]),
        ]
    );
    let (channel, tangents) = &v.uv_tangents[0];
    assert_eq!((*channel, tangents.len()), (9, 3));
    assert!(
        near(&tangents[0], &[1.0, 0.0, 0.0, -1.0]),
        "{:?}",
        tangents[0]
    );
    let third = 1.0 / 3f32.sqrt();
    assert!(
        near(&tangents[1], &[third, -third, -third, 1.0]),
        "{:?}",
        tangents[1]
    );
    assert_eq!(
        v.skipped.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        [21, 33],
        "the wide form's upper bits and channel 33's bit-15-clear lanes are named"
    );
    assert_eq!(
        v.reference,
        [
            Some([1.0, -0.5, 0.0]),
            Some([-4.0, 32767.0 / 8192.0, 0.25]),
            None
        ]
    );
    assert_eq!(v.tangents.len(), 3);
    assert!(
        near(&v.tangents[0], &[1.0, 0.0, 0.0, 1.0]),
        "{:?}",
        v.tangents[0]
    );
    assert!(
        near(&v.tangents[1], &[third, -third, -third, -1.0]),
        "{:?}",
        v.tangents[1]
    );
    assert!(v.normals.is_empty() && v.colours.is_empty());
}
