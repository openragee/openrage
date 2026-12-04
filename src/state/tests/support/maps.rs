//! A map pack on disk and the map screen session over it.

use crate::state::front_door::{NewProject, Template};
use crate::state::tests::support::wardrobe::{bare, write};
use crate::state::workbench::{Pick, PickKind};
use crate::state::{AppState, ToastType, Workspace};
use glam::Vec3;
use or_maps::sample::{map_file, types_file, Archetype, Entity};
use or_world::transform::Pose;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(crate) const HARBOUR: &str = "harbour.metadata.src";

/// A map project in `dir` that holds `files`, opened on the Map screen once the scan has read each as a source.
pub(crate) fn a_pack(dir: &Path, files: &[(&str, Vec<u8>)]) -> (AppState, PathBuf) {
    a_pack_within(dir, files, Duration::from_secs(30))
}

/// [`a_pack`], with `long` for the import and the first scan to end: a large map takes more than a test of the default tier has.
pub(crate) fn a_pack_within(
    dir: &Path,
    files: &[(&str, Vec<u8>)],
    long: Duration,
) -> (AppState, PathBuf) {
    let mut draft = NewProject::new(Template::Maps, dir.to_path_buf());
    draft.set_name("city".into());
    let project = draft.create().expect("the template makes a project").file;
    let mut state = bare();
    state.load_project_from(project.clone());
    let dropped = dir.join("dropped");
    let paths = (files.iter())
        .map(|(name, bytes)| write(&dropped.join(name), bytes))
        .collect();
    state.add_maps(paths);
    state.active_workspace = Workspace::Map;
    let sources: Vec<String> = (files.iter())
        .map(|(name, _)| format!("{}.metadata.src", name.split('.').next().unwrap()))
        .collect();
    let read = |state: &AppState| {
        let read = state.maps_pack().and_then(|pack| pack.read.as_ref().ok());
        read.is_some_and(|read| {
            sources.iter().all(|source| {
                (read.facts.source(source)).is_some_and(|fact| matches!(fact.inside, Some(Ok(_))))
            })
        })
    };
    let deadline = Instant::now() + long;
    while !read(&state) {
        assert!(Instant::now() < deadline, "the maps were never read");
        state.poll_workbench();
        std::thread::sleep(Duration::from_millis(5));
    }
    (state, project)
}

/// Two crates, one turned, and the type file that declares them.
pub(crate) fn harbour(dir: &Path) -> (AppState, PathBuf) {
    let map = map_file(
        "harbour",
        &[
            Entity::at("prop_crate_a", [10.0, 20.0, 0.5], 1),
            Entity {
                yaw: 0.6,
                ..Entity::at("prop_crate_b", [16.0, 20.0, 0.5], 2)
            },
        ],
        ([8.0, 18.0, -1.0], [18.0, 22.0, 2.0]),
    );
    let types = types_file(
        "harbour_types",
        &[
            Archetype::new("prop_crate_a", [-1.0; 3], [1.0; 3]),
            Archetype::new("prop_crate_b", [-1.0; 3], [1.0; 3]),
        ],
    );
    a_pack(dir, &[("harbour.ymap", map), ("harbour_types.ytyp", types)])
}

pub(crate) fn folder(state: &AppState) -> PathBuf {
    state.maps_pack().expect("a pack").folder.clone()
}

/// Every file of the sources of the pack in `folder`, by its path inside it: the pack's own file, which remembers the names a person types, is not one.
pub(crate) fn sources(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, into: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, into);
            } else if path.parent() != Some(root) {
                let inside = path.strip_prefix(root).unwrap().to_path_buf();
                into.insert(inside, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(folder, folder, &mut found);
    found
}

/// The sources of `one` that `other` does not hold with the same bytes, and the ones only `other` holds.
pub(crate) fn differing(
    one: &BTreeMap<PathBuf, Vec<u8>>,
    other: &BTreeMap<PathBuf, Vec<u8>>,
) -> Vec<PathBuf> {
    (one.iter())
        .filter(|(path, bytes)| other.get(*path) != Some(bytes))
        .map(|(path, _)| path.clone())
        .chain(other.keys().filter(|p| !one.contains_key(*p)).cloned())
        .collect()
}

pub(crate) fn select(state: &mut AppState, source: &str, kind: PickKind) {
    let (module, set) = {
        let (pack, set) = state.shown_set().expect("a set");
        (pack.module.clone(), set.id.clone())
    };
    let pick = Pick {
        source: source.to_string(),
        kind,
    };
    state.select_in_maps(&module, &set, Some(pick));
}

/// Move the entity `index` of `source` to `x`, as the manipulator does when it is let go.
pub(crate) fn move_to(state: &mut AppState, source: &str, index: usize, x: f32) {
    select(state, source, PickKind::Entity(index));
    let pose = state.selected_pose().expect("the entity selected stands");
    let moved = Pose {
        position: Vec3::new(x, pose.position.y, pose.position.z),
        ..pose
    };
    state.place_selected_entity(moved, "Moved".to_string());
}

pub(crate) fn said(state: &AppState, kind: ToastType) -> Vec<String> {
    (state.toasts.iter())
        .filter(|toast| toast.toast_type == kind)
        .map(|toast| toast.message.clone())
        .collect()
}

pub(crate) fn save(state: &mut AppState) {
    assert!(
        state.save_active_project(|_| None),
        "{:?}",
        said(state, ToastType::Error)
    );
}
