//! Adding and copying on the World screen: a model named in the Add field is placed where the centre of the view meets the
//! world, in a map of the project's own, selected at once and taken back by one Undo; it is then moved, copied and deleted like
//! any other object, written when the project is saved, and drawn again when the world is opened with the project.
//!
//! ⚠ Built with no window and no game: the install is the one `or-world-gta5` builds by hand for the conformance kit, and the
//! project is made from the Maps template in a scratch folder.

use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec3;
use or_io::decl::File;
use or_io::meta::typed::CMapData;
use or_maps::facts::cooked;
use or_maps::model::Maps;
use or_maps::{check, inspect, Depth, Severity};
use or_world::gizmo::View;
use or_world::pick::Picked;

use super::the_map_screen_holds_a_session::{said, save};
use super::the_world_screen_edits_a_project::{
    click, errors, pack, places, rested, session, stands_at, undo, world, world_over,
};
use super::workbench::{pose_of_picked, COPY_ASIDE};
use super::world_session::tests::{answered, CHILD_MIDDLE};
use super::world_session::{Picking, Selection};
use super::{AppState, ToastType};
use crate::ui::commands::{self, Action};

const ASPECT: f32 = 4.0 / 3.0;
/// The source the project called `city` keeps its added objects in.
const ADDED: &str = "city_added.metadata.src";

fn near(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-2
}

/// Turn the camera so that the middle of its view shows `point`.
fn look_at(state: &mut AppState, point: Vec3) {
    let session = session(state);
    let mut camera = session.camera();
    let towards = point - camera.position;
    camera.yaw = (-towards.x).atan2(towards.y);
    camera.pitch = towards.z.atan2(towards.truncate().length());
    session.set_camera(camera);
}

