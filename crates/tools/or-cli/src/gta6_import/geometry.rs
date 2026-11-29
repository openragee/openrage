//! One geometry of a GTA VI drawable replaced from one glTF mesh primitive, as `model replace
//! --geometry` asks: kept in its own declaration, shader, model palette and level, its vertices
//! quantised to the channels it declares; refused by name where the mesh needs a channel the
//! declaration lacks, a bone the model's palette lacks, or more vertices than a vertex list names.

use or_interchange::{Mesh, Object, Primitive, Scene};
use or_io::container::rpf::{Rpf9Role, Rpf9Sections};
use or_io::gta6::headerless::{
    read_skeleton_of, rebox_bind_pose, replace_geometry, Geometry, GeometryAt, GeometryEdit, Model,
    SkeletonOwner,
};

use super::{address, declared, drawable_of, edit_of, fill, label, located, paired, skin};

/// A geometry's vertex list holds u16 entries, so it names at most this many vertices.
const VERTEX_LIST: usize = 0x1_0000;

/// What a one-geometry replace is asked.
#[derive(Debug, Clone, Copy)]
pub struct GeometryReplace {
    /// The dictionary entry whose drawable holds the geometry; `None` for the body's own.
    pub entry: Option<u32>,
    pub at: GeometryAt,
    /// The glTF's primitive, counted over its meshes in order; `None` for its only one.
    pub primitive: Option<usize>,
    /// A channel the mesh omits at another vertex count takes its stated default.
    pub fill_missing: bool,
}

/// The primitive `k` names, else the glTF's only one, else the one whose mesh names `at`.
fn primitive(
    scene: &Scene,
    at: GeometryAt,
    k: Option<usize>,
) -> Result<(&Object, &Primitive), String> {
    type Found<'a> = (&'a Object, &'a Mesh, usize, &'a Primitive);
    let all: Vec<Found<'_>> = (scene.objects.iter())
        .flat_map(|o| {
            (o.meshes.iter()).flat_map(move |m| {
                (m.primitives.iter().enumerate()).map(move |(slot, p)| (o, m, slot, p))
            })
        })
        .collect();
    if let Some(k) = k {
        return (all.get(k).map(|(o, _, _, p)| (*o, *p))).ok_or_else(|| {
            format!(
                "the glTF holds {} primitives, so none is primitive {k}",
                all.len()
            )
        });
    }
    if let [(o, _, _, p)] = all.as_slice() {
        return Ok((*o, *p));
    }
    let named: Vec<&Found<'_>> = (all.iter())
        .filter(|(_, m, slot, p)| address(m, *slot, p).is_ok_and(|a| a == at))
        .collect();
    match named.as_slice() {
        [(o, _, _, p)] => Ok((*o, *p)),
        _ => Err(format!(
            "the glTF holds {} primitives and {} of them name {}: --primitive K chooses one",
            all.len(),
            named.len(),
            label(at)
        )),
    }
}

/// Why `p` would need what `g` does not hold: a channel it does not declare, or more vertices
/// than its vertex list names; `None` where it needs nothing more.
fn lacking(g: &Geometry, p: &Primitive) -> Option<String> {
    let has = |k: u8| g.channels.iter().any(|c| c.index == k);
    let n = p.positions.len();
    if n > VERTEX_LIST {
        return Some(format!(
            "the mesh holds {n} vertices, past the 65,536 a geometry's 16-bit vertex list names; \
             a geometry replace does not cut a mesh into more geometries"
        ));
    }
    let texcoords = declared(g, 28..=33);
    if paired(&p.uvs, &p.uv_channels, &texcoords).1 > 0 {
        return Some(format!(
            "the mesh gives {} texcoord sets and the geometry declares {} texcoord channels, so a \
             set has no channel",
            p.uvs.len(),
            texcoords.len()
        ));
    }
    let colours = declared(g, 24..=26);
    if paired(&p.colours, &p.colour_channels, &colours).1 > 0 {
        return Some(format!(
            "the mesh gives {} colour sets and the geometry declares {} colour channels, so a set \
             has no channel",
            p.colours.len(),
            colours.len()
        ));
    }
    let weighted = !p.joints.is_empty() && p.weights.iter().flatten().any(|w| *w > 0.0);
    if weighted && !has(20) {
        return Some(
            "the mesh is skinned and the geometry declares no blend indices, so it hangs off one \
             bone"
                .into(),
        );
    }
    None
}

/// Texcoord 0's tangent at each vertex of `p` from its normals and triangles, where the geometry
/// holds tangents, the mesh gives none and its vertex count is another; `None` otherwise.
fn derived_tangents(g: &Geometry, p: &Primitive) -> Option<Vec<[f32; 4]>> {
    let n = p.positions.len();
    let fits = !g.vertices.tangents.is_empty()
        && p.tangents.is_empty()
        && n != g.vertex_count as usize
        && p.normals.len() == n
        && p.uvs.first().is_some_and(|uv| uv.len() == n)
        && p.indices.len().is_multiple_of(3)
        && p.indices.iter().all(|i| (*i as usize) < n);
    // The shared builder gives the sign the other way about.
    fits.then(|| {
        (or_interchange::doctor::prop::tangents_of(p).into_iter())
            .map(|[x, y, z, w]| [x, y, z, -w])
            .collect()
    })
}

