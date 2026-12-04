//! The first edit of the GTA VI World screen, on a world built by hand: what a click selected is moved in the document of its
//! map, the next selection draws it where it was moved, and Undo of that document puts it back.

use std::path::PathBuf;
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

use glam::Vec3;
use or_io::gta6::map::stream::StreamPropList;
use or_io::gta6::map::{Aabb, Entity, MapBody, MapData};
use or_io::meta::{MetaInstance, Value};
use or_world::gizmo::Mode;
use or_world_gta6::edit::{name, ENTITIES, POSITION, ROTATION, SCALE_XY, SCALE_Z};
use or_world_gta6::index::tests_support::index_with;
use or_world_gta6::index::MapRow;

use super::pick::{camera, cube, made_up_map, pixel_of, ASPECT, LAMP, MAP, OFFSET, TREE, TREE_AT};
use super::stream::World;
use super::Viewer;
use crate::state::document::MetaDocument;
use crate::state::panel_ids as ids;
use crate::state::prefs::Game;
use crate::state::rpf9_scan::{body_path, View};
use crate::state::workbench::{NoWorldEdit, TypedPose};
use crate::state::world_session::gta6::Gta6Session;
use crate::state::world_session::{ray_through, Picking, WorldKey};
use crate::state::Workspace;
use crate::state::{AppState, DocPayload};
use crate::ui::commands::{self, Action};

/// Where the one lamp of the map's list of props stands, left of the tree.
const LIST_AT: [f32; 3] = [-6.0, 20.0, 0.0];

/// The viewer the session of this test is a shell over.
fn made_up_viewer(state: &AppState) -> MutexGuard<'_, Viewer> {
    super::viewer(&state.gta6.world)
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

/// Give the device the two models the world waits for, as the bridge does.
fn models_come(state: &mut AppState) {
    until(state, "the models waited for", |state| {
        let mut viewer = made_up_viewer(state);
        let selected = viewer.selected(&mut Vec::new());
        selected.is_some_and(|s| s.wanted.len() == 2)
    });
    let wanted = (made_up_viewer(state).selected(&mut Vec::new())).expect("a selection");
    for (_, model) in &wanted.wanted {
        let mut viewer = made_up_viewer(state);
        viewer.hold_shape(*model, cube());
        viewer.selected(&mut vec![(*model, Some(true))]);
    }
}

/// Where the selection the viewer holds draws the instances of the map's first entity.
fn tree_drawn_at(state: &AppState) -> Vec<[f32; 3]> {
    let selected = made_up_viewer(state).selected(&mut Vec::new());
    let instances = selected.iter().flat_map(|s| s.instances.iter());
    instances
        .filter(|i| i.node == (MAP, 0))
        .map(|i| [i.rows[0][3], i.rows[1][3], i.rows[2][3]])
        .collect()
}

/// The rows the selection the viewer holds draws the map's first entity by, where it draws it once.
fn tree_rows(state: &AppState) -> Option<[[f32; 4]; 3]> {
    let selected = made_up_viewer(state).selected(&mut Vec::new());
    let instances = selected.iter().flat_map(|s| s.instances.iter());
    let mut drawn = instances.filter(|i| i.node == (MAP, 0)).map(|i| i.rows);
    drawn.next().filter(|_| drawn.next().is_none())
}

fn tree_position(state: &AppState, doc: crate::state::DocumentId) -> Value {
    tree_member(state, doc, POSITION)
}

