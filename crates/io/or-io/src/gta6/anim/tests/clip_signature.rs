use std::sync::Arc;

use super::*;
use crate::container::rpf::{Rpf9Form, Rpf9Sections};

/// The standard CRC-32 bit by bit from `state`, with no table: the check the writer's is held to.
fn straight(state: u32, bytes: &[u8]) -> u32 {
    let mut c = !state;
    for b in bytes {
        c ^= u32::from(*b);
        for _ in 0..8 {
            c = if c & 1 == 1 {
                (c >> 1) ^ 0xEDB8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn le(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// `bytes` with a block map of one virtual block at their end, which root 0x08 points at.
fn mapped(mut bytes: Vec<u8>) -> Vec<u8> {
    let map = bytes.len().next_multiple_of(16);
    bytes.resize(map + 24, 0);
    bytes[map + 8] = 1;
    bytes[0x08..0x10].copy_from_slice(&(VIRTUAL + map as u64).to_le_bytes());
    bytes
}

fn opened(bytes: Vec<u8>) -> AnimResource {
    let mut resource = read(&bytes).expect("reads");
    resource.sections = Some(Arc::new(Rpf9Sections {
        form: Rpf9Form::BlockMapped,
        virtual_section: bytes,
        physical: Vec::new(),
    }));
    resource
}

fn section(resource: &AnimResource) -> &[u8] {
    &(resource.sections.as_ref())
        .expect("sections")
        .virtual_section
}

/// The one clip's stored signature and the one its fields give.
fn signed(bytes: &[u8]) -> (u32, u32) {
    let signatures = clip_signatures(bytes).expect("the clips read");
    assert_eq!(signatures.len(), 1);
    signatures[0]
}

fn groups() -> Spec {
    Spec {
        clip: 2,
        ..Spec::default()
    }
}

#[test]
fn a_clip_of_groups_signs_each_entry_from_0_and_its_warp_list_s_crc() {
    let built = build(&groups());
    let points: Vec<u8> = (WARP.iter())
        .flat_map(|[x, y]| le(&[x.to_bits(), y.to_bits(), 0, 0]))
        .collect();
    let warp = straight(0, &points);
    let entry = |start: f32, end: f32, rate: f32, warp: u32| {
        let fields = le(&[
            SIGNATURE,
            start.to_bits(),
            end.to_bits(),
            rate.to_bits(),
            warp,
        ]);
        straight(0, &fields)
    };
    let entries = le(&[entry(0.0, 1.0, 1.0, 0), entry(0.25, 0.75, 2.0, warp)]);
    assert_eq!(signed(&built.bytes), (0, straight(2, &entries)));
}

#[test]
fn a_dof_list_edit_signs_again_every_clip_that_plays_the_animation() {
    for spec in [Spec::default(), groups()] {
        let resource = opened(mapped(build(&spec).bytes));
        let add = AnimEdit::AddDof {
            animation: AnimAt::default(),
            dof: Dof {
                id: 7,
                track: hash("boneScale"),
                kind: DofKind::Vector3,
            },
            value: [1.0, 1.0, 1.0, 0.0],
        };
        let added = edit(&resource, &add).expect("edits");
        assert!(the_animation(&added).signature_holds());
        let (stored, computed) = signed(section(&added));
        assert_eq!(stored, computed, "clip type {}", spec.clip);
        assert_ne!(computed, signed(section(&resource)).1);
    }
}
