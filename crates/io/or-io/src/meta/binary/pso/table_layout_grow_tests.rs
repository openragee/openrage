use super::*;
use crate::meta::binary::pso::table_form::tests::{body, member, open, pointer, Class};
use crate::meta::binary::{write_meta_binary, BinaryFormat, MetaLayout};

// Type hashes whose residues modulo 11 order the block table: 1, then 3, then 5.
const PAIR: u32 = 0x2000_0006;
const ROOT: u32 = 0x2000_0008;

fn name(hash: u32) -> String {
    default_hash_index().name_or_literal(hash)
}

fn words(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn write(instance: &MetaInstance, layout: &MetaLayout) -> Result<Vec<u8>> {
    write_meta_binary(BinaryFormat::Pso, Some(layout), instance)
}

fn field(instance: &mut MetaInstance, hash: u32) -> &mut Value {
    instance.get_mut(&name(hash)).expect("the member")
}

#[test]
fn a_table_keyed_by_64_bit_integers_keeps_its_slots_and_refuses_to_grow() {
    let anon = |code: u8| member(ARRAY_INFO_NAME_HASH, 0, code, 0, 0);
    let root = Class {
        name: ROOT,
        size: 0x10,
        members: vec![
            member(0x6A6A_0000, 0, SLOT_MAP, 0, 2 << 16 | 1),
            anon(0x17),
            anon(0x15),
        ],
    };
    let pair = Class {
        name: PAIR,
        size: 16,
        members: vec![
            member(0x6A6A_0100, 0, 0x17, 0, 0),
            member(0x6A6A_0101, 8, 0x15, 0, 0),
        ],
    };
    let mut data = words(&[32, 1]);
    data.extend(pointer(1, 0).to_le_bytes());
    let mut slots = vec![0u8; 32 * 16];
    slots[48..56].copy_from_slice(&0x1122_3344_5566_7788u64.to_le_bytes());
    slots[56..60].copy_from_slice(&41u32.to_le_bytes());
    let bytes = body(&[root, pair], &[(PAIR, slots), (ROOT, data)], 2);
    let (mut instance, layout) = open(&bytes).expect("it reads");
    assert_eq!(write(&instance, &layout).expect("it writes"), bytes);

    let Value::Map(pairs) = field(&mut instance, 0x6A6A_0000) else {
        panic!("a map")
    };
    pairs[0].1 = Value::UInt(42);
    let written = write(&instance, &layout).expect("a value changes in its slot");
    let (again, _) = open(&written).expect("it reads back");
    assert_eq!(again, instance);
    // The one value changed in its slot; the loader's CHKS is recomputed too, so the frame's
    // checksum word differs from the original. Nothing else moved.
    assert_eq!(written.len(), bytes.len());
    let chk = written.len() - 8; // the 0x14 CHKS frame's checksum word at [chk, chk + 4)
    let body_differ = bytes
        .iter()
        .zip(&written)
        .enumerate()
        .filter(|(i, (a, b))| a != b && !(chk..chk + 4).contains(i))
        .count();
    assert_eq!(
        body_differ, 1,
        "only the edited value moves outside the checksum"
    );
    let stored_sum = u32::from_be_bytes(written[chk..chk + 4].try_into().unwrap());
    assert_eq!(super::super::chks::checksum(&written), Some(stored_sum));
    assert_ne!(
        &bytes[chk..chk + 4],
        &written[chk..chk + 4],
        "the CHKS is recomputed for the edit"
    );

    let Value::Map(pairs) = field(&mut instance, 0x6A6A_0000) else {
        panic!("a map")
    };
    pairs.push((Value::UInt(7), Value::UInt(8)));
    let err = write(&instance, &layout).expect_err("refused").to_string();
    assert!(err.contains("its keys are 64-bit integers"), "{err}");
}

#[test]
fn an_empty_array_the_document_kept_behind_a_pointer_keeps_it() {
    const U32: u32 = 0x15;
    assert_eq!((ROOT % 11, U32 % 11), (3, 10));
    let root = Class {
        name: ROOT,
        size: 0x20,
        members: vec![
            member(0x6C6C_0000, 0x00, 0x52, 1, 0),
            member(ARRAY_INFO_NAME_HASH, 0, 0x15, 0, 0),
            member(0x6C6C_0002, 0x10, COUNTED_ARRAY, 1, 0),
        ],
    };
    // An empty array pointing at the end of block 2, which a one-element array fills.
    let mut data = pointer(2, 4).to_le_bytes().to_vec();
    data.extend([0; 8]);
    data.extend(words(&[1, 1]));
    data.extend(pointer(2, 0).to_le_bytes());
    let bytes = body(
        &[root],
        &[(ROOT, data), (U32, 0x1122_3344u32.to_le_bytes().to_vec())],
        1,
    );
    let (instance, layout) = open(&bytes).expect("it reads");
    assert_eq!(
        instance.get(&name(0x6C6C_0000)),
        Some(&Value::Array(Vec::new()))
    );
    assert_eq!(write(&instance, &layout).expect("it writes"), bytes);
}
