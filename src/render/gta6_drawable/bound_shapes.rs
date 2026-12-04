//! A GTA VI bound drawn: its geometry children, and each primitive child as the shape it states.

use super::*;

/// One mesh for each geometry child of `bound`, every primitive of it, and the
/// meshes of each primitive child, each placed by the child's matrix and coloured by its material key.
pub(crate) fn bound_meshes(bound: &Bound) -> Vec<MeshUpload> {
    bound.children.iter().flat_map(child_meshes).collect()
}

/// A colour of its own for each material key, the same in every body.
pub(super) fn key_tint(key: u16) -> [f32; 4] {
    // The key's 15 bits shuffled one to one, so that near keys differ, then five a channel.
    let mut x = (u32::from(key) * 0x5BD1) & 0x7FFF;
    x ^= x >> 7;
    x = (x * 0x2A37) & 0x7FFF;
    let channel = |shift: u32| 0.25 + 0.75 * ((x >> shift) & 31) as f32 / 31.0;
    [channel(0), channel(5), channel(10), 1.0]
}

/// One child's meshes, placed by its matrix.
pub(crate) fn child_meshes(child: &BoundChild) -> Vec<MeshUpload> {
    placed_meshes(&child.matrix, child.bound.as_ref(), child.material_id)
}

/// The meshes of `bound` placed by `matrix`, rows as a composite's, a primitive coloured by the key of
/// its `material_id`.
pub(super) fn placed_meshes(
    matrix: &[[f32; 4]; 4],
    bound: Option<&Result<ChildBound, or_io::gta6::headerless::HeaderlessError>>,
    material_id: Option<u64>,
) -> Vec<MeshUpload> {
    let to = placement(matrix);
    let g = match bound {
        Some(Ok(ChildBound::Geometry(g))) => g,
        Some(Ok(shape)) => {
            let tint = material_id.map(|id| key_tint(material_key(id)));
            let mut out = primitive_meshes(shape);
            for mesh in &mut out {
                for v in &mut mesh.vertices {
                    v.position = to.transform_point3(Vec3::from(v.position)).to_array();
                    let normal = to.transform_vector3(Vec3::from(v.normal));
                    v.normal = normal.normalize_or_zero().to_array();
                    v.colour = tint.unwrap_or(v.colour);
                }
            }
            return out;
        }
        _ => return Vec::new(),
    };
    let positions: Vec<Vec3> = (g.vertices.iter())
        .map(|v| to.transform_point3(Vec3::from(*v)))
        .collect();
    let at = |i: u16| positions.get(usize::from(i)).copied();
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for (i, p) in g.primitives.iter().enumerate() {
        let tint = g.primitive_key(i).map_or([1.0; 4], key_tint);
        append_primitive(&mut vertices, &mut indices, p, &at, tint);
    }
    if indices.is_empty() {
        return Vec::new();
    }
    vec![MeshUpload {
        bump: false,
        vertices,
        indices,
        texture_name: None,
        skinning: None,
        palette_bones: Vec::new(),
        channels: Vec::new(),
        source: None,
    }]
}

/// Each primitive of a geometry child, by its index, as its own mesh placed by the child's matrix.
pub(crate) fn primitive_meshes_of(child: &BoundChild) -> Vec<(usize, MeshUpload)> {
    let Some(Ok(ChildBound::Geometry(g))) = &child.bound else {
        return Vec::new();
    };
    let to = placement(&child.matrix);
    let positions: Vec<Vec3> = (g.vertices.iter())
        .map(|v| to.transform_point3(Vec3::from(*v)))
        .collect();
    let at = |i: u16| positions.get(usize::from(i)).copied();
    let mut out = Vec::new();
    for (i, p) in g.primitives.iter().enumerate() {
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        append_primitive(&mut vertices, &mut indices, p, &at, [1.0; 4]);
        if !indices.is_empty() {
            let mesh = MeshUpload {
                bump: false,
                vertices,
                indices,
                texture_name: None,
                skinning: None,
                palette_bones: Vec::new(),
                channels: Vec::new(),
                source: None,
            };
            out.push((i, mesh));
        }
    }
    out
}

/// The radius in metres of the marker drawn where a primitive has no extent.
const POINT_MARKER: f32 = 0.05;

