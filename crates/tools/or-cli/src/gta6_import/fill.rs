//! A channel a GTA VI geometry declares and the mesh omits, at a changed vertex count, given the
//! stated default `mesh import --fill-missing` gives a GTA V geometry's: a normal +Z, a tangent +X,
//! a colour white, a texcoord 0, and a skin of one whole weight on the first palette slot.

use std::collections::BTreeSet;

use or_io::gta6::headerless::{Geometry, GeometryEdit};

const NORMAL: [f32; 3] = [0.0, 0.0, 1.0];
const TANGENT: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const WHITE: [f32; 4] = [1.0; 4];
const WHOLE: [f32; 4] = [1.0, 0.0, 0.0, 0.0];

/// `edit` with each channel `g` declares and `edit` gives no values for filled with its default;
/// the channels filled, ascending. At `g`'s own vertex count nothing is filled, since the write
/// keeps what the geometry holds.
pub(super) fn defaults(edit: &mut GeometryEdit, g: &Geometry) -> Vec<u8> {
    let n = edit.positions.len();
    if n == g.vertex_count as usize {
        return Vec::new();
    }
    let mut filled = BTreeSet::new();
    let declared = |k: u8| g.channels.iter().any(|c| c.index == k);
    if declared(4) && edit.normals.is_empty() {
        edit.normals = vec![NORMAL; n];
        filled.insert(4);
    }
    // Texcoord 0's tangent is channel 4's frame word, or channel 8 beside a 10:10:10 normal.
    if !g.vertices.tangents.is_empty() && edit.tangents.is_empty() {
        edit.tangents = vec![TANGENT; n];
        let framed = g.channels.iter().any(|c| c.index == 4 && c.code == 0x29);
        filled.insert(if framed { 4 } else { 8 });
    }
    for c in (24..=26).filter(|c| declared(*c)) {
        if fill(&mut edit.colours, c, WHITE, n) {
            filled.insert(c);
        }
    }
    // Channel 33 is texcoord 5 only in its 4-byte form; its 8-byte form derives from the positions.
    let texcoord = |c: u8| c < 33 || g.channels.iter().any(|k| k.index == 33 && k.code == 0x26);
    for c in (28..=33).filter(|c| declared(*c) && texcoord(*c)) {
        if fill(&mut edit.uvs, c, [0.0; 2], n) {
            filled.insert(c);
        }
    }
    for c in (9..=11).filter(|c| declared(*c)) {
        if fill(&mut edit.uv_tangents, c, TANGENT, n) {
            filled.insert(c);
        }
    }
    // The mesh states no skin: lane 0 names palette slot 0 and holds all of the weight.
    if declared(20) && edit.joints.is_empty() {
        for c in [20, 21].into_iter().filter(|c| declared(*c)) {
            edit.joints.push((c, vec![[0; 4]; n]));
            filled.insert(c);
        }
        for (c, value) in [(16, WHOLE), (17, [0.0; 4])] {
            if declared(c) && fill(&mut edit.weights, c, value, n) {
                filled.insert(c);
            }
        }
    }
    filled.into_iter().collect()
}

/// `value` for each of `n` vertices as channel `c` of `list`, where `list` holds no channel `c`;
/// whether it was added.
fn fill<T: Clone>(list: &mut Vec<(u8, Vec<T>)>, c: u8, value: T, n: usize) -> bool {
    let given = list.iter().any(|(k, _)| *k == c);
    if !given {
        list.push((c, vec![value; n]));
    }
    !given
}
