//! GTA VI strand hair (scalp hair, beards, eyebrows, eyelashes) as ribbons: guide strands are
//! skinned to the active `PedPose`, interpolated across their root triangles into dense tapered
//! ribbons, and uploaded to `MeshletScene` so the game's deferred lighting pipeline shades them
//! alongside the ped's meshlet surfaces.

use glam::Vec3;
use or_io::gta6::headerless::ClothMesh;

use super::ped_pose::PedPose;
use crate::game_shaders::meshlets::HairVertex;

const CAT_BEARD: u32 = 0x44D2_709F;
const CAT_BROWS: u32 = 0x7C50_AD43;
const CAT_LASHES: u32 = 0x83A6_64E7;

/// Fallback natural dark-brown sRGB gradient when no colour tag matches `hair_color_database`.
pub const DEFAULT_GRADIENT: [[f32; 3]; 4] = [
    [0.10, 0.07, 0.05],
    [0.14, 0.10, 0.07],
    [0.18, 0.13, 0.09],
    [0.21, 0.15, 0.11],
];

/// Maximum interpolated child strands generated across all hair parts of one ped.
const MAX_CHILD_STRANDS: usize = 36_000;

/// The ribbons of `parts`, each a hair mesh with its kit's category and its gradient, skinned to
/// `pose`: the child-strand budget is shared among them by their root triangles.
pub fn ribbons(
    parts: &[(u32, [[f32; 3]; 4], ClothMesh)],
    pose: Option<&PedPose>,
) -> Vec<HairVertex> {
    // Distribute our child-strand budget across all hair meshes proportionally to root area.
    let total_tris: usize = parts.iter().map(|(_, _, m)| m.triangles.len().max(1)).sum();
    let mut vertices = Vec::new();
    let mut strand_seed = 1u32;
    for (category, gradient, mesh) in parts {
        let share = ((MAX_CHILD_STRANDS * mesh.triangles.len().max(1)) / total_tris.max(1))
            .max(usize::from(mesh.vertex_count));
        emit_cloth_mesh(
            mesh,
            *category,
            *gradient,
            pose,
            share,
            &mut strand_seed,
            &mut vertices,
        );
    }
    vertices
}

fn srgb_to_linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn eval_gradient(gradient: &[[f32; 3]; 4], t: f32, shade_mul: f32) -> [f32; 3] {
    let scaled = t.clamp(0.0, 1.0) * 3.0;
    let idx = (scaled.floor() as usize).min(2);
    let frac = scaled - idx as f32;
    let a = gradient[idx];
    let b = gradient[idx + 1];
    [
        srgb_to_linear(a[0] + (b[0] - a[0]) * frac) * shade_mul,
        srgb_to_linear(a[1] + (b[1] - a[1]) * frac) * shade_mul,
        srgb_to_linear(a[2] + (b[2] - a[2]) * frac) * shade_mul,
    ]
}

fn width_for_category(category: u32) -> (f32, f32) {
    match category {
        CAT_LASHES => (0.00045, 0.00012),
        CAT_BROWS => (0.00075, 0.00020),
        CAT_BEARD => (0.00105, 0.00028),
        _ => (0.00155, 0.00042),
    }
}

