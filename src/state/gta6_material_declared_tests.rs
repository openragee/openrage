use or_io::gta5::shaders::shader_defs::{ShaderDef, ShaderParamDef, ShaderParamKind};

use super::*;

const TEXTURE: u32 = 0x1111_0001;
/// A member of a buffer the engine fills, which no drawable holds.
const ENGINE: u32 = 0x4444_0001;

/// A declared parameter of `kind` named `hash_` and its hash, in `cbuffer`, at `place` (its
/// buffer's rank among those a drawable holds, and its byte offset) for a constant a drawable holds.
fn def(
    hash: u32,
    kind: ShaderParamKind,
    cbuffer: Option<&str>,
    place: Option<(u8, u16)>,
) -> ShaderParamDef {
    ShaderParamDef {
        name: format!("hash_{hash:08X}"),
        name_hash: hash,
        kind,
        array_len: 1,
        register: place.map_or(0, |(_, offset)| (offset / 16) as u8),
        cbuffer: cbuffer.map(str::to_string),
        drawable_place: place,
        semantic: None,
        semantic_hash: None,
        ui_name: None,
        default: None,
        preset_default: None,
    }
}

/// An effect of one texture, four constants in `cb0`, one in `cb1` and one in a buffer the engine
/// fills; the float2 sets a default and lies at 8, where no packing would put it.
fn effect() -> ShaderDef {
    let mut float2 = def(
        0x3333_0002,
        ShaderParamKind::Float2,
        Some("cb0"),
        Some((0, 8)),
    );
    float2.default = Some(ShaderParamValue::Floats(vec![0.5, 2.0]));
    ShaderDef {
        name: "made_up_effect".into(),
        name_hash: 0x00C0_FFEE,
        effect: "made_up_effect".into(),
        draw_bucket: None,
        vertex_type: 0,
        traits: Vec::new(),
        parameters: vec![
            def(TEXTURE, ShaderParamKind::Texture, None, None),
            def(ENGINE, ShaderParamKind::Float4, Some("cbEngine"), None),
            def(
                0x3333_0001,
                ShaderParamKind::Float,
                Some("cb0"),
                Some((0, 0)),
            ),
            float2,
            def(
                0x3333_0003,
                ShaderParamKind::Float3,
                Some("cb0"),
                Some((0, 16)),
            ),
            def(
                0x3333_0004,
                ShaderParamKind::Float4x4,
                Some("cb0"),
                Some((0, 32)),
            ),
            def(
                0x3333_0005,
                ShaderParamKind::Float4,
                Some("cb1"),
                Some((1, 0)),
            ),
        ],
    }
}

fn constant(hash: u32, buffer: u8, offset: u16, words: Vec<u32>) -> Parameter {
    Parameter {
        hash,
        value: ParameterValue::Constant {
            buffer,
            offset,
            words,
        },
    }
}

/// Where each constant of `s` lies: its hash, buffer, offset and word count.
fn laid(s: &Shader) -> Vec<(u32, u8, u16, usize)> {
    (s.parameters.iter())
        .filter_map(|p| match &p.value {
            ParameterValue::Constant {
                buffer,
                offset,
                words,
            } => Some((p.hash, *buffer, *offset, words.len())),
            ParameterValue::Texture { .. } => None,
        })
        .collect()
}

#[test]
fn a_declared_constant_goes_in_the_buffer_and_at_the_byte_its_effect_states() {
    let effect = effect();
    let held = Shader {
        name_hash: effect.name_hash,
        texture_keys: Vec::new(),
        parameters: vec![constant(0x3333_0001, 0, 0, vec![7])],
    };
    let added = with_declared(&held, &effect, 0x3333_0002).expect("added");
    assert_eq!(
        laid(&added),
        [(0x3333_0001, 0, 0, 1), (0x3333_0002, 0, 8, 2)]
    );
    let other = with_declared(&held, &effect, 0x3333_0005).expect("added");
    assert_eq!(
        laid(&other)[1],
        (0x3333_0005, 1, 0, 4),
        "the buffer its buffer's rank names"
    );
    assert!(with_declared(&held, &effect, 0x3333_0001).is_err(), "held");
    assert!(
        with_declared(&held, &effect, 0x5555_0001).is_err(),
        "undeclared"
    );
    assert!(
        with_declared(&held, &effect, ENGINE).is_err(),
        "a member of a buffer the engine fills"
    );

    // A shader holding a constant elsewhere than the effect places it is not added to.
    let stale = Shader {
        parameters: vec![constant(0x3333_0001, 3, 8, vec![7])],
        ..held.clone()
    };
    assert!(with_declared(&stale, &effect, 0x3333_0002).is_err());
}
