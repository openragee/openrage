//! The skin kind of GTA VI's tiled lighting, as the resolve ports it: the matte of its program on
//! made-up inputs, and skin lit brighter than the standard material under the same sun.

use super::translucency_tests::{computed, leaf_functions};

/// What the pixel `x` of a row computes: the skin's matte at four cosines, then the kind of the
/// skin's byte and the resolve's own number for it.
const CASES: &str = r#"
const PI: f32 = 3.14159265;

@vertex fn corner(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let at = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    return vec4<f32>(at, 0.0, 1.0);
}

@fragment fn worked(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    switch u32(at.x) {
        case 0u: { return vec4<f32>(skin_matte(1.0), skin_matte(0.5), skin_matte(0.0), skin_matte(-0.5)); }
        case 1u: { return vec4<f32>(f32(kind_of(29.0 / 255.0)), f32(SKIN), f32(skin_matte(0.005)), 0.0); }
        default: { return vec4<f32>(0.0); }
    }
}
"#;

fn near(seen: f32, expected: f64, within: f64) -> bool {
    (f64::from(seen) - expected).abs() <= within
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn skin_s_matte_is_the_falloff_table_s_first_share_over_pi_and_its_kind_is_twenty_nine() {
    let source = format!("{CASES}{}", leaf_functions());
    let Some(seen) = computed("skin_s_matte_is_the_falloff_table_s_first_share", &source) else {
        return;
    };
    // Worked by hand: the table's first share is the cosine, held to 0.999, and soft only within
    // half a degree of the terminator.
    let [head_on, half, edge, behind] = seen[0];
    assert!(near(head_on, 0.317992, 1e-5), "{head_on}");
    assert!(near(half, 0.159155, 1e-5), "{half}");
    assert!(near(edge, 0.000675, 2e-5), "{edge}");
    assert_eq!(behind, 0.0);
    let [kind, skin, grazing, _] = seen[1];
    assert_eq!((kind, skin), (29.0, 29.0));
    assert!(near(grazing, 0.001719, 2e-5), "{grazing}");
}