/// Ask for the model the Add field lists first for `text`, and wait until it is placed.
fn add(state: &mut AppState, text: &str) {
    state.workbench.maps.world_add.text = text.to_owned();
    let listed = state.world_add_suggestions();
    let first = listed.first().cloned();
    let model = first.unwrap_or_else(|| panic!("`{text}` lists no model"));
    state.add_world_object(model, ASPECT);
    let started = Instant::now();
    while state.workbench.maps.world_add.pending() {
        session(state).poll();
        state.world_add_settles();
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the add was not placed"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// What the session has selected once its last ask is answered.
fn selected(state: &mut AppState) -> Arc<Picked> {
    rested(state);
    match answered(session(state)) {
        Picking::Picked(picked) => picked,
        other => panic!("nothing is selected: {other:?}"),
    }
}

/// What the session draws once `holds` is true of it, or what it draws when the wait is over.
// ⚠ The session's thread takes a map an edit laid a turn or more after the edit, and later than a rest waits on a loaded machine.
fn drawn_when(state: &mut AppState, holds: impl Fn(&Selection) -> bool) -> Arc<Selection> {
    let started = Instant::now();
    loop {
        let drawn = rested(state);
        if holds(&drawn) || started.elapsed() > Duration::from_secs(20) {
            return drawn;
        }
    }
}

fn guid_of(picked: &Picked) -> u32 {
    let named = or_world_gta5::entity_of_address(&picked.name.address);
    named.expect("an address an edit reads").guid
}

/// The map the project keeps its added objects in, as its source cooks now.
fn added_map(state: &AppState) -> CMapData {
    let bytes = cooked(&pack(state).join(ADDED)).expect("the source cooks");
    CMapData::from_bytes(&bytes).expect("to a map")
}

fn stood(map: &CMapData) -> Vec<Vec3> {
    let at =
        |e: &or_io::meta::typed::CEntityDefAny| Vec3::new(e.position.x, e.position.y, e.position.z);
    map.entities.iter().map(at).collect()
}

#[test]
fn an_object_added_by_name_stands_under_the_middle_of_the_view_selected_and_one_undo_removes_it() {
    let _english = crate::i18n::pin("en");
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _folders) = world(dir.path(), true);
    state.world_follows_the_project();
    look_at(&mut state, CHILD_MIDDLE);
    let before = places(&rested(&mut state)).len();

    // Typed in part, the field lists the model by the name its file gives it, and by its hash.
    state.workbench.maps.world_add.text = "hd_".to_owned();
    let listed = state.world_add_suggestions();
    let hash = or_io::string_hash(b"hd_a");
    assert!(
        listed.contains(&(hash, Some("hd_a".to_owned()))),
        "{listed:?}"
    );
    state.workbench.maps.world_add.text = format!("0x{hash:08X}");
    assert_eq!(
        state.world_add_suggestions(),
        [(hash, Some("hd_a".to_owned()))]
    );

    add(&mut state, "hd_a");
    assert_eq!(errors(&state), Vec::<String>::new());
    let told = said(&state, ToastType::Success);
    let made = format!("{ADDED} is a new map of this project, where added objects go");
    assert!(
        told.contains(&made) && told.contains(&"Added hd_a".to_string()),
        "{told:?}"
    );
    assert!(pack(&state).join(ADDED).is_dir(), "the map was made");
    assert!(state.map_edits_unwritten());
    assert_eq!(
        added_map(&state).entities.len(),
        0,
        "the object was written before a save"
    );

    // It is selected at once, named as the project's, where the middle of the view met the child's triangle.
    let picked = selected(&mut state);
    assert_eq!((picked.name.file.as_str(), picked.name.place), (ADDED, 0));
    assert!(
        picked.name.address.starts_with("project  "),
        "{}",
        picked.name.address
    );
    assert!(near(picked.position, CHILD_MIDDLE), "{}", picked.position);
    assert_eq!(picked.rotation, glam::Quat::IDENTITY);
    let drawn = rested(&mut state);
    assert_eq!(places(&drawn).len(), before + 1);
    assert!(stands_at(&drawn, picked.position));
    let camera = session(&mut state).camera();
    let screen = View {
        view_proj: camera.view_proj(ASPECT),
        origin: glam::Vec2::ZERO,
        size: glam::Vec2::new(800.0, 600.0),
    };
    assert!(
        state.world_gizmo(&screen).is_some(),
        "the manipulator is on it"
    );

    // One Undo removes it and lets the selection go, and Redo puts it back.
    assert_eq!(state.workbench.maps.undo.len(), 1);
    undo(&mut state);
    assert_eq!(errors(&state), Vec::<String>::new());
    let undone = drawn_when(&mut state, |drawn| places(drawn).len() == before);
    assert_eq!(places(&undone).len(), before);
    assert_eq!(state.workbench.maps.undo.len(), 0);
    commands::run_action(&mut state, &egui::Context::default(), Action::Redo);
    assert_eq!(errors(&state), Vec::<String>::new());
    let again = drawn_when(&mut state, |drawn| stands_at(drawn, picked.position));
    assert!(stands_at(&again, picked.position), "{:?}", places(&again));
}

#[test]
fn an_added_object_is_moved_copied_and_deleted_like_any_other_saved_and_drawn_when_the_world_opens_again(
) {
    let _english = crate::i18n::pin("en");
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _folders) = world(dir.path(), true);
    state.world_follows_the_project();
    look_at(&mut state, CHILD_MIDDLE);
    add(&mut state, "hd_a");
    let first = selected(&mut state);

    // Moved ten metres up, as any object is.
    let up = first.position + Vec3::new(0.0, 0.0, 10.0);
    state.move_world_selection(up);
    assert_eq!(errors(&state), Vec::<String>::new());
    let was = first.position;
    let moved = drawn_when(&mut state, |drawn| {
        stands_at(drawn, up) && !stands_at(drawn, was)
    });
    assert!(
        stands_at(&moved, up) && !stands_at(&moved, first.position),
        "{:?}",
        places(&moved)
    );
    let first = selected(&mut state);
    assert_eq!(first.position, up);

    // The copy stands beside it, is the selection, and states another guid.
    state.duplicate_world_selection();
    assert_eq!(errors(&state), Vec::<String>::new());
    let copy = selected(&mut state);
    let beside = up + Vec3::X * COPY_ASIDE;
    assert_eq!((copy.name.file.as_str(), copy.name.place), (ADDED, 1));
    assert!(near(copy.position, beside), "{}", copy.position);
    assert_ne!(guid_of(&copy), guid_of(&first));
    assert!(said(&state, ToastType::Success).contains(&"Copied hd_a".to_string()));
    let both = rested(&mut state);
    assert!(stands_at(&both, up) && stands_at(&both, beside));
    // The game's type file gave each a box, so nothing is said of a box the project lacks.
    assert_eq!(said(&state, ToastType::Warning), Vec::<String>::new());

    // The copy is deleted, and Undo puts it back.
    state.delete_world_selection();
    assert_eq!(errors(&state), Vec::<String>::new());
    let one = drawn_when(&mut state, |drawn| !stands_at(drawn, beside));
    assert!(stands_at(&one, up) && !stands_at(&one, beside));
    undo(&mut state);
    assert_eq!(errors(&state), Vec::<String>::new());
    let back = drawn_when(&mut state, |drawn| stands_at(drawn, beside));
    assert!(stands_at(&back, beside), "{:?}", places(&back));

    // The save writes exactly those, and no rule of a map pack says more than a note of the source.
    assert!(added_map(&state).entities.is_empty());
    save(&mut state);
    assert!(!state.map_edits_unwritten());
    let map = added_map(&state);
    let written = stood(&map);
    assert_eq!(written.len(), 2, "{written:?}");
    assert!(near(written[0], up), "{written:?}");
    assert!(near(written[1], beside), "{written:?}");
    assert_ne!(map.entities[0].guid, map.entities[1].guid);
    let highest = or_world_gta5::content_flags::content::HD;
    assert_eq!(map.content_flags & highest, highest);
    let hash = or_io::string_hash(b"hd_a");
    assert!(map.entities.iter().all(|e| e.archetype_name.hash == hash));
    // The extents hold both by the box and the distance the game's type file states of the model.
    let (low, high) = (map.streaming_extents_min, map.streaming_extents_max);
    assert!(
        low.z < up.z - 1.0 && high.z > up.z + 1.0,
        "{low:?} {high:?}"
    );
    let folder = pack(&state);
    let model = Maps::read(&folder).expect("the pack reads");
    let found = check(&model, &inspect(&folder, &model, Depth::Open), None);
    let loud: Vec<_> = (found.iter())
        .filter(|finding| finding.severity != Severity::Info)
        .map(|finding| (finding.code, finding.message.as_str()))
        .collect();
    assert_eq!(loud, Vec::new());

    // A world opened again with the project draws them where they were saved.
    let project = state.project_path.clone().expect("a project is open");
    drop(state);
    let (mut again, _folders) = world_over(Some(project));
    again.world_follows_the_project();
    let drawn = drawn_when(&mut again, |drawn| {
        stands_at(drawn, up) && stands_at(drawn, beside)
    });
    assert!(
        stands_at(&drawn, up) && stands_at(&drawn, beside),
        "{:?}",
        places(&drawn)
    );
}

