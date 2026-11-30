use std::sync::Arc;

use super::*;
use crate::container::rpf::{Rpf9Form, Rpf9Sections};

/// Steps spanning `0 ..= 2^Q - 1` exactly, as every channel of the game does.
fn spanning(frames: usize) -> Vec<i64> {
    let mut q = quantised(frames, 3);
    let lo = *q.iter().min().expect("a frame");
    q.iter_mut().for_each(|x| *x -= lo);
    let bits = 64 - (*q.iter().max().expect("a frame") as u64).leading_zeros();
    q[0] = 0;
    q[frames - 1] = (1 << bits) - 1;
    q
}

/// Steps rising evenly from 0 to 65,535, whose second differences are at most one.
fn ramp(frames: usize) -> Vec<i64> {
    (0..frames as i64)
        .map(|f| f * 65_535 / (frames as i64 - 1))
        .collect()
}

fn spec_of(q: &[i64]) -> Spec {
    let mut constants = floats(&[1.0, 2.0, 3.0, 0.5]);
    constants.extend(delta_channel(q));
    Spec {
        frames: q.len() as u16,
        constants,
        ..Spec::default()
    }
}

fn opened(bytes: Vec<u8>, form: Rpf9Form) -> AnimResource {
    let mut resource = read(&bytes).expect("reads");
    resource.sections = Some(Arc::new(Rpf9Sections {
        form,
        virtual_section: bytes,
        physical: Vec::new(),
    }));
    resource
}

fn key(frame: u16, value: f32) -> AnimEdit {
    AnimEdit::Key {
        animation: AnimAt {
            set: 0,
            animation: 0,
        },
        dof: 2,
        component: 0,
        frame,
        value,
    }
}

fn section(resource: &AnimResource) -> &[u8] {
    &resource
        .sections
        .as_ref()
        .expect("sections")
        .virtual_section
}

fn step_value(q: i64) -> f32 {
    section10::value(SCALE, OFFSET, q)
}

#[test]
fn an_unchanged_resource_written_through_the_encoder_is_the_section_it_was_read_from() {
    for bytes in [
        build(&Spec::default()).bytes,
        build(&spec_of(&spanning(130))).bytes,
    ] {
        assert!(reencode(&bytes, false).expect("writes") == bytes);
    }
    // A zero word before the lanes still decodes, and is no tightest encoding.
    let q = spanning(70);
    let mut loose = delta_channel(&q);
    let lanes = loose.len() - 8 * (loose[1] >> 16) as usize;
    loose.insert(lanes, 0);
    loose[0] += 1;
    let mut spec = spec_of(&q);
    spec.constants.truncate(4);
    spec.constants.extend(loose);
    let bytes = build(&spec).bytes;
    let tight = reencode(&bytes, false).expect("writes");
    assert!(tight != bytes);
    assert_eq!(
        read(&tight).expect("reads").sets[0].animations[0].delta_value(2, 0, 40),
        Some(step_value(q[40]))
    );
    assert!(reencode(&tight, false).expect("writes") == tight);
}

#[test]
fn a_mover_entry_of_section_10_follows_its_channel_when_one_before_it_grows() {
    let (first, second) = (ramp(70), quantised(70, 9));
    let mut spec = spec_of(&first);
    spec.dofs.push((4, "moverAbsoluteTranslation"));
    spec.sections[2].1.push(3 << 2);
    let mover_word = spec.constants.len() as u16;
    spec.constants.extend(delta_channel(&second));
    let mut built = build(&spec);
    let data_size = u32::from_le_bytes(
        built.bytes[built.block + 4..][..4]
            .try_into()
            .expect("four"),
    );
    let mut block = built.bytes[built.block..built.block + 0x20 + data_size as usize].to_vec();
    block.extend([10, 0]);
    block.extend(mover_word.to_le_bytes());
    block.extend([0, 0]);
    block[4..8].copy_from_slice(&(data_size + 6).to_le_bytes());
    block[0x1F] = 1 << 4;
    let at = built.bytes.len().next_multiple_of(16);
    built.bytes.resize(at, 0);
    built.bytes.extend(&block);
    let slot = pointer_at(&built.bytes, built.animation + 0x50);
    built.bytes[slot..slot + 8].copy_from_slice(&(VIRTUAL + at as u64).to_le_bytes());
    built.bytes[built.animation + 0x48..][..4]
        .copy_from_slice(&(data_size + 6 + 0x20).to_le_bytes());
    assert!(reencode(&built.bytes, false).expect("writes") == built.bytes);

    let resource = opened(built.bytes, Rpf9Form::BlockMapped);
    let edited = edit(&resource, &key(31, step_value(0))).expect("edits");
    let bytes = section(&edited);
    let block = pointer_at(bytes, pointer_at(bytes, built.animation + 0x50));
    let constant_size = u32::from_le_bytes(bytes[block + 0xC..][..4].try_into().expect("four"));
    let stride = |at: usize| {
        u32::from_le_bytes(
            bytes[block + 0x20 + 4 * at..][..4]
                .try_into()
                .expect("four"),
        )
    };
    let moved = 4 + stride(4) as usize;
    assert_ne!(moved, usize::from(mover_word));
    assert_eq!(moved + stride(moved) as usize, constant_size as usize / 4);
    let data_size = u32::from_le_bytes(bytes[block + 4..][..4].try_into().expect("four")) as usize;
    let entry = &bytes[block + 0x20 + data_size - 6..block + 0x20 + data_size];
    assert_eq!(entry, [10, 0, moved as u8, (moved >> 8) as u8, 0, 0]);
    let animation = &edited.sets[0].animations[0];
    for (frame, step) in second.iter().enumerate() {
        assert_eq!(
            animation.delta_value(3, 0, frame as u16),
            Some(step_value(*step))
        );
    }
    assert!(reencode(bytes, false).expect("writes") == bytes);
}
