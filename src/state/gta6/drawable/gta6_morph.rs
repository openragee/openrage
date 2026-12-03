//! What the inspector says of a GTA VI morph target.

use or_io::gta6::headerless::MorphTarget;

/// The lines of `m`: its deltas, the base head level of detail its key names, whether it is empty,
/// and why it is not applied to a mesh.
pub(in crate::state) fn morph_lines(m: &MorphTarget, lines: &mut Vec<String>) {
    lines.push(tr!(
        "A morph target of {elements} deltas for the mesh hash_{key}. Which axis each of its three lanes holds is not known, so no delta is given as a vector.",
        elements = m.elements.len(),
        key = format!("{:08X}", m.mesh_key),
    ));
    if let Some((mesh, lod)) = m.mesh() {
        lines.push(tr!(
            "Its key names the base head mesh {mesh}, level of detail {lod}.",
            mesh = mesh,
            lod = lod,
        ));
    }
    if m.is_empty() {
        lines.push(tr!("Every step is zero: an empty target, which moves nothing.").to_string());
    }
    lines.push(
        tr!("Which vertex each delta moves is not known, so the target is not applied to a mesh.")
            .to_string(),
    );
}
