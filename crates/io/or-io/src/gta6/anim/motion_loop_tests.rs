use std::sync::Arc;

use super::*;
use crate::container::rpf::{Rpf9Form, Rpf9Sections};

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
    &resource
        .sections
        .as_ref()
        .expect("sections")
        .virtual_section
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

fn place(resource: &AnimResource, name: &str) -> usize {
    (resource.motions.iter())
        .position(|m| m.name == format!("pack:/{name}.motion"))
        .expect("the motion")
}

fn looping(motion: usize, looped: bool) -> AnimEdit {
    AnimEdit::MotionLoop { motion, looped }
}

#[test]
fn a_motion_is_looped_by_bit_0_of_its_word_at_0x54_alone() {
    let mut b = Bytes(build_motions().bytes);
    assert!(read(&b.0).expect("reads").motions.iter().all(|m| !m.looped));
    let (idle, walk) = (motion_at(&b.0, "idle"), motion_at(&b.0, "walk"));
    b.u32(idle + 0x54, 1 | 4);
    b.u32(walk + 0x54, 2 | 4);
    let read = read(&b.0).expect("reads");
    assert!(read.motions[place(&read, "idle")].looped);
    assert!(!read.motions[place(&read, "walk")].looped);
}

#[test]
fn a_motion_s_loop_is_set_and_cleared_in_one_bit_and_the_section_keeps_its_length() {
    let mut b = Bytes(build_motions().bytes);
    let walk_at = motion_at(&b.0, "walk");
    b.u32(walk_at + 0x54, 0x10);
    let resource = opened(b.0.clone());
    let walk = place(&resource, "walk");

    let set =
        edit_in_extent(&resource, &looping(walk, true)).expect("a one-bit edit keeps every length");
    assert!(set.edited && set.motions[walk].looped);
    assert_eq!(word(section(&set), walk_at + 0x54), 0x11);
    let changed: Vec<usize> = (0..b.0.len())
        .filter(|&i| section(&set)[i] != b.0[i])
        .collect();
    assert_eq!(changed, [walk_at + 0x54]);
    assert!(read(section(&set)).expect("reads again").motions[walk].looped);

    let cleared = edit(&set, &looping(walk, false)).expect("edits");
    assert!(!cleared.motions[walk].looped);
    assert_eq!(section(&cleared), &b.0[..]);
}

#[test]
fn a_loop_of_a_motion_the_resource_does_not_hold_is_refused() {
    let motions = opened(build_motions().bytes);
    let past = looping(motions.motions.len(), true);
    assert!(matches!(
        edit(&motions, &past),
        Err(AnimError::Unwritten(_))
    ));
    let clips = opened(build(&Spec::default()).bytes);
    assert!(matches!(
        edit(&clips, &looping(0, true)),
        Err(AnimError::Unwritten(_))
    ));
}

#[path = "motion_loop_build_tests.rs"]
mod on_the_build;
