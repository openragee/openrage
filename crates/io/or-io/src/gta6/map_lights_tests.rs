use std::collections::HashMap;

use super::*;
use crate::meta::binary::rbm::schema::{PsoType, RbmClass, RbmClassEntry, RbmDataBlock};

/// A body whose class table declares every class the map reader and this one read, as they read it.
pub(in super::super) fn model(root_block_id: u32, blocks: Vec<RbmDataBlock>) -> RbmModel {
    model_of(
        super::super::LAYOUTS.iter().chain(LAYOUTS),
        root_block_id,
        blocks,
    )
}

/// A body whose class table declares the classes of `layouts`.
pub(in super::super) fn model_of<'a>(
    layouts: impl Iterator<Item = &'a (u32, &'static str, &'static [Member], Option<u32>)>,
    root_block_id: u32,
    blocks: Vec<RbmDataBlock>,
) -> RbmModel {
    let mut classes: HashMap<u32, RbmClass> = HashMap::new();
    for (hash, _, members, size) in layouts {
        let class = classes.entry(*hash).or_insert_with(|| RbmClass {
            name_hash: *hash,
            signature: 0,
            flags: 0,
            align_power: 4,
            data_size: 0x10,
            major_version: 0,
            entries: Vec::new(),
        });
        if let Some(size) = size {
            class.data_size = *size;
        }
        class
            .entries
            .extend(members.iter().map(|&(h, offset, code)| {
                RbmClassEntry::synthesised(h, offset, PsoType::from_byte(code), 0, 0)
            }));
    }
    RbmModel {
        class_order: classes.keys().copied().collect(),
        classes,
        enums: HashMap::new(),
        data_blocks: blocks,
        root_block_id,
        enum_order: Vec::new(),
    }
}

pub(in super::super) fn ptr(block: u64, offset: u64) -> u64 {
    block | offset << 20
}

pub(in super::super) fn put(buf: &mut [u8], at: usize, bytes: &[u8]) {
    buf[at..at + bytes.len()].copy_from_slice(bytes);
}

pub(in super::super) fn put_floats(buf: &mut [u8], at: usize, values: &[f32]) {
    for (i, v) in values.iter().enumerate() {
        put(buf, at + 4 * i, &v.to_le_bytes());
    }
}

pub(in super::super) fn array(buf: &mut [u8], at: usize, pointer: u64, count: u16) {
    put(buf, at, &pointer.to_le_bytes());
    put(buf, at + 8, &count.to_le_bytes());
    put(buf, at + 10, &count.to_le_bytes());
}

pub(in super::super) fn block(data_type: u32, data: Vec<u8>) -> RbmDataBlock {
    RbmDataBlock {
        data_type,
        data,
        data_addr: 0x5000_0000,
    }
}

/// A light whose fields are told apart by `seed`, pointing down.
fn light_bytes(seed: u8) -> Vec<u8> {
    let s = f32::from(seed);
    let mut l = vec![0u8; ATTR_SIZE];
    put_floats(&mut l, 0x120, &[s + 0.25, s + 0.5, s + 0.75]);
    put_floats(&mut l, 0x12C, &[s, 2.0 * s, 3.0 * s]);
    put_floats(&mut l, 0x138, &[10.0 + s]);
    put(&mut l, 0x140, &(0x100 | u32::from(seed)).to_le_bytes());
    put(&mut l, 0x144, &0x00F0_000Fu32.to_le_bytes());
    put_floats(&mut l, 0x148, &[20.0 + s, 8.0]);
    put_floats(&mut l, 0x154, &[0.5, 1.5, 2.5]);
    put_floats(&mut l, 0x168, &[0.1, 3.5, 0.2, 4.5, 0.05]);
    put_floats(&mut l, 0x1A0, &[0.0, 0.0, -1.0, 1.0, 0.0, 0.0, 30.0, 45.0]);
    put_floats(&mut l, 0x1DC, &[1.0, 2.0, 3.0]);
    put(&mut l, 0x282, &[1, 2, 3]);
    put(&mut l, 0x288, &[seed, 200, 100]);
    put(&mut l, 0x28B, &[9, 0, 11, 12, 13, 14, 2, seed, 16, 0, 18]);
    l
}

