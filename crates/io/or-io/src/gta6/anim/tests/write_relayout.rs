use std::sync::Arc;

use super::*;
use crate::container::rpf::{Rpf9Form, Rpf9Sections};

const AT: AnimAt = AnimAt {
    set: 0,
    animation: 0,
};

/// `bytes` with a block map of one virtual block at their end, which root 0x08 points at, as
/// every block-mapped body has.
fn mapped(mut bytes: Vec<u8>) -> Vec<u8> {
    let map = bytes.len().next_multiple_of(16);
    bytes.resize(map + 24, 0);
    bytes[map + 8] = 1;
    bytes[0x08..0x10].copy_from_slice(&(VIRTUAL + map as u64).to_le_bytes());
    bytes
}

fn opened(bytes: Vec<u8>, form: Rpf9Form) -> AnimResource {
    let mut resource = match form {
        Rpf9Form::StoredRsc8 { .. } => read_stored(&bytes),
        Rpf9Form::BlockMapped => read(&bytes),
    }
    .expect("reads");
    resource.sections = Some(Arc::new(Rpf9Sections {
        form,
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

fn pose(dof: usize, value: [f32; 4]) -> AnimEdit {
    AnimEdit::Pose {
        animation: AT,
        dof,
        value,
    }
}

fn add(dof: Dof, value: [f32; 4]) -> AnimEdit {
    AnimEdit::AddDof {
        animation: AT,
        dof,
        value,
    }
}

#[test]
fn a_dof_posed_at_the_value_it_holds_lays_its_block_out_byte_for_byte() {
    let bytes = mapped(build(&Spec::default()).bytes);
    let resource = opened(bytes.clone(), Rpf9Form::BlockMapped);
    for edited in [pose(0, [0.5, 0.0, 0.0, 0.0]), pose(1, [1.0, 2.0, 3.0, 0.0])] {
        let same = edit(&resource, &edited).expect("edits");
        assert_eq!(section(&same), &bytes[..], "{edited:?}");
        assert!(same.edited);
    }
}

#[test]
fn a_dof_edit_the_rules_do_not_cover_is_refused_by_name() {
    let resource = opened(mapped(build(&Spec::default()).bytes), Rpf9Form::BlockMapped);
    let held = the_animation(&resource).dofs[1];
    let other = Dof {
        kind: DofKind::Other(1),
        ..held
    };
    let other = Dof {
        id: held.id ^ 1,
        ..other
    };
    for (edited, want) in [
        (add(held, [0.0; 4]), "already has a DOF"),
        (add(other, [0.0; 4]), "type 1"),
        (pose(0, [f32::NAN, 0.0, 0.0, 0.0]), "not finite"),
    ] {
        let refused = edit(&resource, &edited).expect_err("refused").to_string();
        assert!(refused.contains(want), "{want}: {refused}");
    }
    // A block-mapped section with no block map at 0x08 has nothing the list's growth can count.
    let unmapped = opened(build(&Spec::default()).bytes, Rpf9Form::BlockMapped);
    let new = Dof {
        id: 7,
        track: hash("boneScale"),
        kind: DofKind::Vector3,
    };
    let refused = edit(&unmapped, &add(new, [1.0; 4]))
        .expect_err("refused")
        .to_string();
    assert!(refused.contains("not placed"), "{refused}");
}
