//! A GTA VI human ped posed by a neutral standing idle clip from the build: bone skinning
//! matrices (`world * inverse_bind`) by 32-bit bone name hash, fed into each skinned meshlet
//! surface's `Filled::Bones` buffer and applied to strand hair.

use std::collections::HashMap;
use std::fs::File;
use std::path::Path;
use std::sync::{Arc, Mutex};

use glam::{Mat4, Vec3};
use or_io::container::rpf::{read_rpf9_body, Gta6Mount, GtaViKeys, Rpf9Sections, RPF9_SLOT};
use or_io::gta6::anim;
use or_io::gta6::hash::{name_hash32, name_hash64};
use or_io::gta6::headerless::{self, Drawable, Model, Palette, Skeleton};

const FACIAL_ROOT: u32 = name_hash32(b"FACIAL_C_FacialRoot");
const SKEL_HEAD: u32 = name_hash32(b"SKEL_Head");
const SKEL_ROOT: u32 = name_hash32(b"SKEL_ROOT");
const SKEL_PELVIS: u32 = name_hash32(b"SKEL_Pelvis");
const SKEL_L_FOOT: u32 = name_hash32(b"SKEL_L_Foot");
const SKEL_R_FOOT: u32 = name_hash32(b"SKEL_R_Foot");
const SKEL_L_TOE0: u32 = name_hash32(b"SKEL_L_Toe0");
const SKEL_R_TOE0: u32 = name_hash32(b"SKEL_R_Toe0");
const SKEL_L_HAND: u32 = name_hash32(b"SKEL_L_Hand");
const SKEL_R_HAND: u32 = name_hash32(b"SKEL_R_Hand");

/// Canonical male and female skeletons in `packs.rpf`.
const MALE_SKEL: (&str, &str) = ("packs/base/models/metaped_fragments", "ambient_malebody");
const FEMALE_SKEL: (&str, &str) = ("packs/base/models/metaped_fragments", "ambient_femalebody");

/// Relaxed neutral standing idle clip dictionaries in `anim.rpf` (zero section-10 approximations).
const MALE_IDLE: (&str, &str) = (
    "anim/ingame/gameplay/locomotion/clip_male_character",
    "gameplay@locomotion@male_character@dylan@normal@standing@idle@stance_neutral",
);
const FEMALE_IDLE: (&str, &str) = (
    "anim/ingame/gameplay/locomotion/clip_female_character",
    "gameplay@locomotion@female_character@lucia@relaxed@standing@idle@stance_neutral@idle_base",
);

/// Posed skinning matrices (`world * inverse_bind`) for a human ped skeleton.
#[derive(Debug, Clone)]
pub(crate) struct PedPose {
    pub skin_by_hash: HashMap<u32, Mat4>,
    pub head: Mat4,
    pub root: Mat4,
}

/// The male and female neutral standing poses loaded from a GTA VI build.
#[derive(Debug, Clone, Default)]
pub(crate) struct HumanPoses {
    pub male: Option<Arc<PedPose>>,
    pub female: Option<Arc<PedPose>>,
}

static ACTIVE: Mutex<Option<Arc<PedPose>>> = Mutex::new(None);

/// Set the active ped pose applied to skinned GTA VI meshlet surfaces, or `None` for bind pose.
pub(crate) fn set_active(pose: Option<Arc<PedPose>>) {
    *ACTIVE.lock().unwrap_or_else(|p| p.into_inner()) = pose;
}

