//! Placement, skinning pose, and budget-merged buffer packing for GTA VI meshlet surfaces.

use std::collections::BTreeMap;

use or_gta6_shaders::rdna_bind::shading::Feed as Filled;
use or_gta6_shaders::shading_pass::Gta6ShadingPass;
use or_io::gta6::headerless::{Drawable, Model};
use or_renderer::game_shaders::meshlets::{Feed, MeshletSurface};

use super::{bytes_of, headed, MATRICES};

/// Have `surface`, drawn by `pass`, stand where `placement` puts it, a row-major 3x4 matrix: its
/// object's matrix and each bone's at rest are that one. A surface in place is left as it is.
pub(super) fn stand(pass: &Gta6ShadingPass, surface: &mut MeshletSurface, placement: [f32; 12]) {
    if placement == crate::render::gta6_instances::IN_PLACE[0] {
        return;
    }
    let mut rows = [0f32; 16];
    rows[..12].copy_from_slice(&placement);
    rows[15] = 1.0;
    let whole = glam::Mat4::from_cols_array(&rows)
        .transpose()
        .to_cols_array();
    let bytes = |floats: &[f32]| -> Vec<u8> {
        let each: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
        each.repeat(MATRICES)
    };
    // A stage that reads the object's matrix is placed by it alone: its bones stay at rest under it.
    let feeds = || pass.mesh.feeds.iter().chain(&pass.pixel.feeds);
    // A stage that places its instances by their records is placed by those alone.
    if feeds().any(|fed| fed.feed == Filled::InstanceRecords) {
        return;
    }
    let by_object = feeds().any(|fed| fed.feed == Filled::Placement);
    for fed in feeds() {
        let stood = match fed.feed {
            Filled::Placement => bytes(&whole),
            Filled::Bones if !by_object => bytes(&placement),
            _ => continue,
        };
        let stood = Feed::Bytes(headed(fed.header, &stood));
        surface.feeds.insert((fed.group, fed.binding), stood);
    }
}

/// The typed `u32` bone-index remap table a skinned ped mesh stage indexes by vertex bone index
/// when its draw-word remap offset is zero (`cb4_[7].y != 0xFFFF_FFFF`). Leaving it empty causes
/// bounds-checked storage loads to return 0 and collapse every vertex onto bone 0.
const BONE_REMAP: u32 = 0x0D29_BC56;

/// Apply `pose`'s per-palette bone skinning matrices to every `Filled::Bones` binding of `surface`,
/// and bind an identity remap table (`0..matrices`) to `BONE_REMAP` so vertex bone indices reach
/// their palette slots directly.
pub(super) fn pose_surface(
    pass: &Gta6ShadingPass,
    surface: &mut MeshletSurface,
    drawable: &Drawable,
    model: &Model,
    pose: &crate::render::gta6_ped_pose::PedPose,
) {
    let feeds = || pass.mesh.feeds.iter().chain(&pass.pixel.feeds);
    if !feeds().any(|fed| fed.feed == Filled::Bones) {
        return;
    }
    let matrices = match &model.palette {
        Ok(or_io::gta6::headerless::Palette::Hashes(hashes)) => MATRICES.max(hashes.len()),
        _ => MATRICES,
    };
    let bone_bytes = pose.palette_bytes(drawable, model, matrices);
    let remap_words: Vec<u32> = (0..matrices as u32).collect();
    let remap_bytes = bytes_of(&remap_words);
    for fed in feeds() {
        match fed.feed {
            Filled::Bones => {
                let filled = Feed::Bytes(headed(fed.header, &bone_bytes));
                surface.feeds.insert((fed.group, fed.binding), filled);
            }
            Filled::Zero(Some(BONE_REMAP)) => {
                let filled = Feed::Bytes(headed(fed.header, &remap_bytes));
                surface.feeds.insert((fed.group, fed.binding), filled);
            }
            _ => {}
        }
    }
}

/// Pack the part feeds of each stage buffer merged to fit a device budget into one buffer at
/// `merged.at`, matching `or_gta6_shaders::rdna_bind::budget::within`.
pub(super) fn merge_feeds(
    merged: &[or_gta6_shaders::rdna_bind::budget::Merged],
    feeds: &mut BTreeMap<(u32, u32), Feed>,
) {
    for group in merged {
        let mut parts: Vec<Option<Feed>> = group
            .parts
            .iter()
            .map(|part| feeds.remove(&part.was))
            .collect();
        let combined = match group.listed {
            None => {
                let total = group
                    .parts
                    .iter()
                    .map(|p| (p.offset + p.bytes) as usize)
                    .max()
                    .unwrap_or(0);
                let mut whole = vec![0u8; total];
                let mut view_proj: Option<Option<usize>> = None;
                for (part, feed) in group.parts.iter().zip(parts.drain(..)) {
                    let raw = match feed {
                        Some(Feed::Bytes(bytes)) => bytes,
                        Some(Feed::View {
                            bytes,
                            view_proj: at,
                        }) => {
                            let shifted = at.map(|offset| part.offset as usize + offset);
                            view_proj = Some(view_proj.flatten().or(shifted));
                            bytes
                        }
                        _ => continue,
                    };
                    let start = part.offset as usize;
                    let copy = raw.len().min(part.bytes as usize);
                    whole[start..start + copy].copy_from_slice(&raw[..copy]);
                }
                match view_proj {
                    Some(view_proj) => Feed::View {
                        bytes: whole,
                        view_proj,
                    },
                    None => Feed::Bytes(whole),
                }
            }
            Some(element) => {
                let stride = (element as usize).max(4);
                let mut chunks: Vec<Vec<u8>> = Vec::with_capacity(parts.len());
                for feed in parts.drain(..) {
                    let mut raw = match feed {
                        Some(Feed::Bytes(bytes) | Feed::View { bytes, .. }) => bytes,
                        _ => Vec::new(),
                    };
                    let padded = raw.len().max(stride).next_multiple_of(stride);
                    raw.resize(padded, 0);
                    chunks.push(raw);
                }
                let header_elems = chunks.len() + 1;
                let total_bytes: usize =
                    header_elems * stride + chunks.iter().map(Vec::len).sum::<usize>();
                let mut whole = vec![0u8; total_bytes];
                let mut next = header_elems as u32;
                for (slot, chunk) in chunks.iter().enumerate() {
                    let at = slot * stride;
                    whole[at..at + 4].copy_from_slice(&next.to_le_bytes());
                    next += (chunk.len() / stride) as u32;
                }
                let end_at = chunks.len() * stride;
                whole[end_at..end_at + 4].copy_from_slice(&next.to_le_bytes());
                let mut cursor = header_elems * stride;
                for chunk in chunks {
                    whole[cursor..cursor + chunk.len()].copy_from_slice(&chunk);
                    cursor += chunk.len();
                }
                Feed::Bytes(whole)
            }
        };
        feeds.insert(group.at, combined);
    }
}