/// What the tree of the map's document holds as `member` of its first entity.
fn tree_member(state: &AppState, doc: crate::state::DocumentId, member: u32) -> Value {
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
    inst.get(&name(member)).expect("the member").clone()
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
    let mut made_up = made_up_map();
    made_up.prop_lists.push(StreamPropList {
        archetype_word: LAMP,
        archetype_name: 2,
        position: LIST_AT,
        lod_dist: 400.0,
        child_lod_dist: 0.0,
        instance_lod_dist: 400.0,
        lod_level: 5,
        flags: 0,
        num_children: 0,
        parent: None,
        batch_aabb: Aabb {
            min: [LIST_AT[0] - 1.0, LIST_AT[1] - 1.0, LIST_AT[2] - 1.0],
            max: [LIST_AT[0] + 1.0, LIST_AT[1] + 1.0, LIST_AT[2] + 1.0],
        },
        tints: Vec::new(),
        parent_instances: Vec::new(),
        instances: vec![[
            [1.0, 0.0, 0.0, LIST_AT[0]],
            [0.0, 1.0, 0.0, LIST_AT[1]],
            [0.0, 0.0, 1.0, LIST_AT[2]],
        ]],
    });
    let key = WorldKey {
        game: Game::GtaVI,
        install: install.clone(),
        options: Vec::new(),
    };
    let mut state = AppState::new();
    *made_up_viewer(&state) = Viewer {
        root: Some(install),
        world: Some(World::of_maps(
            Arc::clone(&index),
            Vec3::ZERO,
            1.0,
            vec![made_up.clone()],
        )),
        index: Some(Arc::clone(&index)),
        camera: camera(),
        ..Viewer::default()
    };
    let world = state.gta6.world.clone();
    state.world.hold(Box::new(Gta6Session::over(key, world)));
    assert!(state.world_is_of_documents());
    assert_eq!(state.world_edit_refused(), None, "no project is asked for");

    // The two models come to the device, and the tree is selected by a click.
    models_come(&mut state);
    until(&mut state, "the two entities drawn", |state| {
        tree_drawn_at(state) == [TREE_AT]
    });
    // A lamp of a list of props has no record of its own: its move is refused with that reason before any document is opened for it.
    let Picking::Picked(lamp) = click(&mut state, LIST_AT) else {
        panic!("the click on the lamp of the list picked nothing");
    };
    assert_eq!(lamp.name.place, 2, "the list, after the two entities");
    let open = state.documents.len();
    state.move_world_selection(Vec3::from(LIST_AT) + Vec3::Z);
    let said: Vec<String> = state.toasts.iter().map(|t| t.message.clone()).collect();
    assert!(
        said.iter()
            .any(|said| said.contains("has no record of its own")),
        "{said:?}"
    );
    assert_eq!(state.documents.len(), open, "and no document was opened");
    // Nothing is offered there: the reason the Selection section says, no manipulator, and Delete refused by the same reason.
    let refused = state.world_edit_refused();
    assert!(
        matches!(&refused, Some(NoWorldEdit::Said(why)) if why.contains("has no record of its own")),
        "{refused:?}"
    );
    let screen = or_world::gizmo::View {
        view_proj: camera().view_proj(ASPECT),
        origin: glam::Vec2::ZERO,
        size: glam::Vec2::new(1600.0, 900.0),
    };
    assert!(
        state.world_gizmo(&screen).is_none(),
        "handles at an instance of a list"
    );
    state.active_workspace = Workspace::World;
    (state.workspace_docks).reveal(Workspace::World, ids::WORLD_VIEW);
    let delete = commands::of(&state, Action::Delete).expect("a command of the table");
    let why = delete
        .enabled
        .expect_err("Delete is offered for an instance of a list");
    assert!(why.contains("has no record of its own"), "{why}");
    state.toasts.clear();
    state.delete_world_selection();
    let said: Vec<String> = state.toasts.iter().map(|t| t.message.clone()).collect();
    assert!(
        said.iter()
            .any(|said| said.contains("has no record of its own")),
        "{said:?}"
    );
    assert!(!state.world_removal_runs() && state.documents.len() == open);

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
    crate::state::gta6_map::keep_read(&state.gta6.world, &path, MapBody::Data(read));
    let mut meta = MetaDocument::empty();
    let mut read_tree = tree(&records);
    // ⚠ A height scale the tree states to more places than what is drawn holds: a move that wrote the drawn scale back would change it.
    let stated = Value::Float(f64::from(records[0].scale_z) + 1e-9);
    let Some(Value::Array(items)) = read_tree.get_mut(&name(ENTITIES)) else {
        panic!("entities")
    };
    let Value::Pointer(Some(first)) = &mut items[0] else {
        panic!("an entity")
    };
    first.set(name(SCALE_Z), stated.clone());
    meta.parsed.as_mut().expect("a tree").instance = read_tree;
    let doc = state.insert_document(path.clone(), DocPayload::Meta(meta), None, None);
    // ⚠ A document put in shows the screen of its kind and is the active one: the World screen is on show again with no document active, as when the map is opened behind it.
    state.active_workspace = crate::state::Workspace::World;
    state.active_document = None;

    let Picking::Picked(picked) = click(&mut state, TREE_AT) else {
        panic!("the click on the tree picked nothing");
    };
    assert_eq!(
        (picked.name.place, picked.position),
        (0, Vec3::from(TREE_AT))
    );
    assert_eq!(state.world_edit_refused(), None);
    assert!(
        state.world_gizmo(&screen).is_some(),
        "an entity has its handles"
    );

    // Moved three metres up: one step of its map's document, and the selection says where it stands at once.
    let up = [TREE_AT[0], TREE_AT[1], TREE_AT[2] + 3.0];
    state.move_world_selection(Vec3::from(up));
    assert_eq!(tree_position(&state, doc), Value::Vec3(up));
    assert_eq!(
        tree_member(&state, doc, SCALE_Z),
        stated,
        "a move sets the position alone"
    );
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
    // A second move made at once is a step of its own: its Undo leaves the first standing.
    let higher = [up[0], up[1], up[2] + 2.0];
    state.move_world_selection(Vec3::from(higher));
    assert_eq!(tree_position(&state, doc), Value::Vec3(higher));
    assert_eq!(state.undo(), Some(label.clone()));
    state.world_follows_the_documents();
    assert_eq!(tree_position(&state, doc), Value::Vec3(up));
    let session = state.world.session().expect("a session");
    assert_eq!(
        session
            .document_edits()
            .expect("document edits")
            .laid_documents()
            .len(),
        1,
        "the map is drawn from its document"
    );
    let now = session.picking();
    assert_eq!(
        now.picked().expect("still selected").position,
        Vec3::from(up)
    );

    // The next selection draws it there and nowhere else, with nothing read again and nothing written.
    until(&mut state, "the tree drawn where it was moved", |state| {
        tree_drawn_at(state) == [up]
    });
    assert!(matches!(click(&mut state, TREE_AT), Picking::Missed(_)));
    let Picking::Picked(moved) = click(&mut state, up) else {
        panic!("the click where the tree was moved picked nothing");
    };
    assert_eq!((moved.name.place, moved.position), (0, Vec3::from(up)));

    // The world gone, as while its index is built again, and the document changed meanwhile: it stays the one drawn, and nothing is said of it.
    made_up_viewer(&state).world = None;
    assert_eq!(state.undo(), Some(label.clone()));
    let said = state.toasts.iter().count();
    for _ in 0..2 {
        state.world.session().expect("a session").poll();
        state.world_follows_the_documents();
    }
    let last = state.toasts.iter().last().map(|t| t.message.clone());
    assert_eq!(state.toasts.iter().count(), said, "{last:?}");
    let session = state.world.session().expect("a session");
    assert_eq!(
        session
            .document_edits()
            .expect("document edits")
            .laid_documents()
            .len(),
        1,
        "and is not forgotten"
    );
    state.redo();
    // Another world in its place, the viewer counting no restart, as an index built again leaves it: the map is laid over that one.
    {
        let mut viewer = made_up_viewer(&state);
        let maps = vec![made_up.clone()];
        viewer.world = Some(World::of_maps(Arc::clone(&index), Vec3::ZERO, 1.0, maps));
        (viewer.world_restarts, viewer.sent) = (0, None);
    }
    state.world.session().expect("a session").poll();
    state.world_follows_the_documents();
    models_come(&mut state);
    until(
        &mut state,
        "the tree drawn where it was moved, in the new world",
        |state| tree_drawn_at(state) == [up],
    );
    let Picking::Picked(_) = click(&mut state, up) else {
        panic!("the click in the new world picked nothing");
    };

    // This document was put in by hand and is no body of an archive, so nothing can be taken out of it: Delete says so and changes nothing.
    state.delete_world_selection();
    assert!(state
        .toasts
        .iter()
        .any(|t| t.message.contains("metadata did not read")));
    assert!(!state.world_removal_runs());
    assert_eq!(history(&state), Some(label.clone()));
    assert_eq!(tree_position(&state, doc), Value::Vec3(up));
    // Edit ▸ Delete, with the World view the panel last clicked, is offered for an entity.
    (state.workspace_docks).reveal(Workspace::World, ids::WORLD_VIEW);
    let delete = commands::of(&state, Action::Delete).expect("a command of the table");
    assert_eq!(delete.enabled, Ok(()));
    // The tools are the commands of the World view here too, as the keys a person bound them to choose them.
    let turn = commands::of(&state, Action::WorldToolTurn).expect("a command of the table");
    assert_eq!(turn.enabled, Ok(()));
    commands::run_action(&mut state, &egui::Context::default(), Action::WorldToolTurn);
    assert_eq!(state.workbench.maps.world_tool.mode, Mode::Rotate);
    // The copy stays GTA V's: this screen adds nothing.
    let copy = commands::of(&state, Action::WorldDuplicate).expect("a command of the table");
    assert!(copy.enabled.is_err());

    // Undo, which on this screen is that document's, puts it back: in the tree, in the selection and in what is drawn.
    assert_eq!(state.undo(), Some(label));
    state.world_follows_the_documents();
    assert_eq!(tree_position(&state, doc), Value::Vec3(TREE_AT));
    let back = state.world.session().expect("a session").picking();
    assert_eq!(
        back.picked().expect("still selected").position,
        Vec3::from(TREE_AT)
    );
    until(&mut state, "the tree drawn where it stood", |state| {
        tree_drawn_at(state) == [TREE_AT]
    });

    // Its document closed, the map is drawn as the build has it and no document is followed.
    state.redo();
    state.world_follows_the_documents();
    until(
        &mut state,
        "the tree drawn where it was moved again",
        |state| tree_drawn_at(state) == [up],
    );
    let revision = match state.document(doc).map(|d| &d.payload) {
        Some(DocPayload::Meta(meta)) => meta.revision(),
        _ => panic!("the map's document"),
    };
    // Turned a quarter about z where it stands: the tree holds the conjugate of the turn of the model, the position and the scales stay, and the model's x axis is drawn along y.
    let quarter = glam::Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    state.turn_world_selection(Vec3::from(up), quarter);
    let q = quarter.normalize();
    let stored = Value::Vec4([-q.x, -q.y, -q.z, q.w]);
    assert_eq!(tree_member(&state, doc, ROTATION), stored);
    assert_eq!(tree_position(&state, doc), Value::Vec3(up));
    assert_eq!(tree_member(&state, doc, SCALE_Z), stated);
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
    until(&mut state, "the tree drawn turned", |state| {
        tree_rows(state).is_some_and(|rows| near(rows[1][0], 1.0) && near(rows[0][1], -1.0))
    });

    // Scaled twice across and three times up: the two scales alone change, and it is drawn so along its turned axes.
    state.scale_world_selection(2.0, 3.0);
    assert_eq!(tree_member(&state, doc, SCALE_XY), Value::Float(2.0));
    assert_eq!(tree_member(&state, doc, SCALE_Z), Value::Float(3.0));
    assert_eq!(tree_member(&state, doc, ROTATION), stored);
    assert_eq!(history(&state), Some(format!("Scaled 0x{TREE:016X}")));
    until(&mut state, "the tree drawn scaled", |state| {
        tree_rows(state).is_some_and(|rows| {
            near(rows[1][0], 2.0) && near(rows[0][1], -2.0) && near(rows[2][2], 3.0)
        })
    });

    // A place and a scale typed before one Enter are one step of the document that holds both: the turn, which nobody typed, stays, and one Undo takes both back.
    state.place_world_selection(TypedPose {
        position: Some(Vec3::from(TREE_AT)),
        rotation: None,
        scale: Some((1.5, 2.5)),
    });
    assert_eq!(tree_position(&state, doc), Value::Vec3(TREE_AT));
    assert_eq!(tree_member(&state, doc, SCALE_XY), Value::Float(1.5));
    assert_eq!(tree_member(&state, doc, SCALE_Z), Value::Float(2.5));
    assert_eq!(tree_member(&state, doc, ROTATION), stored);
    let both = format!("Moved and scaled 0x{TREE:016X}");
    assert_eq!(history(&state), Some(both.clone()));
    assert_eq!(state.undo(), Some(both));
    state.world_follows_the_documents();
    assert_eq!(tree_position(&state, doc), Value::Vec3(up));
    assert_eq!(tree_member(&state, doc, SCALE_XY), Value::Float(2.0));
    assert_eq!(tree_member(&state, doc, SCALE_Z), Value::Float(3.0));

    state.close_document(doc);
    state.answer_close(crate::state::CloseAnswer::DontSave);
    assert!(state.document(doc).is_none(), "closed, its edit given up");

    // Opened again and edited to the same revision on another screen before this one is drawn: it is another tree, and it is the one drawn.
    let aside = [TREE_AT[0], TREE_AT[1], TREE_AT[2] - 4.0];
    let mut moved = records.clone();
    moved[0].position = aside;
    let mut meta = MetaDocument::empty();
    let parsed = meta.parsed.as_mut().expect("a tree");
    (parsed.instance, parsed.revision) = (tree(&moved), revision);
    let again = state.insert_document(path.clone(), DocPayload::Meta(meta), None, None);
    state.active_workspace = crate::state::Workspace::World;
    state.active_document = None;
    state.world_follows_the_documents();
    until(
        &mut state,
        "the tree drawn as the other document has it",
        |state| tree_drawn_at(state) == [aside],
    );

    state.close_document(again);
    state.answer_close(crate::state::CloseAnswer::DontSave);
    assert!(state.document(again).is_none(), "closed");
    state.world_follows_the_documents();
    let session = state.world.session().expect("a session");
    assert!(session
        .document_edits()
        .expect("document edits")
        .laid_documents()
        .is_empty());
}