/// The active ped pose, where a kit photo run posed one.
pub(crate) fn active() -> Option<Arc<PedPose>> {
    ACTIVE.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// Load the canonical male and female standing neutral idle poses from `root`.
pub(crate) fn load_human_poses(root: &Path) -> HumanPoses {
    let Ok(keys) = crate::state::rpf9_scan::rpf9_table::keys() else {
        tracing::warn!("could not load GTA VI keys to build human standing poses");
        return HumanPoses::default();
    };
    let male = load_one(root, &keys, MALE_SKEL, MALE_IDLE)
        .map_err(|e| tracing::warn!("male standing pose unavailable: {e}"))
        .ok()
        .map(Arc::new);
    let female = load_one(root, &keys, FEMALE_SKEL, FEMALE_IDLE)
        .map_err(|e| tracing::warn!("female standing pose unavailable: {e}"))
        .ok()
        .map(Arc::new);
    HumanPoses { male, female }
}

/// Read an entry's inflated sections at `archive_path -> inner_archive -> entry_name`.
fn read_nested_sections(
    archive_path: &Path,
    keys: &GtaViKeys,
    inner_archive: &str,
    entry_name: &str,
) -> Result<Rpf9Sections, String> {
    let mut file =
        File::open(archive_path).map_err(|e| format!("open {}: {e}", archive_path.display()))?;
    let mount = Gta6Mount::open_root(&mut file, keys)
        .map_err(|e| format!("mount {}: {e}", archive_path.display()))?;
    let inner_hash = name_hash64(inner_archive.as_bytes());
    let inner_entry = mount
        .archive
        .entries
        .iter()
        .find(|e| e.name64 == inner_hash)
        .ok_or_else(|| format!("nested archive {inner_archive} not found"))?;
    let child = mount
        .open_nested(&mut file, inner_entry, keys)
        .map_err(|e| format!("open nested {inner_archive}: {e}"))?;
    let target_hash = name_hash64(entry_name.as_bytes());
    let entry = child
        .archive
        .entries
        .iter()
        .find(|e| e.name64 == target_hash)
        .ok_or_else(|| format!("entry {entry_name} not found in {inner_archive}"))?;
    let start = child
        .absolute_start(entry)
        .ok_or_else(|| format!("entry {entry_name} has no absolute offset"))?;
    let (find, bytes) = read_rpf9_body(&file, start + RPF9_SLOT, 64 << 20)
        .map_err(|e| format!("read {entry_name}: {e}"))?;
    Rpf9Sections::of(&find, &bytes).ok_or_else(|| format!("{entry_name} is no resource"))
}

fn load_one(
    root: &Path,
    keys: &GtaViKeys,
    (skel_arch, skel_name): (&str, &str),
    (clip_arch, clip_name): (&str, &str),
) -> Result<PedPose, String> {
    let skel_sections = read_nested_sections(&root.join("packs.rpf"), keys, skel_arch, skel_name)?;
    let raw_skel = headerless::read_skeleton(&skel_sections.virtual_section, true)
        .map_err(|e| format!("read skeleton {skel_name}: {e}"))?
        .ok_or_else(|| format!("{skel_name} holds no skeleton"))?;
    let clip_sections = read_nested_sections(&root.join("anim.rpf"), keys, clip_arch, clip_name)?;
    let anim_res = anim::read(&clip_sections.virtual_section)
        .map_err(|e| format!("read clip {clip_name}: {e}"))?;
    let set = anim_res
        .sets
        .first()
        .ok_or_else(|| format!("{clip_name} has no animation set"))?;
    let anim_skel = or_anim::gta6::skeleton(&raw_skel);
    let bindings: Vec<_> = set
        .animations
        .iter()
        .map(|a| or_anim::gta6::Binding::build(&raw_skel, a))
        .collect();
    let layers: Vec<_> = bindings
        .iter()
        .zip(&set.animations)
        .map(|(b, a)| (b, a, 0.0f32, 0.0f32))
        .collect();
    let mut pose = or_anim::gta6::pose_layers(&anim_skel, &layers)
        .map_err(|e| format!("pose {clip_name}: {e}"))?;
    // Keep the figure centred in place (no root-motion offset).
    pose.root_motion = or_anim::BoneTransform::IDENTITY;
    let (_world, mut skin) = or_anim::gta6::posed_matrices(&pose, &anim_skel);
    // Strip the clip's global root yaw and XY offset so every posed ped stands centred and faces
    // the exact bind-pose front direction (-Y), matching unposed parts and keeping male/female
    // facing straight at the camera identically.
    if let Some(root_idx) = raw_skel
        .bones
        .iter()
        .position(|b| b.hash == SKEL_ROOT)
        .or_else(|| raw_skel.bones.iter().position(|b| b.hash == SKEL_PELVIS))
    {
        let m = skin[root_idx];
        let x_dir = m.x_axis.truncate();
        let yaw = x_dir.y.atan2(x_dir.x);
        let rot = Mat4::from_rotation_z(-yaw);
        let tr = (rot * m).w_axis.truncate();
        let align = Mat4::from_translation(Vec3::new(-tr.x, -tr.y, 0.0)) * rot;
        for s in &mut skin {
            *s = align * *s;
        }
    }
    let mut skin_by_hash = HashMap::with_capacity(raw_skel.bones.len());
    for (bone, matrix) in raw_skel.bones.iter().zip(skin) {
        skin_by_hash.entry(bone.hash).or_insert(matrix);
    }
    let head = skin_by_hash
        .get(&SKEL_HEAD)
        .copied()
        .unwrap_or(Mat4::IDENTITY);
    let root = skin_by_hash
        .get(&SKEL_PELVIS)
        .or_else(|| skin_by_hash.get(&SKEL_ROOT))
        .copied()
        .unwrap_or(Mat4::IDENTITY);
    tracing::info!(
        skeleton = skel_name,
        clip = clip_name,
        bones = skin_by_hash.len(),
        animations = set.animations.len(),
        "loaded GTA VI human standing pose"
    );
    Ok(PedPose {
        skin_by_hash,
        head,
        root,
    })
}

/// Whether `name` names a head-attached ped part whose unmapped facial/rig bones ride on `SKEL_Head`.
fn is_head_attached(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("head_")
        || lower.contains("_head_")
        || lower.starts_with("teeth")
        || lower.starts_with("eyecaps")
        || lower.starts_with("lashes")
        || lower.starts_with("brows")
        || lower.starts_with("hair")
        || lower.starts_with("beard")
        || lower.starts_with("hat")
        || lower.starts_with("specs")
        || lower.starts_with("earring")
        || lower.starts_with("piercing")
}

/// Map a garment/shoe helper bone name (in an extra/own skeleton that has no body parent) to the
/// canonical ped skeleton bone hash it rides on.
fn helper_bone_target(name: &str) -> Option<u32> {
    let is_left = name.contains("_L_") || name.starts_with("L_");
    let is_right = name.contains("_R_") || name.starts_with("R_");
    if name.contains("Toe") || name.contains("HiToe") || name.contains("MidToe") {
        if is_left {
            return Some(SKEL_L_TOE0);
        }
        if is_right {
            return Some(SKEL_R_TOE0);
        }
    }
    if name.contains("Foot")
        || name.contains("Shoelace")
        || name.contains("FlipFlop")
        || name.contains("Flipper")
    {
        if is_left {
            return Some(SKEL_L_FOOT);
        }
        if is_right {
            return Some(SKEL_R_FOOT);
        }
    }
    if name.contains("Wrist") || name.contains("Hand") {
        if is_left {
            return Some(SKEL_L_HAND);
        }
        if is_right {
            return Some(SKEL_R_HAND);
        }
    }
    None
}

impl PedPose {
    /// Skinning matrix for a single bone `hash`, falling back through `extra` skeletons (parent
    /// chain, facial root, or named helper bone) or to `SKEL_Head` / `SKEL_Pelvis`.
    pub(crate) fn matrix_for(&self, hash: u32, extra: &[Skeleton], head_attached: bool) -> Mat4 {
        if hash == 0 {
            return self.root;
        }
        if let Some(&m) = self.skin_by_hash.get(&hash) {
            return m;
        }
        if head_attached {
            return self.head;
        }
        for skel in extra {
            if let Some(start) = skel.bones.iter().position(|b| b.hash == hash) {
                let mut at = start;
                for _ in 0..skel.bones.len() {
                    let bone = &skel.bones[at];
                    if let Some(&m) = self.skin_by_hash.get(&bone.hash) {
                        return m;
                    }
                    if let Some(target) = helper_bone_target(&bone.name) {
                        if let Some(&m) = self.skin_by_hash.get(&target) {
                            return m;
                        }
                    }
                    match bone.parent {
                        Some(parent) => at = usize::from(parent),
                        None => break,
                    }
                }
                if skel.bones.first().is_some_and(|b| b.hash == FACIAL_ROOT) {
                    return self.head;
                }
            }
        }
        self.root
    }

    /// Row-major 3×4 bone matrices (`48 * matrices` bytes) for `model`'s palette on `drawable`.
    pub(crate) fn palette_bytes(
        &self,
        drawable: &Drawable,
        model: &Model,
        matrices: usize,
    ) -> Vec<u8> {
        let head_attached = is_head_attached(&drawable.name);
        let rest = [1f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let mut out = Vec::with_capacity(matrices * 48);
        let push_mat = |out: &mut Vec<u8>, m: Mat4| {
            let rows = m.transpose().to_cols_array();
            for f in &rows[..12] {
                out.extend_from_slice(&f.to_le_bytes());
            }
        };
        match &model.palette {
            Ok(Palette::Hashes(hashes)) => {
                for slot in 0..matrices {
                    if let Some(&hash) = hashes.get(slot) {
                        let m = self.matrix_for(hash, &drawable.extra_skeletons, head_attached);
                        push_mat(&mut out, m);
                    } else {
                        for f in &rest {
                            out.extend_from_slice(&f.to_le_bytes());
                        }
                    }
                }
            }
            Ok(Palette::Own) | Err(_) => {
                let fallback = if head_attached {
                    self.head
                } else {
                    Mat4::IDENTITY
                };
                for _ in 0..matrices {
                    push_mat(&mut out, fallback);
                }
            }
        }
        out
    }

    /// Transform a bind-pose point (e.g. a hair strand point) by up to 8 bone influences.
    pub(crate) fn skin_point(
        &self,
        bone_hashes: &[u32],
        bones: [u8; 8],
        weights: [u8; 8],
        point: Vec3,
    ) -> Vec3 {
        let mut accum = Vec3::ZERO;
        let mut total = 0.0f32;
        for (idx, w) in bones.into_iter().zip(weights) {
            if w == 0 {
                continue;
            }
            let wf = f32::from(w) / 255.0;
            let m = bone_hashes
                .get(usize::from(idx))
                .map(|&h| self.matrix_for(h, &[], true))
                .unwrap_or(self.head);
            accum += m.transform_point3(point) * wf;
            total += wf;
        }
        if total > 1e-6 {
            accum / total
        } else {
            self.head.transform_point3(point)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_bytes_writes_row_major_3x4_skin_matrices_and_falls_back_to_head_for_head_parts() {
        let shift_arm = Mat4::from_translation(Vec3::new(0.1, -0.2, 0.3));
        let shift_head = Mat4::from_translation(Vec3::new(0.0, 0.05, -0.02));
        let arm_hash = name_hash32(b"SKEL_L_UpperArm");
        let face_hash = name_hash32(b"FACIAL_L_Cheek");
        let pose = PedPose {
            skin_by_hash: HashMap::from([(arm_hash, shift_arm), (SKEL_HEAD, shift_head)]),
            head: shift_head,
            root: Mat4::IDENTITY,
        };
        let drawable = Drawable {
            name: "head_mr1_base_000_m_full".into(),
            box_min: [0.0; 3],
            box_max: [0.0; 3],
            shaders: Vec::new(),
            levels: [None, None, None, None],
            lod_distances: [0.0; 4],
            bound: None,
            embedded: None,
            extra_skeletons: Vec::new(),
        };
        let model = Model {
            geometries: Vec::new(),
            palette: Ok(Palette::Hashes(vec![arm_hash, face_hash])),
            matrix_index: 0,
        };
        let bytes = pose.palette_bytes(&drawable, &model, 4);
        assert_eq!(bytes.len(), 4 * 48);
        let float_at = |slot: usize, idx: usize| {
            let off = slot * 48 + idx * 4;
            f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
        };
        // Row-major 3x4 puts translation in columns 3, 7, 11.
        assert!((float_at(0, 3) - 0.1).abs() < 1e-6);
        assert!((float_at(0, 7) + 0.2).abs() < 1e-6);
        assert!((float_at(0, 11) - 0.3).abs() < 1e-6);
        // Unmapped facial bone on head_ drawable inherits SKEL_Head.
        assert!((float_at(1, 7) - 0.05).abs() < 1e-6);
        assert!((float_at(1, 11) + 0.02).abs() < 1e-6);
        // Past palette is identity.
        assert_eq!(float_at(2, 0), 1.0);
        assert_eq!(float_at(2, 3), 0.0);
    }
}