fn light_read(seed: u8) -> LightAttr {
    let s = f32::from(seed);
    LightAttr {
        hash_30eca388: [s + 0.25, s + 0.5, s + 0.75],
        posn: [s, 2.0 * s, 3.0 * s],
        colour: [seed, 200, 100],
        vol_outer_colour: [1, 2, 3],
        intensity: 10.0 + s,
        flags: 0x100 | u32::from(seed),
        time_flags: 0x00F0_000F,
        falloff: 20.0 + s,
        falloff_exponent: 8.0,
        vol_intensity: 0.5,
        vol_size_scale: 1.5,
        vol_outer_intensity: 2.5,
        vol_outer_exponent: 3.5,
        corona_size: 0.1,
        corona_intensity: 4.5,
        corona_z_bias: 0.05,
        shadow_near_clip: 0.2,
        direction: [0.0, 0.0, -1.0],
        tangent: [1.0, 0.0, 0.0],
        cone_inner_angle: 30.0,
        cone_outer_angle: 45.0,
        extents: [1.0, 2.0, 3.0],
        flashiness: 9,
        light_fade_distance: 11,
        shadow_fade_distance: 12,
        specular_fade_distance: 13,
        volumetric_fade_distance: 14,
        light_type: 2,
        group_id: seed,
        shadow_blur: 16,
        light_hash: 18,
    }
}

/// Blocks 4 to 7 of a body: an owner's two extensions, one of another class and one light effect
/// of two lights and one in its second list.
fn extension_blocks() -> Vec<RbmDataBlock> {
    let mut pointers = vec![0u8; 16];
    put(&mut pointers, 0, &ptr(5, 0).to_le_bytes());
    put(&mut pointers, 8, &ptr(6, 0x50).to_le_bytes());
    let mut effect = vec![0u8; 2 * EFFECT_SIZE];
    let e = &mut effect[0x50..];
    put(e, 0x08, &0xE1u32.to_le_bytes());
    put_floats(e, 0x10, &[0.5, 0.25, 0.125]);
    array(e, 0x20, ptr(7, 0), 2);
    array(e, 0x30, ptr(7, 2 * ATTR_SIZE as u64), 1);
    let lights = [light_bytes(1), light_bytes(2), light_bytes(3)].concat();
    vec![
        block(7, pointers),
        block(0x0BAD_C1A5, vec![0; 8]),
        block(C_EXTENSION_DEF_LIGHT_EFFECT, effect),
        block(C_LIGHT_ATTR_DEF, lights),
    ]
}

/// A `CMapData` of one entity, block 3, which holds the extensions of [`extension_blocks`].
pub(in super::super) fn lit_map() -> RbmModel {
    let mut root = vec![0u8; MAP_DATA_SIZE];
    array(&mut root, 0xD0, ptr(2, 0), 1);
    let mut entity = vec![0u8; 0x90];
    put_floats(&mut entity, 0x10, &[0.0, 0.0, 0.0, 1.0]);
    put(&mut entity, 0x44, &0xC1u32.to_le_bytes());
    put_floats(&mut entity, 0x54, &[1.0, 1.0]);
    put(&mut entity, 0x5C, &(-1i16).to_le_bytes());
    entity[0x7E] = 5;
    array(&mut entity, ENTITY_EXTENSIONS, ptr(4, 0), 2);
    let mut blocks = vec![
        block(C_MAP_DATA, root),
        block(7, ptr(3, 0).to_le_bytes().to_vec()),
        block(C_ENTITY_DEF, entity),
    ];
    blocks.extend(extension_blocks());
    model(1, blocks)
}

