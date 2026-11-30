use super::super::super::lights::tests::{array, block, ptr, put, put_floats};
use super::super::read;
use super::super::tests::stream_model;
use super::*;

const LIST: usize = GRASS_LIST_SIZE as usize;
const FERN: (u32, u64) = (0xFE01, 0xFE01_0000_0000_0001);
const PALM: (u32, u64) = (0xFA02, 0xFA02_0000_0000_0002);

fn instance(position: [u16; 3], scale: u8, scale_z: u8, rotation: u8, guid: u16) -> Vec<u8> {
    let mut i = vec![0u8; INSTANCE_SIZE];
    for (axis, q) in position.iter().enumerate() {
        put(&mut i, 2 * axis, &q.to_le_bytes());
    }
    put(
        &mut i,
        0x06,
        &[127, 255, 60, 115, 109, scale, scale_z, rotation],
    );
    put(&mut i, 0x0E, &guid.to_le_bytes());
    i
}

/// The stream model with its two grass lists filled: one of two instances in a box of 100 by 200
/// by 50 that fades from 40 m to 50 m, and one of far stand-ins for a fern and a palm with one instance.
fn grass_model() -> RbmModel {
    let mut m = stream_model();
    let mut lists = vec![0u8; 2 * LIST];
    for (list, level) in [(0, 5u8), (1, 2)] {
        let at = list * LIST;
        put(&mut lists, at + 0x5C, &(-1i16).to_le_bytes());
        lists[at + 0x7E] = level;
        put_floats(&mut lists, at + 0x90, &[100.0, 200.0, 50.0]);
    }
    put(&mut lists, 0x20, &0x6A55_0000_0000_0001u64.to_le_bytes());
    put_floats(&mut lists, 0x38, &[50.0, 100.0, 10.0]);
    put(&mut lists, 0x44, &0x6A55u32.to_le_bytes());
    put_floats(&mut lists, 0x60, &[130.0]);
    put_floats(&mut lists, 0xA0, &[0.5, 1.5]);
    put_floats(&mut lists, 0xB8, &[40.0, 50.0, 1.0]);
    array(&mut lists, 0x178, ptr(12, 0), 2);
    put_floats(&mut lists, LIST + 0xA0, &[1.0, 2.0]);
    put_floats(&mut lists, LIST + 0xB8, &[900.0, 900.0, 1.0]);
    lists[LIST + 0x150] = 1;
    array(&mut lists, LIST + 0x158, ptr(13, 0), 2);
    array(&mut lists, LIST + 0x168, ptr(14, 0), 2);
    array(&mut lists, LIST + 0x178, ptr(15, 0), 1);
    m.data_blocks[9].data = lists;
    let two = [
        instance([0, 65535, 13107], 255, 0, 18, 0),
        instance([65535, 0, 0], 0, 0, 72, 0),
    ];
    m.data_blocks.extend([
        block(GRASS_INSTANCE, two.concat()),
        block(0x4A, [FERN.0, PALM.0].map(u32::to_le_bytes).concat()),
        block(0x4F, [FERN.1, PALM.1].map(u64::to_le_bytes).concat()),
        block(GRASS_INSTANCE, instance([1, 2, 3], 255, 0, 0, 0x277)),
    ]);
    m
}

#[test]
fn a_grass_list_reads_its_distances_and_each_instance_as_the_body_states_it() {
    let map = read(&grass_model()).expect("it reads");
    let [plain, far] = &map.grass[..] else {
        panic!("two grass lists");
    };
    assert_eq!(
        (plain.archetype_word, plain.archetype_name),
        (0x6A55_0000_0000_0001, 0x6A55)
    );
    assert_eq!(plain.position, [50.0, 100.0, 10.0]);
    assert_eq!((plain.lod_dist, plain.lod_level), (130.0, 5));
    assert_eq!(plain.scale_range, [0.5, 1.5]);
    assert_eq!(
        (plain.lod_fade_start_dist, plain.instance_lod_dist),
        (40.0, 50.0)
    );
    assert_eq!(plain.orient_to_terrain, 1.0);
    assert!(!plain.slod && plain.archetypes.is_empty());
    assert_eq!(
        plain.instances[0],
        GrassInstance {
            position: [0, 65535, 13107],
            normal: [127, 255],
            colour: [60, 115, 109],
            scale: 255,
            scale_z: 0,
            rotation: 18,
            guid: 0,
        }
    );
    assert!(far.slod);
    assert_eq!(far.archetypes, vec![FERN, PALM]);
    assert_eq!((far.lod_level, far.instances[0].guid), (2, 0x277));
}

#[test]
fn every_changed_byte_is_read_or_refused_and_never_a_panic() {
    crate::gta6::mutated_tests::every_block_change(&grass_model(), |m| {
        let _ = read(m);
    });
}
