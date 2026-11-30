use super::*;
use crate::gta6::map::lights::tests::{array, block, model, ptr, put, put_floats};
use crate::gta6::map::lights::{C_EXTENSION_DEF_LIGHT_EFFECT, C_LIGHT_ATTR_DEF};
use crate::gta6::map::C_MAP_TYPES;

const C_BASE_ARCHETYPE_DEF: u32 = crate::hash::literal_string_hash(b"CBaseArchetypeDef");
const ATTR_SIZE: usize = 0x2A0;
const EFFECT_SIZE: usize = 0x50;
const ARCHETYPE_SIZE: usize = 0xB8;
const MAP_TYPES_SIZE: usize = 0x50;

/// A light of type `light_type` and flags `flags`, whose root offset and `posn` differ.
fn light_bytes(light_type: u8, flags: u32) -> Vec<u8> {
    let mut l = vec![0u8; ATTR_SIZE];
    put_floats(&mut l, 0x120, &[1.0, 2.0, 3.0]);
    put_floats(&mut l, 0x12C, &[50.0, 60.0, 70.0]);
    put_floats(&mut l, 0x138, &[25.0]);
    put(&mut l, 0x140, &flags.to_le_bytes());
    put(&mut l, 0x144, &0x00E0_007Fu32.to_le_bytes());
    put_floats(&mut l, 0x148, &[12.0, 8.0]);
    put_floats(&mut l, 0x168, &[0.75]);
    put_floats(&mut l, 0x174, &[2.0, 0.1]);
    put_floats(&mut l, 0x1A0, &[1.0, 0.0, 0.0]);
    put_floats(&mut l, 0x1B8, &[20.0, 40.0]);
    put_floats(&mut l, 0x1DC, &[3.0, 0.5, 0.5]);
    put(&mut l, 0x288, &[255, 0, 51]);
    l[0x291] = light_type;
    l
}

/// A `CMapTypes` of two archetypes: the first, of word 0xA1, holds one effect of a spot and a
/// corona-only light; the second, of word 0xA2, holds none.
fn lit_types() -> RbmModel {
    let mut root = vec![0u8; MAP_TYPES_SIZE];
    array(&mut root, 0x18, ptr(2, 0), 2);
    let mut pointers = vec![0u8; 16];
    put(&mut pointers, 0, &ptr(3, 0).to_le_bytes());
    put(&mut pointers, 8, &ptr(4, 0).to_le_bytes());
    let archetype = |word: u64, extensions: u16| {
        let mut a = vec![0u8; ARCHETYPE_SIZE];
        put(&mut a, 0x08, &word.to_le_bytes());
        put(&mut a, 0x78, &(word as u32 | 0x100).to_le_bytes());
        array(&mut a, 0x90, ptr(5, 0), extensions);
        a
    };
    let mut effect = vec![0u8; EFFECT_SIZE];
    put_floats(&mut effect, 0x10, &[0.5, 0.25, 0.125]);
    array(&mut effect, 0x20, ptr(7, 0), 2);
    let lights = [light_bytes(2, 0), light_bytes(1, CORONA_ONLY)].concat();
    model(
        1,
        vec![
            block(C_MAP_TYPES, root),
            block(7, pointers),
            block(C_BASE_ARCHETYPE_DEF, archetype(0xA1, 1)),
            block(C_BASE_ARCHETYPE_DEF, archetype(0xA2, 0)),
            block(7, ptr(6, 0).to_le_bytes().to_vec()),
            block(C_EXTENSION_DEF_LIGHT_EFFECT, effect),
            block(C_LIGHT_ATTR_DEF, lights),
        ],
    )
}

#[test]
fn an_archetype_s_lights_stand_at_the_effect_s_offset_plus_their_root_offset_by_its_word() {
    let lights = archetype_lights(&lit_types()).expect("it reads");
    assert_eq!(lights.len(), 1, "the archetype with no light gives none");
    let (word, held) = &lights[0];
    assert_eq!(*word, 0xA1);
    let spot = Light {
        kind: LightKind::Spot,
        position: [1.5, 2.25, 3.125],
        direction: [1.0, 0.0, 0.0],
        colour: [1.0, 0.0, 0.2],
        intensity: 25.0,
        radius: 12.0,
        falloff_exponent: 8.0,
        hours: 0x00E0_007F,
        flags: 0,
        cone_inner: 20.0,
        cone_outer: 40.0,
        length: 3.0,
        corona: [0.75, 2.0, 0.1],
    };
    let corona = Light {
        kind: LightKind::Point,
        flags: CORONA_ONLY,
        ..spot
    };
    assert_eq!(held.as_slice(), [spot, corona]);
    assert!(held[0].lights_around() && !held[1].lights_around());
    assert!(held[0].lit_at(0) && held[0].lit_at(6) && !held[0].lit_at(7) && held[0].lit_at(21));
    assert!(!held[0].lit_at(24));
}

#[test]
fn every_changed_byte_is_read_or_refused_and_never_a_panic() {
    crate::gta6::mutated_tests::every_block_change(&lit_types(), |m| {
        let _ = archetype_lights(m);
    });
}