fn the_effect() -> LightEffect {
    LightEffect {
        name: 0xE1,
        offset_position: [0.5, 0.25, 0.125],
        instances: vec![light_read(1), light_read(2)],
        hash_c4e96a00: vec![light_read(3)],
    }
}

#[test]
fn an_entity_s_light_effect_reads_both_lists_and_other_extensions_are_counted() {
    let lights = read(&lit_map()).expect("it reads");
    assert_eq!(
        lights,
        MapLights {
            effects: vec![(LightOwner::Entity(0), the_effect())],
            other_extensions: 1,
        }
    );
    assert_eq!(lights.lights(), 3);
    let light = &lights.effects[0].1.instances[0];
    assert_eq!(light.light_type_name(), Some("spot"));
    assert!(light.lit_at(0) && light.lit_at(23) && !light.lit_at(4) && !light.lit_at(24));
}

/// A `CMapTypes` of one interior, block 3: one entity of its own, block 5, and one entity set,
/// block 6, of one entity, block 8; each entity holds the extensions of [`extension_blocks`],
/// blocks 9 to 12.
fn interior_with_a_set() -> RbmModel {
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let mut root = vec![0u8; MAP_TYPES_SIZE];
    array(&mut root, 0x18, ptr(2, 0), 1);
    let mut interior = vec![0u8; 0x220];
    array(&mut interior, INTERIOR_ENTITIES, ptr(4, 0), 1);
    array(&mut interior, INTERIOR_ENTITY_SETS, ptr(6, 0), 1);
    let entity = |position: [f32; 3], rotation: [f32; 4], extensions: u16| {
        let mut e = vec![0u8; 0x90];
        put_floats(&mut e, 0x10, &rotation);
        put_floats(&mut e, 0x38, &position);
        put_floats(&mut e, 0x54, &[2.0, 3.0]);
        array(&mut e, ENTITY_EXTENSIONS, ptr(9, 0), extensions);
        e
    };
    let mut set = vec![0u8; ENTITY_SET_SIZE];
    array(&mut set, SET_ENTITIES, ptr(7, 0), 1);
    let mut blocks = vec![
        block(C_MAP_TYPES, root),
        block(7, ptr(3, 0).to_le_bytes().to_vec()),
        block(C_MLO_ARCHETYPE_DEF, interior),
        block(7, ptr(5, 0).to_le_bytes().to_vec()),
        // Stored as the conjugate of a quarter turn about +z.
        block(C_ENTITY_DEF, entity([1.0, 2.0, 3.0], [0.0, 0.0, -s, s], 2)),
        block(C_MLO_ENTITY_SET, set),
        block(7, ptr(8, 0).to_le_bytes().to_vec()),
        block(
            C_ENTITY_DEF,
            entity([4.0, 5.0, 6.0], [0.0, 0.0, 0.0, 1.0], 2),
        ),
    ];
    blocks.extend(
        extension_blocks()
            .into_iter()
            .enumerate()
            .map(|(k, mut b)| {
                // The pointers of [`extension_blocks`] name blocks 5 to 7; here they are 10 to 12.
                if k == 0 {
                    put(&mut b.data, 0, &ptr(10, 0).to_le_bytes());
                    put(&mut b.data, 8, &ptr(11, 0x50).to_le_bytes());
                }
                if k == 2 {
                    array(&mut b.data[0x50..], 0x20, ptr(12, 0), 2);
                    array(&mut b.data[0x50..], 0x30, ptr(12, 2 * ATTR_SIZE as u64), 1);
                }
                b
            }),
    );
    model(1, blocks)
}

#[test]
fn every_changed_byte_is_read_or_refused_and_never_a_panic() {
    for whole in [lit_map(), interior_with_a_set()] {
        crate::gta6::mutated_tests::every_block_change(&whole, |m| {
            let _ = read(m);
        });
    }
}
