//! The first edit of the GTA VI World screen, on a world built by hand: what a click selected is moved in the document of its
//! map, the next selection draws it where it was moved, and Undo of that document puts it back.

use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use glam::Vec3;
use or_io::gta6::map::{Aabb, Entity, MapBody, MapData};
use or_io::meta::{MetaInstance, Value};
use or_world_gta6::edit::{name, ENTITIES, POSITION, ROTATION, SCALE_XY, SCALE_Z};
use or_world_gta6::index::MapRow;

use super::index::tests_support::index_with;
use super::pick::{camera, cube, made_up_map, pixel_of, ASPECT, LAMP, MAP, OFFSET, TREE, TREE_AT};
use super::stream::World;
use super::Viewer;
use crate::state::document::MetaDocument;
use crate::state::prefs::Game;
use crate::state::rpf9_scan::{body_path, View};
use crate::state::world_session::gta6::Gta6Session;
use crate::state::world_session::{ray_through, Picking, WorldKey};
use crate::state::{AppState, DocPayload};

/// The viewer the session of this test is a shell over, in place of the one of the process.
fn made_up_viewer() -> MutexGuard<'static, Viewer> {
    static VIEWER: LazyLock<Mutex<Viewer>> = LazyLock::new(Mutex::default);
    VIEWER.lock().unwrap_or_else(|p| p.into_inner())
}

/// The record the map's body holds of the entity the streamer reads as `e`.
fn record(e: &or_io::gta6::map::stream::StreamEntity) -> Entity {
    Entity {
        interior: e.interior,
        id: 1,
        rotation: e.rotation,
        archetype_word: e.archetype_word,
        position: e.position,
        archetype_name: e.archetype_name,
        flags: 0,
        scale_xy: e.scale_xy,
        scale_z: e.scale_z,
        parent_index: -1,
        hash_e74c3c23: 0,
        lod_dist: e.lod_dist,
        child_lod_dist: 0.0,
        num_children: 0,
        tint_value: 0,
        priority_level: 0,
        lod_level: e.lod_level,
    }
}

/// The tree the made-up map's body reads to: what a placement sets of each entity, and the map's extents.
fn tree(entities: &[Entity]) -> MetaInstance {
    let items = entities.iter().map(|e| {
        let mut inst = MetaInstance::new("CEntityDef");
        inst.set(name(POSITION), Value::Vec3(e.position));
        inst.set(name(ROTATION), Value::Vec4(e.rotation));
        inst.set(name(SCALE_XY), Value::Float(f64::from(e.scale_xy)));
        inst.set(name(SCALE_Z), Value::Float(f64::from(e.scale_z)));
        Value::Pointer(Some(Box::new(inst)))
    });
    let mut root = MetaInstance::new("CMapData");
    root.set(name(ENTITIES), Value::Array(items.collect()));
    root
}

