use super::*;
use crate::gta6::headerless::{TraceGeometry, TraceShader};

/// Shader 0 draws in the opaque bucket, 1 in the cutout one, 2 in both, 3 in a bucket the ray
/// tracer leaves out, and 4 in the opaque bucket outside the ray tracer's phase.
const MASKS: [u32; 5] = [0xFF01, 0xFF08, 0xFF09, 0xFF04, 0xDF01];

/// The name hash of shader `shader`.
fn name_of(shader: u16) -> u32 {
    0xE000 + u32::from(shader)
}

fn geometry(shader: u16, key_word: u64) -> TraceGeometry {
    TraceGeometry {
        shader,
        key_word,
        triangle_count: 10 + u32::from(shader),
        vertex_count: 20 + u32::from(shader),
    }
}

fn model(render_mask: u8, geometries: &[TraceGeometry]) -> TraceModel {
    TraceModel {
        render_mask,
        geometries: geometries.to_vec(),
    }
}

fn words(levels: [Option<Vec<TraceModel>>; 4]) -> TraceWords {
    TraceWords {
        level_word: 0,
        shaders: ((0u16..)
            .zip(MASKS)
            .map(|(shader, bucket_mask)| TraceShader {
                name_hash: name_of(shader),
                bucket_mask,
            }))
        .collect(),
        levels,
    }
}

/// A key word whose folded part is `folded`, under low bits the fold drops.
fn key_word(folded: u64) -> u64 {
    folded << 9 | 0x1FF
}

fn once(_: u32) -> bool {
    false
}

#[test]
fn a_structure_s_checksum_is_the_crc_32c_of_its_count_and_four_words_a_kept_geometry() {
    let level = vec![
        model(
            0x20,
            &[
                geometry(0, key_word(1)),
                geometry(3, key_word(2)),
                geometry(1, key_word(3)),
            ],
        ),
        model(0x20, &[geometry(2, key_word(4))]),
    ];
    let selection = select(&words([Some(level), None, None, None]), false, once);
    let selection = selection.expect("a selection");
    let checksum = |description: &[u32]| crc32c(description.iter().flat_map(|w| w.to_le_bytes()));
    assert_eq!(
        selection.structures[0].checksum,
        checksum(&[2, 1, INDEX_FORMAT, 3 * 10, 20, 0, INDEX_FORMAT, 3 * 11, 21])
    );
    assert_eq!(
        selection.structures[1].checksum,
        checksum(&[1, 0, INDEX_FORMAT, 3 * 12, 22])
    );
}

#[test]
fn the_crc_is_castagnoli_s_from_a_zero_register_with_no_inversion() {
    // CRC-32C's published check value is taken from a register of all ones and inverted; a
    // register of all ones is a zero register over a message whose first four bytes are inverted.
    let mut message = *b"123456789";
    message[..4].iter_mut().for_each(|b| *b = !*b);
    assert_eq!(!crc32c(message.into_iter()), 0xE306_9283);
    assert_eq!(crc32c([0u8; 8].into_iter()), 0);
}
