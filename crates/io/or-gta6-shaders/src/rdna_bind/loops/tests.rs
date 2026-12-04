use super::*;

/// The game's buffer at binding 3, whose numbers no loop may hang on.
const H: u32 = 0x7B09_BD38;

/// A stage whose `body` runs before `tail`, its loop: `draw` is a draw's dwords (noughts), `game`
/// only the game fills, `rw` and `rv` are writable buffers the editor binds as noughts, `rest`
/// a buffer of the game's whose noughts are its state at rest, `stated` a buffer of stated
/// bytes, and `model` one the renderer fills.
fn module(body: &str, tail: &str) -> naga::Module {
    let text = format!(
        "@group(0) @binding(0) var<uniform> draw: vec4<u32>;
@group(0) @binding(3) var<uniform> game: vec4<u32>;
@group(0) @binding(5) var<storage, read_write> rw: array<atomic<u32>, 4>;
@group(0) @binding(6) var<storage, read_write> rv: array<u32, 4>;
@group(0) @binding(7) var<uniform> rest: array<vec4<u32>, 2>;
@group(0) @binding(8) var<uniform> stated: array<vec4<u32>, 2>;
@group(0) @binding(9) var<storage> model: array<u32>;
var<private> carried: u32;
fn run(n: u32) -> u32 {{
    var i: u32 = 0u;
    loop {{ if i >= n {{ break; }} i = i + 1u; }}
    return i;
}}
@compute @workgroup_size(1) fn main() {{
    var count: u32;
    count = 4u;
    var i: u32 = 0u;
    {body}
    {tail}
    rv[3] = i;
}}"
    );
    naga::front::wgsl::parse_str(&text).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&text)))
}

/// The words of `stated`: dword 5 is 3, dword 6 is the float 1.0.
fn stated_bytes() -> Vec<u8> {
    let mut words = [0u32; 8];
    (words[5], words[6]) = (3, 1f32.to_bits());
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn bindings() -> Vec<Binding> {
    let bound = |binding, words, game| Binding {
        at: (0, binding),
        words,
        game,
    };
    vec![
        bound(0, Words::Zero, None),
        bound(3, Words::Unknown, Some(H)),
        bound(5, Words::Zero, None),
        bound(6, Words::Zero, None),
        bound(7, Words::Zero, None),
        bound(8, Words::Bytes(stated_bytes()), None),
        bound(9, Words::Unknown, None),
    ]
}

const LOOP: &str = "loop { if i >= count { break; } i = i + 1u; }";

/// How the loops of the entry point end, the helper's loop first.
fn ends(body: &str, tail: &str) -> Vec<Ends> {
    judge(&module(body, tail), &bindings()).ends
}

/// How the entry point's own loop ends.
fn main_loop(body: &str) -> Ends {
    ends(body, LOOP)[1]
}

#[test]
fn a_float_decides_a_branch_only_where_every_device_computes_it_alike() {
    for body in [
        "let z = bitcast<f32>(draw.x | 0x80000000u); let s = 0.0 + z;
         if (bitcast<u32>(s) ^ 0x80000000u) == 0u { } else { count = game.x; }",
        "if bitcast<f32>(draw.x | 1u) == 0.0 { count = game.x; }",
        "if !(bitcast<f32>(draw.x) < bitcast<f32>(draw.x | 2u)) { count = game.x; }",
        "let s = bitcast<f32>(draw.x | 1u) + 0.0; if bitcast<u32>(s) == 1u { } else { count = game.x; }",
        "let s = bitcast<f32>(draw.x | 0x7F800001u) + 0.0;
         if (bitcast<u32>(s) ^ 0x7F800001u) == 0u { } else { count = game.x; }",
    ] {
        assert_eq!(main_loop(body), Ends::Game(H), "{body}");
    }
    // A plain float is folded.
    let plain = "if bitcast<f32>(draw.x | 0x3F800000u) < 2.0 { } else { count = game.x; }";
    assert_eq!(main_loop(plain), Ends::Literal(5));
}

#[test]
fn a_loop_not_shown_to_end_is_told_from_one_shown_to_run_away() {
    // A step that a `continue` before it may skip, a counter stored twice, no exit.
    for tail in [
        "loop { if model[0] != 0u { continue; } i = i + 1u; if i >= 4u { break; } }",
        "loop { i = i + 1u; if model[1] != 0u { i = 0u; } if i >= 4u { break; } }",
        "loop { if model[0] == i { break; } i = i + 1u; }",
    ] {
        assert_eq!(ends("", tail)[1], Ends::Unshown, "{tail}");
    }
    // Every exit known and none taken.
    assert_eq!(
        ends("", "loop { if draw.x != 0u { break; } }")[1],
        Ends::Runaway
    );
    // An exit not tested every turn may yet be taken.
    let deep =
        "loop { if model[0] != 0u { if model[1] != 0u { break; } } if draw.x != 0u { break; } }";
    assert_eq!(ends("", deep)[1], Ends::Unshown);
}
