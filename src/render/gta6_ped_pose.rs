//! The neutral standing poses of a GTA VI build's human peds, read from its archives: the
//! skeleton and the idle clip `or_renderer::gta6::ped_pose` poses a ped by.

use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use or_io::container::rpf::{read_rpf9_body, Gta6Mount, GtaViKeys, Rpf9Sections, RPF9_SLOT};
use or_io::gta6::anim;
use or_io::gta6::hash::name_hash64;
use or_io::gta6::headerless;
use or_renderer::gta6::ped_pose::PedPose;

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

/// The male and female neutral standing poses loaded from a GTA VI build.
#[derive(Debug, Clone, Default)]
pub(crate) struct HumanPoses {
    pub male: Option<Arc<PedPose>>,
    pub female: Option<Arc<PedPose>>,
}

/// Load the canonical male and female standing neutral idle poses from `root`.
pub(crate) fn load_human_poses(rpf9: &crate::state::rpf::Rpf9Session, root: &Path) -> HumanPoses {
    let Ok(keys) = crate::state::rpf9_scan::rpf9_table::keys(rpf9) else {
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
    let pose = PedPose::standing(&raw_skel, &set.animations)
        .map_err(|e| format!("pose {clip_name}: {e}"))?;
    tracing::info!(
        skeleton = skel_name,
        clip = clip_name,
        bones = pose.skin_by_hash.len(),
        anchors = pose.anchors.len(),
        animations = set.animations.len(),
        "loaded GTA VI human standing pose"
    );
    Ok(pose)
}
