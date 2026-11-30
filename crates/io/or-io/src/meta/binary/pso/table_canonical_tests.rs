use super::super::table_form::tests::{body, member, open, pointer, Class, ELEMENT, ROOT};
use super::super::table_layout::block_order;
use crate::meta::binary::hash_index::default_hash_index;
use crate::meta::binary::{write_meta_binary, BinaryFormat, MetaLayout};
use crate::meta::error::Result;
use crate::meta::instance::value::{MetaInstance, Value};

fn name(hash: u32) -> String {
    default_hash_index().name_or_literal(hash)
}

fn write(instance: &MetaInstance, layout: &MetaLayout) -> Result<Vec<u8>> {
    write_meta_binary(BinaryFormat::Pso, Some(layout), instance)
}

/// `blocks`, given in the order a layout first reaches them, as the body the rules lay them out
/// in, or in the reverse of that order with `reversed`; `data` writes a block's bytes from the
/// table id of each block.
fn laid_body(
    classes: &[Class],
    types: &[u32],
    reversed: bool,
    data: impl Fn(&dyn Fn(usize) -> u64) -> Vec<Vec<u8>>,
) -> Vec<u8> {
    let empty: Vec<(u32, Vec<u8>)> = types.iter().map(|&ty| (ty, Vec::new())).collect();
    let mut order = block_order(&empty).expect("an order");
    if reversed {
        order.reverse();
    }
    let id = |k: usize| {
        order
            .iter()
            .position(|&b| b == k)
            .map_or(0, |at| at as u64 + 1)
    };
    let mut bytes = data(&id);
    let blocks: Vec<(u32, Vec<u8>)> = (order.iter())
        .map(|&b| (types[b], std::mem::take(&mut bytes[b])))
        .collect();
    let mut out = body(classes, &blocks, id(0) as u32);
    // The fixture carries the checksum the loader's rule gives, as a canonical body does.
    crate::meta::binary::pso::chks::write_checksum(&mut out);
    out
}

/// A root that points at an element, its blocks in the rules' order or the reverse of it.
fn pointed(reversed: bool) -> Vec<u8> {
    let root = Class {
        name: ROOT,
        size: 0x10,
        members: vec![member(0x7777_0000, 0, 0x07, 0, 0)],
    };
    let element = Class {
        name: ELEMENT,
        size: 8,
        members: vec![
            member(0x7777_0001, 0, 0x15, 0, 0),
            member(0x7777_0002, 4, 0x21, 0, 0),
        ],
    };
    laid_body(&[root, element], &[ROOT, ELEMENT], reversed, |id| {
        let mut data = vec![0u8; 0x10];
        data[..8].copy_from_slice(&pointer(id(1), 0).to_le_bytes());
        vec![data, [7u32.to_le_bytes(), 0.5f32.to_le_bytes()].concat()]
    })
}

#[test]
fn a_body_whose_blocks_the_rules_order_otherwise_saves_in_canonical_form_as_a_fixed_point() {
    let canonical = pointed(false);
    let (instance, layout) = open(&canonical).expect("it reads");
    assert_eq!(write(&instance, &layout).expect("it saves"), canonical);

    let stored = pointed(true);
    assert_ne!(stored, canonical);
    let (instance, layout) = open(&stored).expect("it reads");
    let saved = write(&instance, &layout).expect("it saves in canonical form");
    assert_eq!(saved, canonical);
    let (again, layout) = open(&saved).expect("it reads back");
    assert_eq!(again, instance);
    assert_eq!(write(&again, &layout).expect("it saves"), saved);

    // An edit saves in the canonical form too.
    let mut edited = instance.clone();
    let Some(Value::Pointer(Some(element))) = edited.get_mut(&name(0x7777_0000)) else {
        panic!("a pointer")
    };
    *element.get_mut(&name(0x7777_0001)).expect("the u32") = Value::UInt(9);
    let (_, layout) = open(&stored).expect("it reads");
    let saved = write(&edited, &layout).expect("it saves");
    let (again, _) = open(&saved).expect("it reads back");
    assert_eq!(again, edited);
}
