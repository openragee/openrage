use super::*;
use crate::dxbc_testing::{rdef, textured_pixel_shader};

/// The textured shader's own reflection: `b3`, `t5` and `s2`.
fn its_reflection() -> Vec<u8> {
    rdef(&[
        ("Globals", 0, 3),
        ("Diffuse", 2, 5),
        ("DiffuseSampler", 3, 2),
    ])
}

fn reflect(rdef: &[u8]) -> DxbcReflection {
    DxbcReflection::parse(rdef).expect("the hand-built RDEF parses")
}

fn translated(container: &[u8]) -> Vec<u8> {
    or_shader_front::dxbc_to_spirv(container).expect("the translator takes the shader")
}

#[test]
fn an_append_buffer_is_expected_to_bind_a_counter_too() {
    let reflection = reflect(&rdef(&[
        ("Visible", 9, 1),
        ("Plain", 4, 2),
        ("Consumed", 10, 3),
        ("Counted", 11, 4),
    ]));
    // Each u# at 160 + register, with its counter at 224 + register for the append, consume and counted kinds and not the plain one
    assert_eq!(
        expected(&reflection, &BindingLayout::OPENRAGE),
        BTreeSet::from([
            (0, 161),
            (0, 162),
            (0, 163),
            (0, 164),
            (0, 225),
            (0, 227),
            (0, 228)
        ])
    );
}

#[test]
fn a_module_whose_stage_the_layout_put_in_the_wrong_set_does_not_agree() {
    // A pixel shader translated for the vertex stage's set binds set 0, and its reflection is judged in set 1
    let container = textured_pixel_shader(3, 5, 2, Some(its_reflection()));
    let in_the_vertex_set =
        or_shader_front::dxbc_to_spirv_with(&container, &BindingLayout::OPENRAGE).unwrap();
    assert_eq!(
        agreement(&container, &in_the_vertex_set, &BindingLayout::OPENRAGE),
        Agreement::Differs
    );
}
