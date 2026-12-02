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
const SKEL_NECK0: u32 = name_hash32(b"SKEL_Neck0");
const SKEL_SPINE0: u32 = name_hash32(b"SKEL_Spine0");
const SKEL_SPINE1: u32 = name_hash32(b"SKEL_Spine1");
const SKEL_SPINE2: u32 = name_hash32(b"SKEL_Spine2");
const SKEL_SPINE3: u32 = name_hash32(b"SKEL_Spine3");
const SKEL_SPINE4: u32 = name_hash32(b"SKEL_Spine4");
const SKEL_SPINE5: u32 = name_hash32(b"SKEL_Spine5");
const SKEL_ROOT: u32 = name_hash32(b"SKEL_ROOT");
const SKEL_PELVIS: u32 = name_hash32(b"SKEL_Pelvis");
const SKEL_L_CLAVICLE: u32 = name_hash32(b"SKEL_L_Clavicle");
const SKEL_R_CLAVICLE: u32 = name_hash32(b"SKEL_R_Clavicle");
const SKEL_L_UPPERARM: u32 = name_hash32(b"SKEL_L_UpperArm");
const SKEL_R_UPPERARM: u32 = name_hash32(b"SKEL_R_UpperArm");
const SKEL_L_FOREARM: u32 = name_hash32(b"SKEL_L_Forearm");
const SKEL_R_FOREARM: u32 = name_hash32(b"SKEL_R_Forearm");
const SKEL_L_HAND: u32 = name_hash32(b"SKEL_L_Hand");
const SKEL_R_HAND: u32 = name_hash32(b"SKEL_R_Hand");
const SKEL_L_THIGH: u32 = name_hash32(b"SKEL_L_Thigh");
const SKEL_R_THIGH: u32 = name_hash32(b"SKEL_R_Thigh");
const SKEL_L_CALF: u32 = name_hash32(b"SKEL_L_Calf");
const SKEL_R_CALF: u32 = name_hash32(b"SKEL_R_Calf");
const SKEL_L_FOOT: u32 = name_hash32(b"SKEL_L_Foot");
const SKEL_R_FOOT: u32 = name_hash32(b"SKEL_R_Foot");
const SKEL_L_TOE0: u32 = name_hash32(b"SKEL_L_Toe0");
const SKEL_R_TOE0: u32 = name_hash32(b"SKEL_R_Toe0");

/// Canonical body anchor bones used for 3D bind-pose fallback on garment-local helper skeletons.
const BODY_ANCHORS: &[u32] = &[
    SKEL_PELVIS,
    SKEL_SPINE0,
    SKEL_SPINE1,
    SKEL_SPINE2,
    SKEL_SPINE3,
    SKEL_SPINE4,
    SKEL_SPINE5,
    SKEL_NECK0,
    SKEL_HEAD,
    SKEL_L_CLAVICLE,
    SKEL_R_CLAVICLE,
    SKEL_L_UPPERARM,
    SKEL_R_UPPERARM,
    SKEL_L_FOREARM,
    SKEL_R_FOREARM,
    SKEL_L_HAND,
    SKEL_R_HAND,
    SKEL_L_THIGH,
    SKEL_R_THIGH,
    SKEL_L_CALF,
    SKEL_R_CALF,
    SKEL_L_FOOT,
    SKEL_R_FOOT,
];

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

/// Posed world positions and bone-hash subtrees for the left and right feet, used to apply a
/// high-heel ankle plantarflexion + flat toe counter-rotation on bare feet while keeping `_hh_`
/// shoe drawables (already authored in arched heel bind pose) planted on the ground.
#[derive(Debug, Clone)]
struct FootRig {
    l_foot_pos: Vec3,
    l_toe_pos: Vec3,
    r_foot_pos: Vec3,
    r_toe_pos: Vec3,
    l_foot_bones: Vec<u32>,
    l_toe_bones: Vec<u32>,
    r_foot_bones: Vec<u32>,
    r_toe_bones: Vec<u32>,
}