/// The triangles of primitive `p`, whose vertex `i` is at `at(i)`, appended to `v` and `ix`; a
/// capsule whose ends are one vertex is the sphere there.
pub(super) fn append_primitive(
    v: &mut Vec<MeshVertex>,
    ix: &mut Vec<u32>,
    p: &Primitive,
    at: &dyn Fn(u16) -> Option<Vec3>,
    tint: [f32; 4],
) {
    match *p {
        Primitive::Triangle {
            vertices: [a, b, c],
            ..
        } => {
            if let (Some(a), Some(b), Some(c)) = (at(a), at(b), at(c)) {
                append_polygon_triangle(v, ix, a, b, c, tint);
            }
        }
        Primitive::Sphere { centre, radius } => {
            if let Some(c) = at(centre) {
                append_polygon_sphere(v, ix, c, radius, tint);
            }
        }
        Primitive::Capsule {
            ends: [a, b],
            radius,
        } => {
            if let (Some(a), Some(b)) = (at(a), at(b)) {
                append_polygon_capsule(v, ix, a, b, radius, tint);
            }
        }
        Primitive::Cylinder {
            ends: [a, b],
            radius,
        } => match (at(a), at(b)) {
            // Ends on one vertex state no axis, and GTA V's box of it is the point: a marker.
            (Some(c), Some(_)) if a == b => append_polygon_sphere(v, ix, c, POINT_MARKER, tint),
            (Some(from), Some(to)) => append_polygon_cylinder(v, ix, from, to, radius, tint),
            _ => {}
        },
        Primitive::Box(corners) => {
            if let [Some(a), Some(b), Some(c), Some(d)] = corners.map(at) {
                append_polygon_box(v, ix, [a, b, c, d], tint);
            }
        }
    }
}

/// A mesh of `corners`' triangles over `positions`, with face normals; `None` for no triangle.
pub(super) fn mesh_of(positions: Vec<[f32; 3]>, corners: Vec<u16>) -> Option<MeshUpload> {
    if corners.is_empty() {
        return None;
    }
    let mut normals = Vec::new();
    face_normals(&positions, &corners, &mut normals);
    Some(MeshUpload {
        bump: false,
        vertices: (positions.iter().zip(&normals))
            .map(|(p, n)| MeshVertex::new(*p, *n, [0.0; 2]))
            .collect(),
        indices: corners.into_iter().map(u32::from).collect(),
        texture_name: None,
        skinning: None,
        palette_bones: Vec::new(),
        channels: Vec::new(),
        source: None,
    })
}

/// A primitive child in its own frame: GTA V's drawing of a sphere, capsule, box, disc or
/// cylinder, and the shapes GTA V has none of built from their fields.
pub(super) fn primitive_meshes(shape: &ChildBound) -> Vec<MeshUpload> {
    let Some((half, radius)) = shape.extent() else {
        return Vec::new();
    };
    let centre = match *shape {
        ChildBound::Capsule {
            box_min, box_max, ..
        }
        | ChildBound::Box { box_min, box_max } => {
            std::array::from_fn(|a| (box_min[a] + box_max[a]) / 2.0)
        }
        ChildBound::Sphere { centre, .. }
        | ChildBound::TaperedCapsule { centre, .. }
        | ChildBound::Disc { centre, .. }
        | ChildBound::Cylinder { centre, .. }
        | ChildBound::Hull { centre, .. }
        | ChildBound::Frustum { centre, .. } => centre,
        ChildBound::Geometry(_) => return Vec::new(),
    };
    let gta5 = |bound: PhBoundAny| build_bound_meshes(&bound, MaterialPalette::empty());
    let c = Vec3::from(centre);
    match *shape {
        ChildBound::Sphere { radius, .. } => gta5(PhBoundAny::PhBoundSphere(PhBoundSphere {
            base: gta5_header(centre, half, radius, radius),
            ..Default::default()
        })),
        ChildBound::Capsule { radius: margin, .. } => {
            gta5(PhBoundAny::PhBoundCapsule(PhBoundCapsule {
                base: gta5_header(centre, half, radius, margin),
                ..Default::default()
            }))
        }
        ChildBound::Box { .. } => gta5(PhBoundAny::PhBoundBox(PhBoundBox {
            base: gta5_header(centre, half, radius, 0.0),
            ..Default::default()
        })),
        ChildBound::Disc { margin, .. } => gta5(PhBoundAny::PhBoundDisc(PhBoundDisc {
            base: gta5_header(centre, half, radius, margin),
            ..Default::default()
        })),
        ChildBound::Cylinder { .. } => gta5(PhBoundAny::PhBoundCylinder(PhBoundCylinder {
            base: gta5_header(centre, half, radius, 0.0),
            ..Default::default()
        })),
        ChildBound::TaperedCapsule { radii, length, .. } => {
            let mut out: Vec<MeshUpload> = (radii.iter().zip([1.0, -1.0]))
                .flat_map(|(r, side)| {
                    let at = (c + Vec3::Y * side * length / 2.0).to_array();
                    gta5(PhBoundAny::PhBoundSphere(PhBoundSphere {
                        base: gta5_header(at, [*r; 3], *r, *r),
                        ..Default::default()
                    }))
                })
                .collect();
            out.extend(frustum(c, radii, length / 2.0));
            out
        }
        ChildBound::Frustum {
            radii,
            factors,
            height,
            margin,
            ..
        } => {
            let grown = [0, 1].map(|end| radii[end] + margin * factors[end]);
            frustum(c, grown, height / 2.0).into_iter().collect()
        }
        ChildBound::Hull {
            corners, margin, ..
        } => hull(c, &corners, margin).into_iter().collect(),
        ChildBound::Geometry(_) => Vec::new(),
    }
}