/// What `p` gives geometry `g` of `model`, its joints mapped onto the palette the model holds,
/// and the channels filled with a stated default where `fill_missing` asks.
fn edit_for(
    g: &Geometry,
    model: &Model,
    p: &Primitive,
    wearer: &skin::Wearer<'_>,
    fill_missing: bool,
) -> Result<(GeometryEdit, Vec<u8>), String> {
    let (mut edit, _) = edit_of(g, p);
    if let Some(tangents) = derived_tangents(g, p) {
        edit.tangents = tangents;
    }
    let n = p.positions.len();
    let bare = p.joints.len() != n || p.weights.len() != n;
    // No bone is added to the palette: the model's other geometries index it too.
    match skin::fill(&mut edit, g, model, p, wearer, &[]) {
        Err(_) if fill_missing && bare => {}
        done => done.map_err(|e| {
            format!("{e}; a geometry replace keeps its model's palette, which adds no bone")
        })?,
    }
    let filled = match fill_missing {
        true => fill::defaults(&mut edit, g),
        false => Vec::new(),
    };
    Ok((edit, filled))
}

/// `sections` with geometry `how.at` replaced from one primitive of `scene`, and a line each.
// The drawable is the body's own, a fragment's, or dictionary entry `how.entry`'s; a line says
// each thing the replace wrote or kept.
pub fn replace_gta6_geometry(
    sections: &Rpf9Sections,
    role: Rpf9Role,
    scene: &Scene,
    how: &GeometryReplace,
) -> Result<(Rpf9Sections, Vec<String>), String> {
    let at = how.at;
    let named = label(at);
    let drawable = drawable_of(sections, role, how.entry)?;
    let (g, model) = located(&drawable, at, &named)?;
    let (object, p) = primitive(scene, at, how.primitive)?;
    if let Some(why) = lacking(g, p) {
        return Err(format!("{named}: {why}"));
    }
    let owner = match (role, how.entry) {
        (_, Some(code)) => SkeletonOwner::Entry(code),
        (Rpf9Role::DrawableWithBound, None) => SkeletonOwner::Fragment,
        _ => SkeletonOwner::Drawable,
    };
    let own = read_skeleton_of(&sections.virtual_section, owner)
        .ok()
        .flatten();
    let wearer = skin::Wearer {
        bones: &object.bones,
        own: own.as_ref(),
    };
    let (edit, filled) =
        edit_for(g, model, p, &wearer, how.fill_missing).map_err(|e| format!("{named}: {e}"))?;
    let mut out = sections.clone();
    let done = replace_geometry(&mut out, role, how.entry, at, &edit)
        .map_err(|e| format!("{named}: {e}"))?;
    let w = &done.written;
    let mut lines = vec![format!(
        "{named}: {} vertices in, {} out, {} triangles, in its own declaration, shader and \
         palette",
        g.vertex_count,
        edit.positions.len(),
        edit.triangles.len()
    )];
    if w.triangles_rebuilt {
        lines.push("its meshlets built again from its triangles".into());
    } else if w.bounds_rewritten {
        lines.push("its meshlets' bounds written again round its moved vertices".into());
    }
    if !w.carried.is_empty() {
        let carried: Vec<String> = w.carried.iter().map(u8::to_string).collect();
        lines.push(format!(
            "channels {} kept as it held them",
            carried.join(", ")
        ));
    }
    if !filled.is_empty() {
        let filled: Vec<String> = filled.iter().map(u8::to_string).collect();
        lines.push(format!(
            "channels {} filled with a stated default the mesh does not give",
            filled.join(", ")
        ));
    }
    if !edit.joints.is_empty() {
        lines.push("its weights and blend indices written from the mesh's joints".into());
    }
    if !p.normals.is_empty() && !g.channels.iter().any(|c| c.index == 4) {
        lines.push("the mesh's normals left out: the geometry declares none".into());
    }
    if !p.tangents.is_empty() && g.vertices.tangents.is_empty() {
        lines.push("the mesh's tangents left out: the geometry holds none".into());
    } else if p.tangents.is_empty() && !edit.tangents.is_empty() {
        lines.push(
            "its tangents derived from the mesh's normals and first texcoord set, which give \
             none"
                .into(),
        );
    }
    lines.push(match (&done.streamed, w.table_rederived) {
        (Some(_), true) => "its per-geometry row 0 texel densities computed again from its \
                            triangles and texcoords, and its row 4 box from its vertices; the \
                            table's other rows kept"
            .into(),
        (Some(_), false) => "its per-geometry rows kept as read: none of what they derive from \
                             changed"
            .into(),
        (None, _) => "the drawable holds no per-geometry table".into(),
    });
    if w.sign_word_kept {
        lines.push(
            "its row 0 word 3 kept as read: the game reads it only for whether it is above 0"
                .into(),
        );
    }
    let moved = (g.positions.as_ref()).is_ok_and(|held| *held != edit.positions);
    if w.root_reboxed {
        lines.push("the drawable's box and sphere derived again".into());
    } else if at.level == 0 && moved {
        lines.push(match read_skeleton_of(&out.virtual_section, owner) {
            Ok(Some(skeleton)) => {
                rebox_bind_pose(&mut out, role, how.entry, &skeleton)
                    .map_err(|e| format!("the drawable's box and sphere: {e}"))?;
                "the drawable's box and sphere derived again from its level-0 vertices posed at \
                 bind"
                    .into()
            }
            Ok(None) => "the drawable's box and sphere left as read: its models hang off bones \
                         and it has no skeleton of its own to pose them at bind"
                .into(),
            Err(e) => {
                return Err(format!(
                    "the drawable's skeleton does not read, so its box and sphere are not \
                     derived from the bind pose: {e}"
                ))
            }
        });
    }
    lines.push("its content word at +0x30 kept as read".into());
    Ok((out, lines))
}

#[cfg(test)]
#[path = "geometry_tests.rs"]
mod tests;