/// A canonical body bone's bind-pose world position and skinning matrix, used as a spatial
/// fallback for garment-local helper bones whose names do not identify a body limb directly.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BoneAnchor {
    pub side: i8, // -1 = left, 0 = centre, 1 = right
    pub bind_pos: Vec3,
    pub skin: Mat4,
}

/// Posed skinning matrices (`world * inverse_bind`) for a human ped skeleton.
#[derive(Debug, Clone)]
pub(crate) struct PedPose {
    pub skin_by_hash: HashMap<u32, Mat4>,
    pub anchors: Vec<BoneAnchor>,
    pub head: Mat4,
    pub root: Mat4,
    foot_rig: Option<FootRig>,
    /// Un-arched foot/toe skinning matrices kept for `_hh_` high-heel shoe drawables themselves.
    unpitched_foot_by_hash: HashMap<u32, Mat4>,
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
    apply_upper_arm_roll_bones(&raw_skel, &mut pose);
    let (mut world, mut skin) = or_anim::gta6::posed_matrices(&pose, &anim_skel);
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
        for w in &mut world {
            *w = align * *w;
        }
    }
    apply_deltoid_swing(&raw_skel, &world, &mut skin);
    let foot_rig = build_foot_rig(&raw_skel, &world);
    let mut skin_by_hash = HashMap::with_capacity(raw_skel.bones.len());
    let mut anchors = Vec::new();
    for (bone, matrix) in raw_skel.bones.iter().zip(skin) {
        skin_by_hash.entry(bone.hash).or_insert(matrix);
        if BODY_ANCHORS.contains(&bone.hash) {
            if let Some(bind_pos) = bone_bind_world_pos(bone) {
                let side = bone_side(&bone.name);
                anchors.push(BoneAnchor {
                    side,
                    bind_pos,
                    skin: matrix,
                });
            }
        }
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
        anchors = anchors.len(),
        animations = set.animations.len(),
        "loaded GTA VI human standing pose"
    );
    Ok(PedPose {
        skin_by_hash,
        anchors,
        head,
        root,
        foot_rig,
        unpitched_foot_by_hash: HashMap::new(),
    })
}

/// Distribute upper-arm axial twist across the three proximal-to-distal shoulder roll bones
/// (`RB_*_Shoulder01/02/03`), matching the engine's roll-bone expression behaviour so the shoulder
/// cap (`RB_*_Shoulder01`) does not inherit full humerus roll while `SKEL_*_Forearm` keeps it.
fn apply_upper_arm_roll_bones(skel: &Skeleton, pose: &mut or_anim::Pose) {
    for (ua_name, roll_bones) in [
        (
            "SKEL_L_UpperArm",
            [
                ("RB_L_Shoulder01", 1.0f32),
                ("RB_L_Shoulder02", 2.0 / 3.0),
                ("RB_L_Shoulder03", 1.0 / 3.0),
            ],
        ),
        (
            "SKEL_R_UpperArm",
            [
                ("RB_R_Shoulder01", 1.0f32),
                ("RB_R_Shoulder02", 2.0 / 3.0),
                ("RB_R_Shoulder03", 1.0 / 3.0),
            ],
        ),
    ] {
        let Some(ua_idx) = skel.bones.iter().position(|b| b.name == ua_name) else {
            continue;
        };
        let bind_q = glam::Quat::from_array(skel.bones[ua_idx].rotation).normalize();
        let posed_q = pose.locals()[ua_idx].rotation.normalize();
        let rel_q = bind_q.conjugate() * posed_q;
        // Local +X runs down the humerus toward the elbow; isolate axial twist around +X.
        let twist = glam::Quat::from_xyzw(rel_q.x, 0.0, 0.0, rel_q.w).normalize();
        let inv_twist = twist.conjugate();
        for (rb_name, cancel_frac) in roll_bones {
            let Some(rb_idx) = skel.bones.iter().position(|b| b.name == rb_name) else {
                continue;
            };
            let cancel = glam::Quat::IDENTITY.slerp(inv_twist, cancel_frac);
            let rb_bind = glam::Quat::from_array(skel.bones[rb_idx].rotation).normalize();
            let mut local = pose.locals()[rb_idx];
            local.rotation = (cancel * rb_bind).normalize();
            pose.set_local(rb_idx as u16, local);
        }
    }
}