/// A GTA V bound header of the box `centre` ± `half`, with its radius and margin.
pub(super) fn gta5_header(centre: [f32; 3], half: [f32; 3], radius: f32, margin: f32) -> PhBound {
    let v4 = |p: [f32; 3], w: f32| Vec4V {
        x: p[0],
        y: p[1],
        z: p[2],
        w,
        ..Default::default()
    };
    let mut header = PhBound {
        radius_around_centroid: radius,
        bounding_box_max_xyz_margin_w: v4(std::array::from_fn(|a| centre[a] + half[a]), margin),
        centroid_offset_xyz_material_id0_w: v4(centre, 0.0),
        ..Default::default()
    };
    header.set_bounding_box_min(std::array::from_fn(|a| centre[a] - half[a]));
    header
}

/// Segments around a frustum's rings.
const RING: u16 = 24;

/// A frustum along y about `c`: radius `radii[0]` at +`half_height`, `radii[1]` at its other end.
pub(super) fn frustum(c: Vec3, radii: [f32; 2], half_height: f32) -> Option<MeshUpload> {
    let mut positions = Vec::new();
    // The rings twice: the side's, then the caps' own, so that no normal is shared at the rims.
    for _ in 0..2 {
        for (r, y) in radii.iter().zip([half_height, -half_height]) {
            for k in 0..RING {
                let a = std::f32::consts::TAU * f32::from(k) / f32::from(RING);
                positions.push((c + Vec3::new(r * a.cos(), y, r * a.sin())).to_array());
            }
        }
    }
    positions.push((c + Vec3::Y * half_height).to_array());
    positions.push((c - Vec3::Y * half_height).to_array());
    let (cap, top, bottom) = (2 * RING, 4 * RING, 4 * RING + 1);
    let mut corners = Vec::new();
    for k in 0..RING {
        let next = (k + 1) % RING;
        corners.extend([k, next, RING + k, next, RING + next, RING + k]);
        corners.extend([top, cap + next, cap + k]);
        corners.extend([bottom, cap + RING + k, cap + RING + next]);
    }
    mesh_of(positions, corners)
}

/// The hexahedron of a hull's corners, the first four one face and the last four the other, each
/// corner moved `margin` outward along every axis, so that it fills the hull's box.
pub(super) fn hull(c: Vec3, corners: &[[f32; 3]; 8], margin: f32) -> Option<MeshUpload> {
    let points = corners.map(Vec3::from);
    let face = |f: &[Vec3]| f.iter().sum::<Vec3>() / 4.0;
    let (first, second) = (face(&points[..4]), face(&points[4..]));
    let axis = (first - second).try_normalize().unwrap_or(Vec3::Y);
    let (u, w) = axis.any_orthonormal_pair();
    // Each face's corners in turn about the axis, so that a side joins corner i of each.
    let around = |f: &[Vec3], mid: Vec3| {
        let mut f = f.to_vec();
        let angle = |p: &Vec3| (*p - mid).dot(w).atan2((*p - mid).dot(u));
        f.sort_by(|a, b| angle(a).total_cmp(&angle(b)));
        f
    };
    let middle = (first + second) / 2.0;
    let positions: Vec<[f32; 3]> = (around(&points[..4], first).into_iter())
        .chain(around(&points[4..], second))
        .map(|p| (c + p + (p - middle).signum() * margin).to_array())
        .collect();
    let mut corners = vec![0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6];
    for i in 0..4u16 {
        let j = (i + 1) % 4;
        corners.extend([i, 4 + i, j, j, 4 + i, 4 + j]);
    }
    // Each triangle its own corners, so that every face is flat.
    let flat = (corners.iter())
        .map(|&i| positions[usize::from(i)])
        .collect();
    mesh_of(flat, (0..corners.len() as u16).collect())
}
