//! The skeleton each drawable entry of a dictionary opened from a scan holds, read when it opened.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use or_io::gta6::headerless::{read_dictionary_skeletons, Resource, Skeleton};

use super::AnimSession;
use crate::state::selection::{DictPart, SelectionKey};
use crate::state::{DocPayload, Document};

type Held = BTreeMap<PathBuf, Vec<(u32, Skeleton)>>;

#[derive(Clone, Default)]
pub(super) struct EntrySkeletonsCache(Arc<Mutex<Held>>);

impl EntrySkeletonsCache {
    fn lock(&self) -> MutexGuard<'_, Held> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Keep the skeletons of the drawable entries of the dictionary at the root of `virtual_section`,
/// opened at `path`; one whose skeletons do not read keeps none, and its entries export with no bones.
pub(in crate::state) fn keep(anim: &AnimSession, path: &Path, virtual_section: &[u8]) {
    let skeletons = read_dictionary_skeletons(virtual_section).unwrap_or_default();
    anim.entry_skeletons
        .lock()
        .insert(path.to_path_buf(), skeletons);
}

/// The skeleton entry `code` of the dictionary opened at `path` holds.
pub(crate) fn of(anim: &AnimSession, path: &Path, code: u32) -> Option<Skeleton> {
    (anim.entry_skeletons.lock().get(path)?.iter())
        .find(|(c, _)| *c == code)
        .map(|(_, skeleton)| skeleton.clone())
}

/// Hold `skeletons` as the ones the entries of the dictionary opened at `path` hold.
#[cfg(test)]
pub(crate) fn hold(anim: &AnimSession, path: &Path, skeletons: Vec<(u32, Skeleton)>) {
    anim.entry_skeletons
        .lock()
        .insert(path.to_path_buf(), skeletons);
}

/// Every entry skeleton held for the dictionary opened at `path`, by code.
pub(in crate::state) fn all(anim: &AnimSession, path: &Path) -> Vec<(u32, Skeleton)> {
    anim.entry_skeletons
        .lock()
        .get(path)
        .cloned()
        .unwrap_or_default()
}

/// `skeleton` swapped with entry `code`'s of the dictionary at `path`; `false` where none is held.
pub(in crate::state) fn swap(
    anim: &AnimSession,
    path: &Path,
    code: u32,
    skeleton: &mut Skeleton,
) -> bool {
    let mut held = anim.entry_skeletons.lock();
    let found = (held.get_mut(path).into_iter().flatten()).find(|(c, _)| *c == code);
    match found {
        Some((_, kept)) => {
            std::mem::swap(kept, skeleton);
            true
        }
        None => false,
    }
}

/// The code of the dictionary entry `selection` is in, where `doc` is a scanned dictionary.
pub(crate) fn entry_of(doc: &Document, selection: Option<SelectionKey>) -> Option<u32> {
    let DocPayload::Gta6Drawable(resource) = &doc.payload else {
        return None;
    };
    if !matches!(**resource, Resource::Dictionary(_)) {
        return None;
    }
    selection?.dict_hash()
}

/// The entry code and the bone `selection` names in a dictionary's Outline, where it names a bone.
pub(crate) fn entry_bone_of(selection: SelectionKey) -> Option<(u32, usize)> {
    match selection {
        SelectionKey::DictEntry {
            hash,
            part: DictPart::Bone(bone),
        } => Some((hash, bone as usize)),
        _ => None,
    }
}

/// The skeleton `doc` shows for `selection`: its own, the selected dictionary entry's, or for an
/// unselected dictionary its first entry's skeleton.
pub(crate) fn shown(
    gta6: &crate::state::gta6::session::Gta6Session,
    doc: &Document,
    selection: Option<SelectionKey>,
) -> Option<Skeleton> {
    let path = doc.path.as_deref()?;
    match entry_of(doc, selection) {
        Some(code) => of(&gta6.anim, path, code),
        None => crate::state::rpf9_scan::scanned_skeleton(&gta6.rpf9, path)
            .ok()
            .or_else(|| all(&gta6.anim, path).into_iter().next().map(|(_, s)| s)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use or_io::gta6::headerless::Bone;

    fn skeleton(name: &str) -> Skeleton {
        Skeleton {
            bones: vec![Bone {
                name: name.to_string(),
                hash: or_io::gta6::hash::name_hash32(name.as_bytes()),
                parent: None,
                parent_hash: 0,
                rotation: [0.0, 0.0, 0.0, 1.0],
                translation: [0.0; 3],
                scale: [1.0; 3],
                inverse_bind: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]],
            }],
        }
    }

    #[test]
    fn a_swap_exchanges_only_the_entry_named_and_an_absent_one_is_refused() {
        let anim = AnimSession::default();
        let path = Path::new("entry_skeletons_test/swap.ydd");
        hold(
            &anim,
            path,
            vec![
                (0x1111_2222, skeleton("SKEL_ROOT")),
                (0x3333_4444, skeleton("SKEL_Pelvis")),
            ],
        );
        let mut other = skeleton("SKEL_Renamed");
        assert!(swap(&anim, path, 0x3333_4444, &mut other));
        assert_eq!(other.bones[0].name, "SKEL_Pelvis");
        let names: Vec<String> = (all(&anim, path).into_iter())
            .map(|(_, s)| s.bones[0].name.clone())
            .collect();
        assert_eq!(names, ["SKEL_ROOT", "SKEL_Renamed"]);
        assert!(!swap(&anim, path, 0x5555_6666, &mut other));
        assert!(!swap(
            &anim,
            Path::new("entry_skeletons_test/none.ydd"),
            0x1111_2222,
            &mut other
        ));
        assert_eq!(
            other.bones[0].name, "SKEL_Pelvis",
            "a refused swap changes nothing"
        );
    }
}