/// Blend the deltoid helper subtrees (`BM_*_Deltoid*`, parented to `SKEL_*_Clavicle`) halfway
/// toward the untwisted upper-arm swing around the shoulder joint so bare shoulder skin tracks
/// garment cap-sleeve skinning (`RB_*_Shoulder01` + `SKEL_*_Clavicle`) without poking through.
fn apply_deltoid_swing(skel: &Skeleton, world: &[Mat4], skin: &mut [Mat4]) {
    const DELTOID_FRAC: f32 = 0.5;
    for (clav_name, rb1_name, delt_roots) in [
        (
            "SKEL_L_Clavicle",
            "RB_L_Shoulder01",
            [
                "BM_L_DeltoidMid",
                "BM_L_DeltoidFront",
                "BM_L_DeltoidBack",
                "BM_L_Deltoid",
            ],
        ),
        (
            "SKEL_R_Clavicle",
            "RB_R_Shoulder01",
            [
                "BM_R_DeltoidMid",
                "BM_R_DeltoidFront",
                "BM_R_DeltoidBack",
                "BM_R_Deltoid",
            ],
        ),
    ] {
        let (Some(clav_idx), Some(rb1_idx)) = (
            skel.bones.iter().position(|b| b.name == clav_name),
            skel.bones.iter().position(|b| b.name == rb1_name),
        ) else {
            continue;
        };
        let pivot = world[rb1_idx].w_axis.truncate();
        let delta = skin[rb1_idx] * skin[clav_idx].inverse();
        let (_, delta_rot, _) = delta.to_scale_rotation_translation();
        let half_rot = glam::Quat::IDENTITY.slerp(delta_rot.normalize(), DELTOID_FRAC);
        let swing_around_pivot = Mat4::from_translation(pivot)
            * Mat4::from_quat(half_rot)
            * Mat4::from_translation(-pivot);
        for root_name in delt_roots {
            let root_hash = name_hash32(root_name.as_bytes());
            for hash in bone_subtree_hashes(skel, root_hash, None) {
                if let Some(idx) = skel.bones.iter().position(|b| b.hash == hash) {
                    skin[idx] = swing_around_pivot * skin[idx];
                }
            }
        }
    }
}

/// Collect the bone hashes of `root_hash` and all its descendants in `skel`, stopping before
/// `exclude_hash` (so a foot subtree excludes its toe subtree).
fn bone_subtree_hashes(skel: &Skeleton, root_hash: u32, exclude_hash: Option<u32>) -> Vec<u32> {
    let Some(root_idx) = skel.bones.iter().position(|b| b.hash == root_hash) else {
        return Vec::new();
    };
    let exclude_idx = exclude_hash.and_then(|h| skel.bones.iter().position(|b| b.hash == h));
    let mut out = Vec::new();
    for (idx, bone) in skel.bones.iter().enumerate() {
        let mut at = Some(idx);
        let mut inside = false;
        let mut excluded = false;
        for _ in 0..skel.bones.len() {
            let Some(cur) = at else {
                break;
            };
            if Some(cur) == exclude_idx {
                excluded = true;
                break;
            }
            if cur == root_idx {
                inside = true;
                break;
            }
            at = skel.bones[cur].parent.map(usize::from);
        }
        if inside && !excluded {
            out.push(bone.hash);
        }
    }
    out
}