fn emit_cloth_mesh(
    mesh: &ClothMesh,
    category: u32,
    gradient: [[f32; 3]; 4],
    pose: Option<&PedPose>,
    max_strands: usize,
    seed: &mut u32,
    out: &mut Vec<HairVertex>,
) {
    let n_guides = usize::from(mesh.vertex_count);
    let k = mesh.points_per_strand;
    if n_guides == 0 || k < 2 || mesh.points.len() < n_guides * k {
        return;
    }

    // Skin every guide strand point once.
    let mut guides: Vec<Vec3> = Vec::with_capacity(n_guides * k);
    for s in 0..n_guides {
        let bones = mesh.bones.get(s).copied().unwrap_or([0; 8]);
        let weights = mesh.weights.get(s).copied().unwrap_or([0; 8]);
        for j in 0..k {
            let p = mesh.points[s * k + j];
            let v = Vec3::new(p[0], p[1], p[2]);
            let posed = match pose {
                Some(pose) => pose.skin_point(&mesh.bone_hashes, bones, weights, v),
                None => v,
            };
            guides.push(posed);
        }
    }

    let (root_w, tip_w) = width_for_category(category);
    let mut scratch = vec![Vec3::ZERO; k];

    if mesh.triangles.is_empty() {
        for s in 0..n_guides {
            scratch.copy_from_slice(&guides[s * k..(s + 1) * k]);
            let shade = strand_shade(seed);
            emit_strand_ribbon(&scratch, root_w, tip_w, &gradient, shade, out);
        }
        return;
    }

    // Compute root triangle areas to distribute child strands evenly over the scalp.
    let mut areas = Vec::with_capacity(mesh.triangles.len());
    let mut total_area = 0.0f32;
    for &[i0, i1, i2] in &mesh.triangles {
        let (a, b, c) = (usize::from(i0), usize::from(i1), usize::from(i2));
        if a >= n_guides || b >= n_guides || c >= n_guides {
            areas.push(0.0);
            continue;
        }
        let r0 = guides[a * k];
        let r1 = guides[b * k];
        let r2 = guides[c * k];
        let area = 0.5 * (r1 - r0).cross(r2 - r0).length();
        areas.push(area);
        total_area += area;
    }
    if total_area <= 1e-8 {
        return;
    }

    // Target density scaled by category (denser for scalp hair, lighter for lashes/brows).
    let per_cm2 = match category {
        CAT_LASHES => 45.0,
        CAT_BROWS => 55.0,
        CAT_BEARD => 38.0,
        _ => 42.0,
    };
    let desired = ((total_area * 10_000.0 * per_cm2) as usize)
        .max(mesh.triangles.len() * 2)
        .min(max_strands);

    for (tri_idx, &[i0, i1, i2]) in mesh.triangles.iter().enumerate() {
        let area = areas[tri_idx];
        if area <= 1e-10 {
            continue;
        }
        let (a, b, c) = (usize::from(i0), usize::from(i1), usize::from(i2));
        let count = (((area / total_area) * desired as f32).round() as usize).clamp(1, 24);
        let g0 = &guides[a * k..(a + 1) * k];
        let g1 = &guides[b * k..(b + 1) * k];
        let g2 = &guides[c * k..(c + 1) * k];

        for m in 0..count {
            // Quasi-random uniform barycentric sample inside the root triangle.
            let r1 = hash_f32(seed);
            let r2 = hash_f32(seed);
            let sq = r1.sqrt();
            let w0 = 1.0 - sq;
            let w1 = sq * (1.0 - r2);
            let w2 = sq * r2;

            // Subtle frizz/flyaway jitter toward the tips for organic volume.
            let jx = (hash_f32(seed) - 0.5) * 0.0022;
            let jy = (hash_f32(seed) - 0.5) * 0.0022;
            let jz = (hash_f32(seed) - 0.5) * 0.0014;
            let jitter = Vec3::new(jx, jy, jz);
            let jitter_scale = match category {
                CAT_LASHES => 0.12,
                CAT_BROWS => 0.20,
                CAT_BEARD => 0.45,
                _ => 1.0,
            };

            let inv_km1 = 1.0 / (k - 1) as f32;
            for j in 0..k {
                let t = j as f32 * inv_km1;
                scratch[j] = g0[j] * w0 + g1[j] * w1 + g2[j] * w2 + jitter * (t * jitter_scale);
            }
            let shade = strand_shade(seed);
            let w_var = 0.85 + 0.30 * hash_f32(seed);
            // Slightly boost the first sample of each triangle to ensure solid scalp coverage.
            let root_boost = if m == 0 { 1.15 } else { 1.0 };
            emit_strand_ribbon(
                &scratch,
                root_w * w_var * root_boost,
                tip_w * w_var,
                &gradient,
                shade,
                out,
            );
        }
    }
}