#[test]
fn a_copy_of_an_object_of_a_game_map_is_a_new_one_of_its_model_turn_and_scale_with_nothing_imported(
) {
    let _english = crate::i18n::pin("en");
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _folders) = world(dir.path(), true);
    state.world_follows_the_project();

    // The game's child is copied into the project's map, and its own map file stays the game's.
    let child = click(&mut state, CHILD_MIDDLE);
    state.duplicate_world_selection();
    assert_eq!(errors(&state), Vec::<String>::new());
    let copy = selected(&mut state);
    assert_eq!((copy.name.file.as_str(), copy.name.place), (ADDED, 0));
    assert_eq!(copy.name.archetype, child.name.archetype);
    assert!(near(copy.position, child.position + Vec3::X * COPY_ASIDE));
    let held: Vec<_> = std::fs::read_dir(pack(&state))
        .expect("the pack lists")
        .filter_map(|entry| Some(entry.ok()?.file_name().to_string_lossy().into_owned()))
        .filter(|name| name.ends_with(".metadata.src"))
        .collect();
    assert_eq!(held, [ADDED], "the copy imported the game's map");
    let both = rested(&mut state);
    assert!(stands_at(&both, child.position) && stands_at(&both, copy.position));

    // Turned and scaled, the child is a source of the project with a far model, so its copy is still a new object: it stands turned and scaled as the child does.
    let child = click(&mut state, CHILD_MIDDLE);
    let turn = glam::Quat::from_rotation_z(0.7) * glam::Quat::from_rotation_x(0.3);
    state.turn_world_selection(child.position, turn);
    assert_eq!(errors(&state), Vec::<String>::new());
    selected(&mut state);
    state.scale_world_selection(2.0, 3.0);
    assert_eq!(errors(&state), Vec::<String>::new());
    let turned = selected(&mut state);
    assert!(
        turned.rotation.dot(turn).abs() > 0.9999,
        "{}",
        turned.rotation
    );
    state.duplicate_world_selection();
    assert_eq!(errors(&state), Vec::<String>::new());
    let copy = selected(&mut state);
    assert_eq!((copy.name.file.as_str(), copy.name.place), (ADDED, 1));
    assert!(near(copy.position, turned.position + Vec3::X * COPY_ASIDE));
    assert!(copy.rotation.dot(turn).abs() > 0.9999, "{}", copy.rotation);
    let scale = |picked: &Picked| {
        let pose = pose_of_picked(picked);
        (pose.scale_xy, pose.scale_z)
    };
    let (across, up) = scale(&copy);
    assert!(
        (across - 2.0).abs() < 1e-3 && (up - 3.0).abs() < 1e-3,
        "{across} {up}"
    );
}