fn build_foot_rig(skel: &Skeleton, world: &[Mat4]) -> Option<FootRig> {
    let pos_of = |hash: u32| -> Option<Vec3> {
        let idx = skel.bones.iter().position(|b| b.hash == hash)?;
        Some(world.get(idx)?.w_axis.truncate())
    };
    Some(FootRig {
        l_foot_pos: pos_of(SKEL_L_FOOT)?,
        l_toe_pos: pos_of(SKEL_L_TOE0)?,
        r_foot_pos: pos_of(SKEL_R_FOOT)?,
        r_toe_pos: pos_of(SKEL_R_TOE0)?,
        l_foot_bones: bone_subtree_hashes(skel, SKEL_L_FOOT, Some(SKEL_L_TOE0)),
        l_toe_bones: bone_subtree_hashes(skel, SKEL_L_TOE0, None),
        r_foot_bones: bone_subtree_hashes(skel, SKEL_R_FOOT, Some(SKEL_R_TOE0)),
        r_toe_bones: bone_subtree_hashes(skel, SKEL_R_TOE0, None),
    })
}

fn bone_side(name: &str) -> i8 {
    if name.contains("_L_") || name.starts_with("L_") {
        -1
    } else if name.contains("_R_") || name.starts_with("R_") {
        1
    } else {
        0
    }
}