fn emit_strand_ribbon(
    pts: &[Vec3],
    root_w: f32,
    tip_w: f32,
    gradient: &[[f32; 3]; 4],
    shade: f32,
    out: &mut Vec<HairVertex>,
) {
    let k = pts.len();
    if k < 2 {
        return;
    }
    let inv_km1 = 1.0 / (k - 1) as f32;
    let tangent_at = |i: usize| -> Vec3 {
        let d = if i == 0 {
            pts[1] - pts[0]
        } else if i + 1 == k {
            pts[k - 1] - pts[k - 2]
        } else {
            pts[i + 1] - pts[i - 1]
        };
        d.try_normalize().unwrap_or(Vec3::NEG_Z)
    };

    for i in 0..(k - 1) {
        let t0 = i as f32 * inv_km1;
        let t1 = (i + 1) as f32 * inv_km1;
        let p0 = pts[i];
        let p1 = pts[i + 1];
        if p0.distance_squared(p1) <= 1e-10 {
            continue;
        }
        let tan0 = tangent_at(i);
        let tan1 = tangent_at(i + 1);
        let w0 = root_w + (tip_w - root_w) * t0 * t0;
        let w1 = root_w + (tip_w - root_w) * t1 * t1;
        let c0 = eval_gradient(gradient, t0, shade);
        let c1 = eval_gradient(gradient, t1, shade);

        let v0l = HairVertex {
            pos_width: [p0.x, p0.y, p0.z, -w0],
            tangent_along: [tan0.x, tan0.y, tan0.z, t0],
            color_across: [c0[0], c0[1], c0[2], -1.0],
        };
        let v0r = HairVertex {
            pos_width: [p0.x, p0.y, p0.z, w0],
            tangent_along: [tan0.x, tan0.y, tan0.z, t0],
            color_across: [c0[0], c0[1], c0[2], 1.0],
        };
        let v1l = HairVertex {
            pos_width: [p1.x, p1.y, p1.z, -w1],
            tangent_along: [tan1.x, tan1.y, tan1.z, t1],
            color_across: [c1[0], c1[1], c1[2], -1.0],
        };
        let v1r = HairVertex {
            pos_width: [p1.x, p1.y, p1.z, w1],
            tangent_along: [tan1.x, tan1.y, tan1.z, t1],
            color_across: [c1[0], c1[1], c1[2], 1.0],
        };
        out.extend_from_slice(&[v0l, v0r, v1r, v0l, v1r, v1l]);
    }
}

fn next_u32(seed: &mut u32) -> u32 {
    let mut x = *seed;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *seed = x;
    x
}

fn hash_f32(seed: &mut u32) -> f32 {
    (next_u32(seed) >> 8) as f32 / ((1u32 << 24) as f32)
}

fn strand_shade(seed: &mut u32) -> f32 {
    0.86 + 0.28 * hash_f32(seed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strand_ribbon_emits_two_triangles_per_segment_with_tapered_widths() {
        let pts = [
            Vec3::new(0.0, 0.0, 1.70),
            Vec3::new(0.0, 0.02, 1.65),
            Vec3::new(0.0, 0.04, 1.58),
        ];
        let mut out = Vec::new();
        emit_strand_ribbon(&pts, 0.002, 0.0005, &DEFAULT_GRADIENT, 1.0, &mut out);
        assert_eq!(out.len(), 12);
        assert!((out[0].pos_width[3] - (-0.002)).abs() < 1e-6);
        assert!((out[1].pos_width[3] - 0.002).abs() < 1e-6);
        assert!((out[8].pos_width[3] - 0.0005).abs() < 1e-6);
        assert_eq!(out[0].color_across[3], -1.0);
        assert_eq!(out[1].color_across[3], 1.0);
    }
}