#[test]
fn an_add_that_waits_for_its_place_is_let_go_when_the_world_is() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _folders) = world(dir.path(), true);
    state.world_follows_the_project();
    state.workbench.maps.world_add.text = "hd_a".to_owned();
    let model = state.world_add_suggestions().remove(0);
    state.add_world_object(model, ASPECT);
    assert!(state.workbench.maps.world_add.pending());
    state.world.drop_session();
    state.world_add_settles();
    assert!(!state.workbench.maps.world_add.pending());
    assert!(!pack(&state).join(ADDED).exists(), "nothing was added");
}

#[test]
fn with_a_schema_snapshot_installed_an_undo_puts_a_deleted_added_object_back_and_the_project_saves_it(
) {
    let Some(snapshot) = or_test_support::schema_snapshot() else {
        return or_test_support::skip_schema(
            "with_a_schema_snapshot_installed_an_undo_puts_a_deleted_added_object_back_and_the_project_saves_it",
        );
    };
    // ⚠ For the process: the first install wins, as the app's own at the first metadata document does.
    or_io::meta::install_snapshot(&snapshot).expect("the snapshot installs");
    let _english = crate::i18n::pin("en");
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _folders) = world(dir.path(), true);
    state.world_follows_the_project();
    look_at(&mut state, CHILD_MIDDLE);
    add(&mut state, "hd_a");
    let first = selected(&mut state).position;
    state.duplicate_world_selection();
    let copy = selected(&mut state).position;
    state.delete_world_selection();
    assert_eq!(errors(&state), Vec::<String>::new());
    let one = drawn_when(&mut state, |drawn| !stands_at(drawn, copy));
    assert!(stands_at(&one, first) && !stands_at(&one, copy));

    // ⚠ The record the deletion kept is laid out as the map made from nothing lays its class out, never as the snapshot declares it.
    undo(&mut state);
    assert_eq!(errors(&state), Vec::<String>::new());
    let steps = &state.workbench.maps;
    assert_eq!((steps.undo.len(), steps.redo.len()), (2, 1));
    let back = drawn_when(&mut state, |drawn| stands_at(drawn, copy));
    assert!(stands_at(&back, first) && stands_at(&back, copy));
    save(&mut state);
    assert_eq!(stood(&added_map(&state)).len(), 2);
}

#[test]
fn an_added_object_is_drawn_by_the_model_its_archetype_names_as_one_the_game_places_is() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _folders) = world(dir.path(), true);
    state.world_follows_the_project();
    look_at(&mut state, CHILD_MIDDLE);
    add(&mut state, "hd_a");
    assert_eq!(errors(&state), Vec::<String>::new());
    let added = selected(&mut state);
    // ⚠ The readers of models and of textures are asked by this key alone, and find the archetype's texture dictionary by it:
    // an object of a project's map that drew by any other key would be read, and textured, another way than the game's.
    let key = or_world::model::AssetKey(u64::from(or_io::string_hash(b"hd_a")));
    assert_eq!(added.model, key);
    let drawn = drawn_when(&mut state, |drawn| {
        drawn.instances.node.contains(&added.node)
    });
    let by_that_model: Vec<_> = (0..drawn.instances.len())
        .filter(|at| drawn.instances.model_of(*at) == Some(key))
        .map(|at| drawn.instances.node[at])
        .collect();
    assert!(by_that_model.contains(&added.node), "{by_that_model:?}");
    // The game's own entity of that archetype is drawn by it too: one model on the device for both.
    assert!(
        by_that_model.iter().any(|node| node.0 != added.node.0),
        "{by_that_model:?}"
    );
}
