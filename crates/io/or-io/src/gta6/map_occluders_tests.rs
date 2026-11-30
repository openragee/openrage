use super::super::lights::tests::{array, block, model_of, ptr, put, put_floats};
use super::*;

const VERTICES: [[f32; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [1.0, 1.0, 2.0],
    [0.0, 1.0, 2.0],
];

/// Two boxes, block 2: one as it stands, one stated from z 9 down to 5 and turned a quarter about
/// z; and one model, block 3, of the four vertices and two triangles of block 4.
fn map_model() -> RbmModel {
    let mut root = vec![0u8; MAP_DATA_SIZE];
    array(&mut root, 0x110, ptr(2, 0), 2);
    array(&mut root, 0x120, ptr(3, 0), 1);
    let mut boxes = vec![0u8; 2 * BOX_SIZE];
    put_floats(&mut boxes, 0x00, &[1.0, 2.0, 3.0, 1.0, 4.0, 6.0, 8.0, 1.0]);
    put_floats(&mut boxes, 0x20, &[1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
    put_floats(&mut boxes, 0x48, &[1.0]);
    let turned = &mut boxes[BOX_SIZE..];
    put_floats(turned, 0x00, &[10.0, 20.0, 9.0, 1.0, 12.0, 23.0, 5.0, 1.0]);
    put_floats(turned, 0x20, &[0.0, 1.0, 0.0, 0.0, -1.0, 0.0]);
    put_floats(turned, 0x48, &[1.0]);
    let mut occluder = vec![0u8; MODEL_SIZE];
    put_floats(&mut occluder, 0x00, &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 2.0]);
    put(&mut occluder, 0x20, &54u32.to_le_bytes());
    put(&mut occluder, 0x28, &ptr(4, 0).to_le_bytes());
    put(&mut occluder, 0x30, &[48, 0, 2, 0, 4, 0, 0, 0]);
    let mut data = vec![0u8; 54];
    put_floats(&mut data, 0, VERTICES.as_flattened());
    put(&mut data, 48, &[0, 1, 2, 0, 2, 3]);
    model_of(
        super::super::LAYOUTS.iter().chain(LAYOUTS),
        1,
        vec![
            block(C_MAP_DATA, root),
            block(BOX_OCCLUDER, boxes),
            block(OCCLUDE_MODEL, occluder),
            block(BYTES, data),
        ],
    )
}

/// The corners of the box `low` to `high`, each placed by `place`.
fn corners(low: [f32; 3], high: [f32; 3], place: fn([f32; 3]) -> [f32; 3]) -> BoxOccluder {
    BoxOccluder {
        corners: std::array::from_fn(|k| {
            place(std::array::from_fn(|axis| match k >> axis & 1 {
                0 => low[axis],
                _ => high[axis],
            }))
        }),
    }
}

#[test]
fn a_map_reads_its_boxes_and_models_in_the_world() {
    let read = read(&map_model()).expect("it reads");
    let expected = MapOccluders {
        boxes: vec![
            corners([1.0, 2.0, 3.0], [4.0, 6.0, 8.0], |p| p),
            // A quarter turn about z: the box's x runs along the world's y.
            corners([10.0, 20.0, 5.0], [12.0, 23.0, 9.0], |[x, y, z]| [-y, x, z]),
        ],
        models: vec![OccludeModel {
            bounds: Aabb {
                min: [0.0, 0.0, 0.0],
                max: [1.0, 1.0, 2.0],
            },
            flags: 4,
            vertices: VERTICES.to_vec(),
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        }],
    };
    assert_eq!(read, expected);
    let triangles: Vec<_> = read.triangles().collect();
    assert_eq!(triangles.len(), 2 * 12 + 2);
    assert_eq!(triangles[25], [VERTICES[0], VERTICES[2], VERTICES[3]]);
}

#[test]
fn every_changed_byte_is_read_or_refused_and_never_a_panic() {
    crate::gta6::mutated_tests::every_block_change(&map_model(), |m| {
        let _ = read(m);
    });
}