/// Bind-pose world position of a skeleton bone from its stored inverse bind matrix.
fn bone_bind_world_pos(bone: &headerless::Bone) -> Option<Vec3> {
    let [x, y, z, w] = bone.inverse_bind.map(Vec3::from);
    let inv = Mat4::from_cols(x.extend(0.0), y.extend(0.0), z.extend(0.0), w.extend(1.0));
    if inv.determinant().abs() < 1e-6 {
        return None;
    }
    Some(inv.inverse().w_axis.truncate())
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

/// Map a garment morph (`GM_*`), cloth/hood (`MH_*`/`BM_*`), or shoe helper bone name (in an
/// extra/own skeleton with no body parent) to the canonical ped skeleton bone hash it rides on.
fn helper_bone_target(name: &str) -> Option<u32> {
    let side = bone_side(name);
    let is_left = side < 0;
    let is_right = side > 0;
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
        || name.contains("Heel")
    {
        if is_left {
            return Some(SKEL_L_FOOT);
        }
        if is_right {
            return Some(SKEL_R_FOOT);
        }
    }
    if name.contains("Wrist")
        || name.contains("Hand")
        || name.contains("Thumb")
        || name.contains("Finger")
    {
        if is_left {
            return Some(SKEL_L_HAND);
        }
        if is_right {
            return Some(SKEL_R_HAND);
        }
    }
    if name.contains("Forearm") || name.contains("ForeArm") || name.contains("Elbow") {
        if is_left {
            return Some(SKEL_L_FOREARM);
        }
        if is_right {
            return Some(SKEL_R_FOREARM);
        }
    }
    if name.contains("UpperArm")
        || name.contains("ArmRoll")
        || name.contains("Bicep")
        || name.contains("Tricep")
        || name.contains("Shoulder")
    {
        if is_left {
            return Some(SKEL_L_UPPERARM);
        }
        if is_right {
            return Some(SKEL_R_UPPERARM);
        }
    }
    if name.contains("Clavicle")
        || name.contains("Deltoid")
        || name.contains("Delt")
        || name.contains("Trap")
    {
        if is_left {
            return Some(SKEL_L_CLAVICLE);
        }
        if is_right {
            return Some(SKEL_R_CLAVICLE);
        }
        return Some(SKEL_SPINE5);
    }
    if name.contains("Calf")
        || name.contains("Knee")
        || name.contains("Shin")
        || name.contains("Ankle")
        || name.contains("ShoesStrap")
        || name.contains("TopLine")
    {
        if is_left {
            return Some(SKEL_L_CALF);
        }
        if is_right {
            return Some(SKEL_R_CALF);
        }
    }
    if name.contains("Thigh") {
        if is_left {
            return Some(SKEL_L_THIGH);
        }
        if is_right {
            return Some(SKEL_R_THIGH);
        }
        return Some(SKEL_PELVIS);
    }
    if name.contains("Pelvis") || name.contains("Hip") || name.contains("Butt") {
        return Some(SKEL_PELVIS);
    }
    if name.contains("Spine5") {
        return Some(SKEL_SPINE5);
    }
    if name.contains("Spine4") {
        return Some(SKEL_SPINE4);
    }
    if name.contains("Spine3")
        || name.contains("Chest")
        || name.contains("Breast")
        || name.contains("Pec")
        || name.contains("Rib")
    {
        return Some(SKEL_SPINE3);
    }
    if name.contains("Spine2") {
        return Some(SKEL_SPINE2);
    }
    if name.contains("Spine1") {
        return Some(SKEL_SPINE1);
    }
    if name.contains("Spine0") || name.contains("Waist") || name.contains("Belly") {
        return Some(SKEL_SPINE0);
    }
    if name.contains("Neck") || name.contains("Collar") || name.contains("Hood") {
        return Some(SKEL_NECK0);
    }
    None
}

/// Whether `name` names a high-heel shoe drawable (`_hh_`), which is already authored in its
/// arched stiletto bind pose and therefore keeps the un-arched foot matrices.
pub(crate) fn is_high_heel_shoe(name: &str) -> bool {
    name.to_ascii_lowercase().contains("_hh_")
}

impl PedPose {
    /// Return a copy of this pose with high-heel ankle plantarflexion (`heel_drop` metres between
    /// flat sole and heel toe-box) applied to the foot/toe subtrees so bare feet arch cleanly into
    /// `_hh_` heels while `_hh_` shoe drawables themselves retain the un-arched foot matrices.
    pub(crate) fn with_heel_drop(&self, heel_drop: f32) -> Self {
        let drop = heel_drop.clamp(0.0, 0.13);
        let Some(rig) = &self.foot_rig else {
            return self.clone();
        };
        if drop < 0.012 {
            return self.clone();
        }
        let mut out = self.clone();
        let mut apply_side =
            |foot_pos: Vec3, toe_pos: Vec3, foot_bones: &[u32], toe_bones: &[u32]| {
                let delta = toe_pos - foot_pos;
                let fwd_xy = Vec3::new(delta.x, delta.y, 0.0);
                let foot_len = fwd_xy.length();
                if foot_len < 0.04 {
                    return;
                }
                let fwd = fwd_xy / foot_len;
                // Positive rotation around Z x fwd pitches +fwd downward toward -Z.
                let axis = Vec3::Z.cross(fwd).normalize_or_zero();
                if axis.length_squared() < 0.5 {
                    return;
                }
                let theta = (drop / foot_len).clamp(0.0, 0.78).asin();
                let pitch_down = Mat4::from_translation(foot_pos)
                    * Mat4::from_axis_angle(axis, theta)
                    * Mat4::from_translation(-foot_pos);
                let toe_new = pitch_down.transform_point3(toe_pos);
                let unpitch_toe = Mat4::from_translation(toe_new)
                    * Mat4::from_axis_angle(axis, -theta)
                    * Mat4::from_translation(-toe_new)
                    * pitch_down;
                for &h in foot_bones {
                    if let Some(&orig) = self.skin_by_hash.get(&h) {
                        out.unpitched_foot_by_hash.insert(h, orig);
                        out.skin_by_hash.insert(h, pitch_down * orig);
                    }
                }
                for &h in toe_bones {
                    if let Some(&orig) = self.skin_by_hash.get(&h) {
                        out.unpitched_foot_by_hash.insert(h, orig);
                        out.skin_by_hash.insert(h, unpitch_toe * orig);
                    }
                }
            };
        apply_side(
            rig.l_foot_pos,
            rig.l_toe_pos,
            &rig.l_foot_bones,
            &rig.l_toe_bones,
        );
        apply_side(
            rig.r_foot_pos,
            rig.r_toe_pos,
            &rig.r_foot_bones,
            &rig.r_toe_bones,
        );
        out
    }

    fn nearest_anchor(&self, pos: Vec3, side: i8) -> Option<Mat4> {
        let mut best: Option<(f32, Mat4)> = None;
        for anchor in &self.anchors {
            // Keep left/right helper bones on their own side (or centre spine/pelvis).
            if side != 0 && anchor.side != 0 && anchor.side != side {
                continue;
            }
            let dist_sq = anchor.bind_pos.distance_squared(pos);
            if best.is_none_or(|(d, _)| dist_sq < d) {
                best = Some((dist_sq, anchor.skin));
            }
        }
        best.map(|(_, m)| m)
    }

    /// Skinning matrix for a single bone `hash`, falling back through `extra` skeletons (parent
    /// chain, facial root, named garment/helper bone, or nearest canonical body bone by bind
    /// position) or to `SKEL_Head` / `SKEL_Pelvis`.
    pub(crate) fn matrix_for(&self, hash: u32, extra: &[Skeleton], head_attached: bool) -> Mat4 {
        self.matrix_for_part(hash, extra, head_attached, false)
    }

    fn lookup(&self, hash: u32, keep_flat_foot: bool) -> Option<Mat4> {
        if keep_flat_foot {
            if let Some(&m) = self.unpitched_foot_by_hash.get(&hash) {
                return Some(m);
            }
        }
        self.skin_by_hash.get(&hash).copied()
    }

    fn matrix_for_part(
        &self,
        hash: u32,
        extra: &[Skeleton],
        head_attached: bool,
        keep_flat_foot: bool,
    ) -> Mat4 {
        if hash == 0 {
            return self.root;
        }
        if let Some(m) = self.lookup(hash, keep_flat_foot) {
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
                    if let Some(m) = self.lookup(bone.hash, keep_flat_foot) {
                        return m;
                    }
                    if bone.parent_hash != 0 {
                        if let Some(m) = self.lookup(bone.parent_hash, keep_flat_foot) {
                            return m;
                        }
                    }
                    if let Some(target) = helper_bone_target(&bone.name) {
                        if let Some(m) = self.lookup(target, keep_flat_foot) {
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
                let start_bone = &skel.bones[start];
                if let Some(bind_pos) = bone_bind_world_pos(start_bone) {
                    if let Some(m) = self.nearest_anchor(bind_pos, bone_side(&start_bone.name)) {
                        return m;
                    }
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
        let keep_flat_foot =
            !self.unpitched_foot_by_hash.is_empty() && is_high_heel_shoe(&drawable.name);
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
                        let m = self.matrix_for_part(
                            hash,
                            &drawable.extra_skeletons,
                            head_attached,
                            keep_flat_foot,
                        );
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
            anchors: Vec::new(),
            head: shift_head,
            root: Mat4::IDENTITY,
            foot_rig: None,
            unpitched_foot_by_hash: HashMap::new(),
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
            render_mask: 1,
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

    #[test]
    fn garment_morph_bones_in_extra_skeletons_follow_named_body_bones_and_spatial_anchors() {
        let arm_mat = Mat4::from_translation(Vec3::new(0.1, 0.2, 0.3));
        let calf_mat = Mat4::from_translation(Vec3::new(-0.1, 0.05, 0.0));
        let spine_mat = Mat4::from_translation(Vec3::new(0.0, 0.0, 0.08));
        let pose = PedPose {
            skin_by_hash: HashMap::from([
                (SKEL_L_UPPERARM, arm_mat),
                (SKEL_R_CALF, calf_mat),
                (SKEL_SPINE3, spine_mat),
            ]),
            anchors: vec![
                BoneAnchor {
                    side: -1,
                    bind_pos: Vec3::new(-0.25, 0.0, 1.35),
                    skin: arm_mat,
                },
                BoneAnchor {
                    side: 0,
                    bind_pos: Vec3::new(0.0, 0.0, 1.30),
                    skin: spine_mat,
                },
            ],
            head: Mat4::IDENTITY,
            root: Mat4::IDENTITY,
            foot_rig: None,
            unpitched_foot_by_hash: HashMap::new(),
        };
        let make_bone = |name: &str, parent_hash: u32, pos: Vec3| headerless::Bone {
            name: name.into(),
            hash: name_hash32(name.as_bytes()),
            parent: None,
            parent_hash,
            rotation: [0.0, 0.0, 0.0, 1.0],
            translation: pos.to_array(),
            scale: [1.0; 3],
            inverse_bind: [
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                (-pos).to_array(),
            ],
        };
        let skel = Skeleton {
            bones: vec![
                make_bone("GM_U01_L_UpperArm01_O", 0, Vec3::new(-0.25, 0.0, 1.35)),
                make_bone("GM_L01_R_Calf02_O", 0, Vec3::new(0.12, 0.0, 0.30)),
                make_bone("GM_U01_C_UnknownTorso", 0, Vec3::new(0.0, 0.02, 1.31)),
                // Explicit external parent hash (0x2C) takes precedence over name heuristics.
                make_bone("GM_U01_L_UpperArm_Pinned", SKEL_SPINE3, Vec3::ZERO),
            ],
        };
        assert_eq!(
            pose.matrix_for(skel.bones[0].hash, std::slice::from_ref(&skel), false),
            arm_mat
        );
        assert_eq!(
            pose.matrix_for(skel.bones[1].hash, std::slice::from_ref(&skel), false),
            calf_mat
        );
        assert_eq!(
            pose.matrix_for(skel.bones[2].hash, std::slice::from_ref(&skel), false),
            spine_mat
        );
        assert_eq!(
            pose.matrix_for(skel.bones[3].hash, std::slice::from_ref(&skel), false),
            spine_mat
        );
    }

    #[test]
    fn with_heel_drop_pitches_bare_foot_down_keeps_toes_level_and_preserves_hh_shoe_matrices() {
        let foot_pos = Vec3::new(0.1, 0.0, 0.08);
        let toe_pos = Vec3::new(0.1, -0.14, 0.02);
        let base = PedPose {
            skin_by_hash: HashMap::from([
                (SKEL_L_FOOT, Mat4::IDENTITY),
                (SKEL_L_TOE0, Mat4::IDENTITY),
                (SKEL_R_FOOT, Mat4::IDENTITY),
                (SKEL_R_TOE0, Mat4::IDENTITY),
            ]),
            anchors: Vec::new(),
            head: Mat4::IDENTITY,
            root: Mat4::IDENTITY,
            foot_rig: Some(FootRig {
                l_foot_pos: foot_pos,
                l_toe_pos: toe_pos,
                r_foot_pos: Vec3::new(-0.1, 0.0, 0.08),
                r_toe_pos: Vec3::new(-0.1, -0.14, 0.02),
                l_foot_bones: vec![SKEL_L_FOOT],
                l_toe_bones: vec![SKEL_L_TOE0],
                r_foot_bones: vec![SKEL_R_FOOT],
                r_toe_bones: vec![SKEL_R_TOE0],
            }),
            unpitched_foot_by_hash: HashMap::new(),
        };
        let heeled = base.with_heel_drop(0.07);
        // Ankle pivot stays fixed while ball of foot drops by ~0.07 m.
        let foot_mat = heeled.matrix_for(SKEL_L_FOOT, &[], false);
        assert!((foot_mat.transform_point3(foot_pos) - foot_pos).length() < 1e-5);
        let dropped_toe = foot_mat.transform_point3(toe_pos);
        assert!((toe_pos.z - dropped_toe.z - 0.07).abs() < 0.015);
        // Toe bone counter-rotates so forward toe vector stays horizontal.
        let toe_mat = heeled.matrix_for(SKEL_L_TOE0, &[], false);
        let toe_fwd = toe_mat.transform_vector3(Vec3::NEG_Y);
        assert!(toe_fwd.z.abs() < 1e-5 && toe_fwd.y < -0.99);
        // High-heel shoe drawables keep the un-arched foot matrices.
        let shoe = Drawable {
            name: "shoescourts_fr1_000_slider_hh_full".into(),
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
            palette: Ok(Palette::Hashes(vec![SKEL_L_FOOT])),
            matrix_index: 0,
            render_mask: 1,
        };
        let bytes = heeled.palette_bytes(&shoe, &model, 1);
        let m00 = f32::from_le_bytes(bytes[0..4].try_into().unwrap());
        let m11 = f32::from_le_bytes(bytes[20..24].try_into().unwrap());
        let m22 = f32::from_le_bytes(bytes[40..44].try_into().unwrap());
        assert!((m00 - 1.0).abs() < 1e-6 && (m11 - 1.0).abs() < 1e-6 && (m22 - 1.0).abs() < 1e-6);
    }

    #[test]
    fn shoulder_roll_bones_distribute_twist_and_deltoid_tracks_half_swing() {
        let make = |name: &str, parent: Option<u16>, tr: Vec3| headerless::Bone {
            name: name.into(),
            hash: name_hash32(name.as_bytes()),
            parent,
            parent_hash: 0,
            rotation: [0.0, 0.0, 0.0, 1.0],
            translation: tr.to_array(),
            scale: [1.0; 3],
            inverse_bind: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]],
        };
        let mut raw = Skeleton {
            bones: vec![
                make("SKEL_L_Clavicle", None, Vec3::new(0.03, 0.0, 0.38)),
                make("SKEL_L_UpperArm", Some(0), Vec3::new(0.13, 0.0, 0.0)),
                make("RB_L_Shoulder01", Some(1), Vec3::ZERO),
                make("RB_L_Shoulder02", Some(1), Vec3::new(0.08, 0.0, 0.0)),
                make("RB_L_Shoulder03", Some(1), Vec3::new(0.16, 0.0, 0.0)),
                make("SKEL_L_Forearm", Some(1), Vec3::new(0.24, 0.0, 0.0)),
                make("BM_L_DeltoidMid", Some(0), Vec3::new(0.10, 0.0, 0.05)),
                make("MH_L_HumerusHead", Some(6), Vec3::new(0.03, 0.0, -0.04)),
            ],
        };
        // Populate matching inverse_bind matrices from bind world positions.
        let mut world_bind = Vec::with_capacity(raw.bones.len());
        for i in 0..raw.bones.len() {
            let parent_w = raw.bones[i]
                .parent
                .map_or(Mat4::IDENTITY, |p| world_bind[usize::from(p)]);
            let w = parent_w * Mat4::from_translation(Vec3::from(raw.bones[i].translation));
            let inv = w.inverse();
            raw.bones[i].inverse_bind = [
                inv.x_axis.truncate().to_array(),
                inv.y_axis.truncate().to_array(),
                inv.z_axis.truncate().to_array(),
                inv.w_axis.truncate().to_array(),
            ];
            world_bind.push(w);
        }
        let anim_skel = or_anim::gta6::skeleton(&raw);
        let mut pose = or_anim::Pose::bind(&anim_skel);
        // Swing 40 deg around Y (arm drops) plus 30 deg axial twist around X.
        let swing = glam::Quat::from_rotation_y(40f32.to_radians());
        let twist = glam::Quat::from_rotation_x(30f32.to_radians());
        let mut ua = pose.locals()[1];
        ua.rotation = (swing * twist).normalize();
        pose.set_local(1, ua);

        apply_upper_arm_roll_bones(&raw, &mut pose);
        let (world, mut skin) = or_anim::gta6::posed_matrices(&pose, &anim_skel);
        apply_deltoid_swing(&raw, &world, &mut skin);

        let rot_of = |idx: usize| skin[idx].to_scale_rotation_translation().1.normalize();
        // RB_L_Shoulder01 keeps full swing and cancels axial twist.
        assert!(rot_of(2).angle_between(swing) < 1e-4);
        // SKEL_L_Forearm keeps both swing and full twist.
        assert!(rot_of(5).angle_between((swing * twist).normalize()) < 1e-4);
        // BM_L_DeltoidMid and its child MH_L_HumerusHead rotate halfway (~20 deg) toward swing.
        let half = glam::Quat::from_rotation_y(20f32.to_radians());
        assert!(rot_of(6).angle_between(half) < 1e-4);
        assert!(rot_of(7).angle_between(half) < 1e-4);
    }
}