/// Poll the session `state` holds until `done` says so.
fn until(state: &mut AppState, what: &str, done: impl Fn(&mut AppState) -> bool) {
    let limit = Instant::now() + Duration::from_secs(20);
    loop {
        state.world.session().expect("a session").poll();
        if done(state) {
            return;
        }
        assert!(Instant::now() < limit, "{what} did not come");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Click the view at the place `at` is drawn, and what the click came to once it is answered.
fn click(state: &mut AppState, at: [f32; 3]) -> Picking {
    let session = state.world.session().expect("a session");
    let (across, down) = pixel_of(&session.camera(), at);
    let ray = ray_through(&session.camera(), ASPECT, across, down).expect("a ray");
    session.click(ray);
    until(state, "the answer of a click", |state| {
        !state.world.session().expect("a session").pick_pending()
    });
    state.world.session().expect("a session").picking()
}

/// Where the selection the viewer holds draws the instances of the map's first entity.
fn tree_drawn_at() -> Vec<[f32; 3]> {
    let selected = made_up_viewer().selected(&mut Vec::new());
    let instances = selected.iter().flat_map(|s| s.instances.iter());
    instances
        .filter(|i| i.node == (MAP, 0))
        .map(|i| [i.rows[0][3], i.rows[1][3], i.rows[2][3]])
        .collect()
}

fn tree_position(state: &AppState, doc: crate::state::DocumentId) -> Value {
    let Some(DocPayload::Meta(meta)) = state.document(doc).map(|d| &d.payload) else {
        panic!("the map's document")
    };
    let tree = &meta.parsed.as_ref().expect("a tree").instance;
    let Some(Value::Array(items)) = tree.get(&name(ENTITIES)) else {
        panic!("entities")
    };
    let Value::Pointer(Some(inst)) = &items[0] else {
        panic!("an entity")
    };
    inst.get(&name(POSITION)).expect("a position").clone()
}

#[test]
fn what_a_click_selected_is_moved_in_its_maps_document_drawn_where_it_was_moved_and_put_back_by_undo(
) {
    let _serial = crate::ui::theme::serial();
    let _english = crate::i18n::pin("en");
    let mut row: MapRow = bytemuck::Zeroable::zeroed();
    (row.name, row.offset, row.modes) = (MAP, OFFSET, 1);
    row.boxes = [
        -500.0, -500.0, -500.0, 500.0, 500.0, 500.0, -100.0, -100.0, -100.0, 100.0, 100.0, 100.0,
    ];
    let archive = PathBuf::from("made-up-edit.rpf");
    let index = Arc::new(index_with(
        vec![archive.clone()],
        &[(TREE, 400.0, Some(0x1000)), (LAMP, 400.0, Some(0x2000))],
        vec![row],
        Vec::new(),
    ));
    let install = PathBuf::from("a-build");
    let made_up = made_up_map();
    *made_up_viewer() = Viewer {
        root: Some(install.clone()),
        world: Some(World::of_maps(
            Arc::clone(&index),
            Vec3::ZERO,
            1.0,
            vec![made_up.clone()],
        )),
        index: Some(index),
        camera: camera(),
        ..Viewer::default()
    };
    let key = WorldKey {
        game: Game::GtaVI,
        install,
        options: Vec::new(),
    };
    let mut state = AppState::new();
    state
        .world
        .hold(Box::new(Gta6Session::over(key, made_up_viewer)));
    assert!(state.world_is_of_documents());
    assert_eq!(state.world_edit_refused(), None, "no project is asked for");

    // The map's body is open as a document, as the Map screen opens it: its records and its tree.
    let path = body_path(&archive, OFFSET, View::Headerless);
    let records: Vec<Entity> = made_up.entities.iter().map(record).collect();
    let boxed = |half: f32| Aabb {
        min: [-half; 3],
        max: [half; 3],
    };
    let read = MapData {
        name: MAP,
        name_word: 2,
        parent: 0,
        hash_6c0f9c8c: 0,
        hash_9e8d32a0: 0,
        hash_ec16451d: 0,
        hash_36c898aa: 0,
        flags: 0,
        content_flags: 0,
        streaming_extents: boxed(500.0),
        entities_extents: boxed(100.0),
        entities: records.clone(),
        prop_lists: Vec::new(),
        grass_lists: Vec::new(),
    };
    crate::state::gta6_map::keep_read(&path, MapBody::Data(read));
    let mut meta = MetaDocument::empty();
    meta.parsed.as_mut().expect("a tree").instance = tree(&records);
    let doc = state.insert_document(path.clone(), DocPayload::Meta(meta), None, None);
    // ⚠ A document put in shows the screen of its kind and is the active one: the World screen is on show again with no document active, as when the map is opened behind it.
    state.active_workspace = crate::ui::dock::Workspace::World;
    state.active_document = None;

    // The two models come to the device, and the tree is selected by a click.
    until(&mut state, "the models waited for", |_| {
        let mut viewer = made_up_viewer();
        let selected = viewer.selected(&mut Vec::new());
        selected.is_some_and(|s| s.wanted.len() == 2)
    });
    let wanted = (made_up_viewer().selected(&mut Vec::new())).expect("a selection");
    for (_, model) in &wanted.wanted {
        let mut viewer = made_up_viewer();
        viewer.hold_shape(*model, cube());
        viewer.selected(&mut vec![(*model, Some(true))]);
    }
    until(&mut state, "the two entities drawn", |_| {
        tree_drawn_at() == [TREE_AT]
    });
    let Picking::Picked(picked) = click(&mut state, TREE_AT) else {
        panic!("the click on the tree picked nothing");
    };
    assert_eq!(
        (picked.name.place, picked.position),
        (0, Vec3::from(TREE_AT))
    );

    // Moved three metres up: one step of its map's document, and the selection says where it stands at once.
    let up = [TREE_AT[0], TREE_AT[1], TREE_AT[2] + 3.0];
    state.move_world_selection(Vec3::from(up));
    assert_eq!(tree_position(&state, doc), Value::Vec3(up));
    let label = format!("Moved 0x{TREE:016X}");
    let history = |state: &AppState| {
        state
            .document(doc)
            .expect("the document")
            .history
            .undo_label()
            .map(str::to_owned)
    };
    assert_eq!(history(&state), Some(label.clone()));
    assert_eq!(state.world_edited_document(), Some(doc));
    let session = state.world.session().expect("a session");
    assert_eq!(
        session.laid_documents().len(),
        1,
        "the map is drawn from its document"
    );
    let now = session.picking();
    assert_eq!(
        now.picked().expect("still selected").position,
        Vec3::from(up)
    );

    // The next selection draws it there and nowhere else, with nothing read again and nothing written.
    until(&mut state, "the tree drawn where it was moved", |_| {
        tree_drawn_at() == [up]
    });
    assert!(matches!(click(&mut state, TREE_AT), Picking::Missed(_)));
    let Picking::Picked(moved) = click(&mut state, up) else {
        panic!("the click where the tree was moved picked nothing");
    };
    assert_eq!((moved.name.place, moved.position), (0, Vec3::from(up)));

    // Deleting is refused with its reason, and changes nothing.
    state.delete_world_selection();
    assert!(state.toasts.iter().any(|t| t
        .message
        .contains("takes no entity of a GTA VI map out yet")));
    assert_eq!(history(&state), Some(label.clone()));
    assert_eq!(tree_position(&state, doc), Value::Vec3(up));

    // Undo, which on this screen is that document's, puts it back: in the tree, in the selection and in what is drawn.
    assert_eq!(state.undo(), Some(label));
    state.world_follows_the_documents();
    assert_eq!(tree_position(&state, doc), Value::Vec3(TREE_AT));
    let back = state.world.session().expect("a session").picking();
    assert_eq!(
        back.picked().expect("still selected").position,
        Vec3::from(TREE_AT)
    );
    until(&mut state, "the tree drawn where it stood", |_| {
        tree_drawn_at() == [TREE_AT]
    });

    // Its document closed, the map is drawn as the build has it and no document is followed.
    state.redo();
    state.world_follows_the_documents();
    until(
        &mut state,
        "the tree drawn where it was moved again",
        |_| tree_drawn_at() == [up],
    );
    state.close_document(doc);
    state.answer_close(crate::state::CloseAnswer::DontSave);
    assert!(state.document(doc).is_none(), "closed, its edit given up");
    state.world_follows_the_documents();
    let session = state.world.session().expect("a session");
    assert!(session.laid_documents().is_empty());
}
