//! What the first edits of the GTA VI World screen left out, on a world of three map bodies built by hand and stored in an archive
//! built here under a synthetic key: an entity taken out across the maps that name its map, as one step of Undo; a drag drawn
//! while it runs; and whether the changed map still fits its archive, said when the change is made.
//!
//! ⚠ The maps are real bodies (`or_world_gta6::edit::entities::made_up`), so the removal, the documents and the streamer read
//! the same bytes; the two maps the removal renumbers are open as no document, and its worker reads them from the archive.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

use glam::{Vec2, Vec3};
use or_io::container::rpf::gta6_container_write::Rpf9NewBody;
use or_io::container::rpf::{
    read_rpf9_body, write_rpf9_resource, Gta6Mount, Rpf9Sections, RPF9_SLOT,
};
use or_io::gta6::hash::name_hash64;
use or_io::gta6::map::{MapBody, MapData};
use or_world::gizmo::{Axis, Handle, View};
use or_world_gta6::edit::entities::made_up::{entity, in_map, lod_entity, map_of, CHILD, MAP};
use or_world_gta6::index::tests_support::index_with;
use or_world_gta6::index::MapRow;

use super::pick::{cube, pixel_of, ASPECT};
use super::stream::World;
use super::Viewer;
use crate::state::gta6_map::opened_map;
use crate::state::prefs::Game;
use crate::state::rpf9_scan::{body_path, View as BodyView};
use crate::state::rpf_archive_open::tree_verbs::tests::{archive_of, synthetic_keys};
use crate::state::world_session::gta6::Gta6Session;
use crate::state::world_session::{ray_through, Picking, WorldKey};
use crate::state::Workspace;
use crate::state::{AppState, DocPayload, ToastType, WorldFit};

/// The map the parent of the first entity of [`MAP`] lies in.
const PARENT: u32 = 0x3333_0001;
/// `LODTYPES_DEPTH_HD` and `LODTYPES_DEPTH_ORPHANHD`.
const HD: u8 = 0;
/// Where the camera stands: at the height of the entities, off the line they stand along.
const EYE: Vec3 = Vec3::new(0.5, 0.0, -3.0);
/// The size of the view the manipulator is drawn in, in points.
const SIZE: Vec2 = Vec2::new(1600.0, 900.0);

use crate::state::gta6::world::WorldSession;

/// The viewer the sessions of these tests are a shell over.
fn made_up_viewer(world: &WorldSession) -> MutexGuard<'_, Viewer> {
    super::viewer(world)
}

/// Where a hand-built entity of seed `seed` stands.
fn at(seed: u32) -> [f32; 3] {
    [seed as f32, 2.0 * seed as f32, -3.0]
}

/// The word a hand-built entity of seed `seed` names its archetype by.
fn word(seed: u32) -> u64 {
    u64::from(seed) << 32 | 0xB1
}

/// A world of three maps in one archive, and the app that shows it.
struct Fixture {
    state: AppState,
    world: WorldSession,
    /// The document path of each map's body: the map, the map that names it, and its first entity's parent map.
    map: PathBuf,
    child: PathBuf,
    parent: PathBuf,
    _dir: tempfile::TempDir,
}

/// The sections of the body a document path names, as its archive holds them.
fn stored(path: &Path) -> Rpf9Sections {
    let (archive, offset) = crate::state::rpf9_scan::scanned_body(path).expect("a body's path");
    let file = std::fs::File::open(archive).expect("the archive");
    let (find, bytes) = read_rpf9_body(&file, offset, u64::MAX).expect("the body reads");
    Rpf9Sections::of(&find, &bytes).expect("a resource")
}

fn fixture() -> Fixture {
    fixture_of(PathBuf::from("a-build"))
}

/// [`fixture`], its session of the build at `install`.
fn fixture_of(install: PathBuf) -> Fixture {
    let dir = tempfile::tempdir().expect("a scratch folder");
    // The map: a child of the parent map's entity; a parent with its child after it; a parent whose child is in the child map.
    let bodies = [
        (
            "maps/map.ymap",
            MAP,
            map_of(
                MAP,
                &[PARENT],
                &[
                    entity(1, HD, 0),
                    in_map(2, 1, -1, 1),
                    in_map(3, HD, 1, 0),
                    lod_entity(4, 1),
                ],
            ),
        ),
        (
            "maps/child.ymap",
            CHILD,
            map_of(CHILD, &[MAP], &[entity(5, HD, 3)]),
        ),
        (
            "maps/parent.ymap",
            PARENT,
            map_of(PARENT, &[], &[lod_entity(9, 2)]),
        ),
    ];
    let entries = bodies.iter().map(|(name, _, sections)| {
        let loose = write_rpf9_resource(sections).expect("a loose resource");
        let body = Rpf9NewBody::Resource {
            type_code: 0x02,
            loose,
        };
        (name.to_string(), body)
    });
    let archive = archive_of(dir.path(), entries.collect());
    let bytes = std::fs::read(&archive).expect("the archive");
    let keys = synthetic_keys().expect("the synthetic snapshot parses");
    let mount = Gta6Mount::open_root(&mut Cursor::new(&bytes), &keys).expect("the archive opens");
    let offset_of = |name: &str| {
        let named =
            |e: &&or_io::container::rpf::Gta6Entry| e.name64 == name_hash64(name.as_bytes());
        let entry = mount.archive.entries.iter().find(named).expect("the entry");
        mount.absolute_start(entry).expect("a start") + RPF9_SLOT
    };
    let (mut rows, mut maps, mut paths) = (Vec::new(), Vec::new(), Vec::new());
    for (k, (name, map, sections)) in bodies.iter().enumerate() {
        let mut row: MapRow = bytemuck::Zeroable::zeroed();
        (row.name, row.offset, row.modes) = (*map, offset_of(name), 1);
        // The parent names of the index: the map's parent map, then the child's.
        (row.parents_from, row.parents_len) = match k {
            0 => (0, 1),
            1 => (1, 1),
            _ => (0, 0),
        };
        row.boxes = [
            -100.0, -200.0, -30.0, 100.0, 200.0, 30.0, -10.0, -20.0, -3.0, 10.0, 20.0, 3.0,
        ];
        paths.push(body_path(&archive, row.offset, BodyView::Headerless));
        rows.push(row);
        let streamed =
            or_io::gta6::map::stream::open(&sections.virtual_section, &sections.physical);
        maps.push(streamed.expect("the streamer reads the body"));
    }
    let archetypes: Vec<(u64, f32, Option<u64>)> = [1, 2, 3, 4, 5, 9]
        .map(|seed| (word(seed), 400.0, Some(0x1000 * u64::from(seed))))
        .to_vec();
    let index = Arc::new(index_with(
        vec![archive],
        &archetypes,
        rows,
        vec![PARENT, MAP],
    ));
    let mut camera = super::pick::camera();
    camera.position = EYE;
    let world = WorldSession::default();
    *made_up_viewer(&world) = Viewer {
        root: Some(install.clone()),
        world: Some(World::of_maps(Arc::clone(&index), EYE, 1.0, maps)),
        index: Some(index),
        camera,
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
        .hold(Box::new(Gta6Session::over(key, world.clone())));
    state.active_workspace = Workspace::World;
    let [map, child, parent] = <[PathBuf; 3]>::try_from(paths).expect("three maps");
    // Every plan of a save finds the synthetic keys.
    state.world_fit_is_asked_with(&map, synthetic_keys);
    Fixture {
        state,
        world,
        map,
        child,
        parent,
        _dir: dir,
    }
}

/// Where the selection the viewer holds draws the node `place` of the map named `map`: `None` where it draws it nowhere, or at two places.
// ⚠ A node is listed once for each chunk that may draw it, so the same place twice is one place.
fn drawn_at(world: &WorldSession, map: u32, place: u32) -> Option<[f32; 3]> {
    let selected = made_up_viewer(world).selected(&mut Vec::new());
    let instances = selected.iter().flat_map(|s| s.instances.iter());
    let mut places = instances
        .filter(|i| i.node == (map, place))
        .map(|i| [i.rows[0][3], i.rows[1][3], i.rows[2][3]]);
    let first = places.next()?;
    places.all(|other| other == first).then_some(first)
}

/// Poll the session, the removal and the manipulator, giving the device each model the world waits for, until `done` says so.
fn until(
    state: &mut AppState,
    world: &WorldSession,
    what: &str,
    done: impl Fn(&mut AppState) -> bool,
) {
    let limit = Instant::now() + Duration::from_secs(25);
    loop {
        state.world.session().expect("a session").poll();
        state.poll_world_removal();
        state.world_follows_the_documents();
        state.world_tool_settles();
        let wanted = made_up_viewer(world).selected(&mut Vec::new());
        for (_, model) in wanted.iter().flat_map(|s| s.wanted.iter()) {
            let mut viewer = made_up_viewer(world);
            viewer.hold_shape(*model, cube());
            viewer.selected(&mut vec![(*model, Some(true))]);
        }
        if done(state) {
            return;
        }
        let errors: Vec<String> = (state.toasts.iter())
            .filter(|t| t.toast_type == ToastType::Error)
            .map(|t| t.message.clone())
            .collect();
        assert!(
            Instant::now() < limit,
            "{what} did not come; errors {errors:?}"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Click the view at the place `at` is drawn, and what the click came to once it is answered.
fn click(state: &mut AppState, world: &WorldSession, at: [f32; 3]) -> Picking {
    let session = state.world.session().expect("a session");
    let (across, down) = pixel_of(&session.camera(), at);
    let ray = ray_through(&session.camera(), ASPECT, across, down).expect("a ray");
    session.click(ray);
    until(state, world, "the answer of a click", |state| {
        !state.world.session().expect("a session").pick_pending()
    });
    state.world.session().expect("a session").picking()
}

/// The map the body of the document at `path` reads to, as the document holds it now.
fn held(state: &AppState, path: &Path) -> MapData {
    match opened_map(&state.gta6.world, path)
        .expect("the map is open")
        .as_deref()
    {
        Ok(MapBody::Data(map)) => map.clone(),
        _ => panic!("no map data at {}", path.display()),
    }
}

/// The sections the document at `path` writes back now, and what its history can undo.
fn written(state: &AppState, path: &Path) -> (Rpf9Sections, Option<String>) {
    let doc = state.meta_document_at(path).expect("the map's document");
    let document = state.document(doc).expect("the document");
    let DocPayload::Meta(meta) = &document.payload else {
        panic!("a map's document")
    };
    let sections = meta.headerless_sections().expect("a headerless body");
    (
        sections.expect("it writes back"),
        document.history.undo_label().map(str::to_owned),
    )
}

fn errors(state: &AppState) -> Vec<String> {
    (state.toasts.iter())
        .filter(|t| t.toast_type == ToastType::Error)
        .map(|t| t.message.clone())
        .collect()
}

/// Wait for the plan of the save of the map last changed, and what it came to.
fn fit(state: &mut AppState) -> WorldFit {
    let limit = Instant::now() + Duration::from_secs(25);
    loop {
        match state.world_fit() {
            Some(WorldFit::Asked) | None => {}
            Some(fit) => return fit,
        }
        assert!(Instant::now() < limit, "the plan of the save did not end");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn an_entity_taken_out_from_the_world_screen_renumbers_each_map_that_names_its_map_as_one_step_of_undo(
) {
    let _serial = crate::ui::theme::serial();
    let _english = crate::i18n::pin("en");
    let Fixture {
        mut state,
        world,
        map,
        child,
        parent,
        _dir,
    } = fixture();
    let stored = [&map, &child, &parent].map(|path| stored(path));
    until(&mut state, &world, "the first entity drawn", |_| {
        drawn_at(&world, MAP, 0) == Some(at(1))
    });
    let Picking::Picked(picked) = click(&mut state, &world, at(1)) else {
        panic!("the click on the first entity picked nothing");
    };
    assert_eq!((picked.name.place, picked.position), (0, Vec3::from(at(1))));
    assert_eq!(state.documents.len(), 0, "no document is open yet");

    // Delete: the index names the two other maps, a worker reads them from the archive, and each takes the removal.
    state.delete_world_selection();
    assert_eq!(errors(&state), Vec::<String>::new());
    // ⚠ A worker that has ended and is not yet polled no longer runs, so the job itself is what is asked for.
    assert!(state.workbench.maps.gta6.world_removal.is_some() || state.documents.len() == 3);
    until(&mut state, &world, "the removal", |state| {
        !state.world_removal_runs() && state.workbench.maps.gta6.world_removal.is_none()
    });
    assert_eq!(errors(&state), Vec::<String>::new());
    assert_eq!(state.documents.len(), 3, "the map and the two it renumbers");
    let removed = Some("Removed entity 0".to_owned());
    for (path, was) in [&map, &child, &parent].into_iter().zip(&stored) {
        let (now, undo) = written(&state, path);
        assert_eq!(undo, removed, "{}", path.display());
        assert_ne!(
            now.virtual_section,
            was.virtual_section,
            "{}",
            path.display()
        );
    }
    // The map lost its first entity, the child names the same entity one place lower, and the parent counts one child fewer.
    assert_eq!(held(&state, &map).entities.len(), 3);
    assert_eq!(held(&state, &map).entities[0].position, at(2));
    assert_eq!(held(&state, &child).entities[0].parent_index, 2);
    assert_eq!(held(&state, &parent).entities[0].num_children, 1);
    // One group of three steps, nothing selected, and the world draws each of the three from its document.
    assert_eq!(state.workbench.maps.gta6.world_groups.len(), 1);
    assert_eq!(state.workbench.maps.gta6.world_groups[0].len(), 3);
    let session = state.world.session().expect("a session");
    assert!(matches!(session.picking(), Picking::Nothing));
    assert_eq!(
        session
            .document_edits()
            .expect("document edits")
            .laid_documents()
            .len(),
        3
    );
    let bodies = made_up_viewer(&world).world().expect("a world").bodies();
    assert_eq!(bodies.read(MAP).expect("the map").entities.len(), 3);
    let named = bodies.read(CHILD).expect("the child").entities[0].parent;
    assert_eq!(named.map(|parent| parent.index), Some(2), "{named:?}");
    until(
        &mut state,
        &world,
        "the world drawn without the entity",
        |_| {
            let gone = (0..4).all(|place| drawn_at(&world, MAP, place) != Some(at(1)));
            gone && drawn_at(&world, MAP, 1) == Some(at(3))
        },
    );
    // Said when it is made: the body shrank, so only a rebuilt archive holds it.
    let WorldFit::Rebuilt(why) = fit(&mut state) else {
        panic!("a map that lost an entity fits its place");
    };
    assert!(!why.is_empty());

    // One Undo, on the World screen, takes all three back: every byte of each, and the entity drawn again.
    assert_eq!(state.world_edited_document(), state.meta_document_at(&map));
    assert_eq!(state.undo(), removed);
    assert_eq!(errors(&state), Vec::<String>::new());
    for (path, was) in [&map, &child, &parent].into_iter().zip(&stored) {
        let (now, undo) = written(&state, path);
        assert_eq!(undo, None, "{}", path.display());
        assert_eq!(
            now.virtual_section,
            was.virtual_section,
            "{}",
            path.display()
        );
        assert_eq!(now.physical, was.physical, "{}", path.display());
    }
    assert_eq!(held(&state, &map).entities.len(), 4);
    assert_eq!(held(&state, &child).entities[0].parent_index, 3);
    assert_eq!(held(&state, &parent).entities[0].num_children, 2);
    until(&mut state, &world, "the entity drawn again", |_| {
        drawn_at(&world, MAP, 0) == Some(at(1)) && drawn_at(&world, MAP, 2) == Some(at(3))
    });
    // Nothing is left to save, so nothing is said of a fit.
    assert_eq!(fit(&mut state), WorldFit::Unedited);

    // One Redo takes it out of all three again; an Undo asked of the child's document alone takes the others with it.
    assert_eq!(state.redo(), removed);
    assert_eq!(held(&state, &map).entities.len(), 3);
    assert_eq!(held(&state, &child).entities[0].parent_index, 2);
    assert_eq!(held(&state, &parent).entities[0].num_children, 1);
    let other = state
        .meta_document_at(&child)
        .expect("the child's document");
    assert_eq!(
        state.step(other, crate::state::EditDirection::Undo),
        removed
    );
    assert_eq!(held(&state, &map).entities.len(), 4);
    assert_eq!(held(&state, &parent).entities[0].num_children, 2);
    assert_eq!(errors(&state), Vec::<String>::new());

    // A move keeps the body's length: it fits, and a patched copy holds it.
    until(&mut state, &world, "the entity drawn once more", |_| {
        drawn_at(&world, MAP, 0) == Some(at(1))
    });
    let Picking::Picked(_) = click(&mut state, &world, at(1)) else {
        panic!("the click on the entity put back picked nothing");
    };
    let up = Vec3::from(at(1)) + Vec3::Z;
    state.move_world_selection(up);
    assert_eq!(errors(&state), Vec::<String>::new());
    assert_eq!(held(&state, &map).entities.len(), 4);
    assert_eq!(fit(&mut state), WorldFit::Patched);
    until(
        &mut state,
        &world,
        "the entity drawn where it was moved",
        |_| drawn_at(&world, MAP, 0) == Some(up.to_array()),
    );
}

#[test]
fn a_drag_of_a_handle_draws_the_picked_entity_under_the_pointer_and_is_one_step_at_release() {
    let _serial = crate::ui::theme::serial();
    let _english = crate::i18n::pin("en");
    let Fixture {
        mut state,
        world,
        map,
        _dir,
        ..
    } = fixture();
    until(&mut state, &world, "the first entity drawn", |_| {
        drawn_at(&world, MAP, 0) == Some(at(1))
    });
    let Picking::Picked(_) = click(&mut state, &world, at(1)) else {
        panic!("the click on the first entity picked nothing");
    };
    let camera = state.world.session().expect("a session").camera();
    let screen = View {
        view_proj: camera.view_proj(SIZE.x / SIZE.y),
        origin: Vec2::ZERO,
        size: SIZE,
    };
    let gizmo = state.world_gizmo(&screen).expect("the manipulator");
    let up = Axis::Z.direction();
    let from = (screen.project(gizmo.origin + up * gizmo.reach * 0.6)).expect("in view");
    let to = (screen.project(gizmo.origin + up * gizmo.reach * 1.1)).expect("in view");
    assert_eq!(gizmo.pick(&screen, from), Some(Handle::Axis(Axis::Z)));
    let stood = Vec3::from(at(1));

    // While the button is held the entity is drawn up the axis, and nothing is changed: no document, no step.
    assert!(state.world_drag_begins(&screen, from));
    state.world_drag_moves(&screen, to);
    let dragged = (state.workbench.maps.world_tool.dragged_to()).expect("a drag under way");
    assert!(dragged.position.z > stood.z + 0.1, "{dragged:?}");
    let (_, shift) = made_up_viewer(&world)
        .picked_shift
        .expect("the drag is drawn");
    assert!(shift.transform_point3(stood).distance(dragged.position) < 1e-3);
    assert_eq!(state.documents.len(), 0);

    // Escape gives it up: the shift ends, and nothing was changed.
    assert!(state.world_drag_given_up());
    assert_eq!(made_up_viewer(&world).picked_shift, None);
    assert_eq!(state.documents.len(), 0);

    // Dragged again and let go: one step of the map's document, and the shift stands until the selection draws it there itself.
    assert!(state.world_drag_begins(&screen, from));
    state.world_drag_moves(&screen, to);
    state.world_drag_ends();
    assert_eq!(errors(&state), Vec::<String>::new());
    let (_, undo) = written(&state, &map);
    assert_eq!(undo, Some(format!("Moved 0x{:016X}", word(1))));
    assert_eq!(held(&state, &map).entities.len(), 4);
    let doc = state.meta_document_at(&map).expect("the map's document");
    assert_eq!(state.document(doc).expect("it").history.done().len(), 1);
    assert!(
        made_up_viewer(&world).picked_shift.is_some(),
        "the entity would be drawn where it stood until the map is read again"
    );
    until(
        &mut state,
        &world,
        "the entity drawn where it was dragged",
        |_| {
            let drawn = drawn_at(&world, MAP, 0);
            drawn.is_some_and(|at| Vec3::from(at).distance(dragged.position) < 1e-3)
        },
    );
    until(&mut state, &world, "the shift of the drag ended", |_| {
        made_up_viewer(&world).picked_shift.is_none()
    });
    assert_eq!(state.undo(), undo);
}

#[test]
fn the_key_of_delete_pressed_while_gta_vis_view_holds_the_keyboard_takes_out_what_is_selected() {
    use super::keys::{frame, showing, OVER_THE_VIEW};
    use crate::state::tests::support::world::{button, key, moved};

    let _serial = crate::ui::theme::serial();
    let _english = crate::i18n::pin("en");
    // The build's folder stands, so the view keeps the session of it that this test made.
    let build = tempfile::tempdir().expect("a scratch folder");
    let Fixture {
        state: mut made,
        world,
        map,
        _dir,
        ..
    } = fixture_of(build.path().to_path_buf());
    let mut state = showing(build.path());
    state.world = std::mem::take(&mut made.world);
    state.world_fit_is_asked_with(&map, synthetic_keys);
    until(&mut state, &world, "the first entity drawn", |_| {
        drawn_at(&world, MAP, 0) == Some(at(1))
    });
    let Picking::Picked(_) = click(&mut state, &world, at(1)) else {
        panic!("the click on the first entity picked nothing");
    };
    let (ctx, mut text) = (egui::Context::default(), String::new());
    frame(&ctx, &mut state, &mut text, vec![moved(OVER_THE_VIEW)]);
    let picked = |state: &mut AppState| {
        let session = state.world.session().expect("the session the view kept");
        session.picking().picked().is_some()
    };
    assert!(
        picked(&mut state),
        "the view kept the session of its install"
    );

    // With the pointer over the view and the keyboard not the view's, the key is not read.
    frame(&ctx, &mut state, &mut text, vec![key(egui::Key::Delete)]);
    assert!(!state.world_removal_runs() && state.documents.is_empty());
    // A click gives the view the keyboard; this view holds no index of its own, so the click picks nothing else.
    frame(
        &ctx,
        &mut state,
        &mut text,
        vec![button(OVER_THE_VIEW, true)],
    );
    frame(
        &ctx,
        &mut state,
        &mut text,
        vec![button(OVER_THE_VIEW, false)],
    );
    assert!(picked(&mut state));
    frame(&ctx, &mut state, &mut text, vec![key(egui::Key::Delete)]);
    assert_eq!(errors(&state), Vec::<String>::new());
    until(&mut state, &world, "the removal", |state| {
        !state.world_removal_runs() && state.workbench.maps.gta6.world_removal.is_none()
    });
    assert_eq!(errors(&state), Vec::<String>::new());
    assert_eq!(
        held(&state, &map).entities.len(),
        3,
        "Delete's key took nothing out"
    );
    assert!(!picked(&mut state));
}

#[test]
fn a_change_of_a_map_whose_document_writes_back_as_no_body_is_refused_when_it_is_asked_for() {
    use or_io::meta::Value;
    use or_world_gta6::edit::{name, ENTITIES};

    let _serial = crate::ui::theme::serial();
    let _english = crate::i18n::pin("en");
    let Fixture {
        mut state,
        world,
        map,
        _dir,
        ..
    } = fixture();
    until(&mut state, &world, "the first entity drawn", |_| {
        drawn_at(&world, MAP, 0) == Some(at(1))
    });
    let Picking::Picked(_) = click(&mut state, &world, at(1)) else {
        panic!("the click on the first entity picked nothing");
    };
    let up = Vec3::from(at(1)) + Vec3::Z;
    state.move_world_selection(up);
    assert_eq!(errors(&state), Vec::<String>::new());
    let doc = state.meta_document_at(&map).expect("the map's document");
    let steps = |state: &AppState| state.document(doc).expect("it").history.done().len();
    assert_eq!(steps(&state), 1);

    // The tree gains what no entity record is, as an edit of another screen could leave it: no body is written of it.
    let Some(DocPayload::Meta(meta)) = state.document_mut(doc).map(|d| &mut d.payload) else {
        panic!("a map's document")
    };
    let tree = &mut meta.parsed.as_mut().expect("a tree").instance;
    let Some(Value::Array(items)) = tree.get_mut(&name(ENTITIES)) else {
        panic!("entities")
    };
    items.push(Value::Bool(true));
    assert!(matches!(meta.headerless_sections(), Some(Err(_))));

    state.move_world_selection(up + Vec3::Z);
    let refused = errors(&state);
    assert!(
        refused
            .iter()
            .any(|why| why.contains("is written back as no body")),
        "{refused:?}"
    );
    assert_eq!(steps(&state), 1, "the change was made, to be lost at Save");
}

/// Wait, polling nothing, until the worker of the removal under way has read its maps.
fn read_ends(state: &AppState) {
    let limit = Instant::now() + Duration::from_secs(25);
    while state.world_removal_runs() {
        assert!(Instant::now() < limit, "the removal's worker did not end");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(state.workbench.maps.gta6.world_removal.is_some());
}

#[test]
fn a_removal_one_of_its_maps_cannot_take_is_made_in_none_of_them() {
    let _serial = crate::ui::theme::serial();
    let _english = crate::i18n::pin("en");
    let Fixture {
        mut state,
        world,
        map,
        child,
        parent,
        _dir,
    } = fixture();
    until(&mut state, &world, "the first entity drawn", |_| {
        drawn_at(&world, MAP, 0) == Some(at(1))
    });
    let Picking::Picked(_) = click(&mut state, &world, at(1)) else {
        panic!("the click on the first entity picked nothing");
    };
    // Both maps the removal renumbers are open, the parent's first: it is the first to take its step.
    let parent_sections = stored(&parent);
    (state.open_linked_map(&parent, &parent_sections)).expect("the parent's document");
    let child_sections = stored(&child);
    let lost = (state.open_linked_map(&child, &child_sections)).expect("the child's document");
    state.delete_world_selection();
    assert_eq!(errors(&state), Vec::<String>::new());
    read_ends(&state);
    // The child's document loses its tree while the maps were read, with no change its revision counts.
    let Some(DocPayload::Meta(meta)) = state.document_mut(lost).map(|d| &mut d.payload) else {
        panic!("a map's document")
    };
    meta.parsed = None;
    state.poll_world_removal();
    assert_eq!(errors(&state).len(), 1, "{:?}", errors(&state));
    for path in [&map, &parent] {
        let (_, undo) = written(&state, path);
        assert_eq!(undo, None, "a step was left in {}", path.display());
    }
    assert!(state.workbench.maps.gta6.world_groups.is_empty());
    assert_eq!(held(&state, &map).entities.len(), 4);
    assert_eq!(held(&state, &parent).entities[0].num_children, 2);
}

#[test]
fn a_map_opened_as_another_body_while_a_removal_read_it_keeps_what_its_document_holds() {
    let _serial = crate::ui::theme::serial();
    let _english = crate::i18n::pin("en");
    let Fixture {
        mut state,
        world,
        map,
        child,
        _dir,
        ..
    } = fixture();
    until(&mut state, &world, "the first entity drawn", |_| {
        drawn_at(&world, MAP, 0) == Some(at(1))
    });
    let Picking::Picked(_) = click(&mut state, &world, at(1)) else {
        panic!("the click on the first entity picked nothing");
    };
    state.delete_world_selection();
    assert_eq!(errors(&state), Vec::<String>::new());
    read_ends(&state);
    // The child's map is opened meanwhile, holding another entity than the body the worker read.
    let other = map_of(CHILD, &[MAP], &[entity(6, HD, 3)]);
    (state.open_linked_map(&child, &other)).expect("the child's document");
    state.poll_world_removal();
    let refused = errors(&state);
    assert!(
        refused.iter().any(|why| why.contains("changed or closed")),
        "{refused:?}"
    );
    let (now, undo) = written(&state, &child);
    assert_eq!(undo, None);
    assert_eq!(now.virtual_section, other.virtual_section);
    assert_eq!(written(&state, &map).1, None);
    assert_eq!(held(&state, &map).entities.len(), 4);
}

#[test]
fn a_changed_map_whose_save_cannot_be_planned_says_so_and_not_that_nothing_is_to_save() {
    use or_io::meta::Value;
    use or_world_gta6::edit::{name, ENTITIES};

    let _serial = crate::ui::theme::serial();
    let _english = crate::i18n::pin("en");
    let Fixture {
        mut state,
        world,
        map,
        _dir,
        ..
    } = fixture();
    until(&mut state, &world, "the first entity drawn", |_| {
        drawn_at(&world, MAP, 0) == Some(at(1))
    });
    let Picking::Picked(_) = click(&mut state, &world, at(1)) else {
        panic!("the click on the first entity picked nothing");
    };
    state.move_world_selection(Vec3::from(at(1)) + Vec3::Z);
    assert_eq!(errors(&state), Vec::<String>::new());
    assert_eq!(fit(&mut state), WorldFit::Patched);
    // The tree gains what no entity record is, as an edit of another screen could leave it: no body is written of it.
    let doc = state.meta_document_at(&map).expect("the map's document");
    let Some(DocPayload::Meta(meta)) = state.document_mut(doc).map(|d| &mut d.payload) else {
        panic!("a map's document")
    };
    let tree = &mut meta.parsed.as_mut().expect("a tree").instance;
    let Some(Value::Array(items)) = tree.get_mut(&name(ENTITIES)) else {
        panic!("entities")
    };
    items.push(Value::Bool(true));
    state.world_fit_is_asked(&map);
    let known = fit(&mut state);
    assert!(matches!(known, WorldFit::Unknown(_)), "{known:?}");
}

#[test]
fn what_is_selected_is_changed_and_taken_out_only_where_its_maps_document_holds_it_at_its_place() {
    let _serial = crate::ui::theme::serial();
    let _english = crate::i18n::pin("en");
    let Fixture {
        mut state,
        world,
        map,
        _dir,
        ..
    } = fixture();
    until(&mut state, &world, "the first entity drawn", |_| {
        drawn_at(&world, MAP, 0) == Some(at(1))
    });
    let Picking::Picked(_) = click(&mut state, &world, at(1)) else {
        panic!("the click on the first entity picked nothing");
    };
    // The map's document, as another screen left it and the world does not draw it: another entity stands first.
    let other = map_of(
        MAP,
        &[PARENT],
        &[
            entity(7, HD, 0),
            in_map(2, 1, -1, 1),
            in_map(3, HD, 1, 0),
            lod_entity(4, 1),
        ],
    );
    (state.open_linked_map(&map, &other)).expect("the map's document");
    let not_it = |state: &AppState| {
        let refused = errors(state);
        assert!(
            refused
                .iter()
                .any(|why| why.contains("holds another entity at that place")),
            "{refused:?}"
        );
    };
    state.delete_world_selection();
    not_it(&state);
    assert!(state.workbench.maps.gta6.world_removal.is_none());
    state.toasts.clear();
    state.move_world_selection(Vec3::from(at(1)) + Vec3::Z);
    not_it(&state);
    let (now, undo) = written(&state, &map);
    assert_eq!(undo, None);
    assert_eq!(now.virtual_section, other.virtual_section);
}

#[test]
fn a_handle_dragged_with_the_pointer_over_gta_vis_view_draws_the_entity_under_it_and_is_one_step_at_release(
) {
    use super::keys::{frame, showing};
    use crate::state::tests::support::world::{button, moved};

    let _serial = crate::ui::theme::serial();
    let _english = crate::i18n::pin("en");
    let build = tempfile::tempdir().expect("a scratch folder");
    let Fixture {
        state: mut made,
        world,
        map,
        _dir,
        ..
    } = fixture_of(build.path().to_path_buf());
    let mut state = showing(build.path());
    state.world = std::mem::take(&mut made.world);
    state.world_fit_is_asked_with(&map, synthetic_keys);
    until(&mut state, &world, "the first entity drawn", |_| {
        drawn_at(&world, MAP, 0) == Some(at(1))
    });
    let Picking::Picked(_) = click(&mut state, &world, at(1)) else {
        panic!("the click on the first entity picked nothing");
    };
    let (ctx, mut text) = (egui::Context::default(), String::new());
    frame(&ctx, &mut state, &mut text, Vec::new());
    // ⚠ The view draws its handles through the camera of the state's viewer: it is stood where the session's looks from.
    let camera = state.world.session().expect("a session").camera();
    super::viewer(&state.gta6.world).camera = camera.clone();
    frame(&ctx, &mut state, &mut text, Vec::new());
    let [left, top, width, height] =
        (state.workbench.maps.world_tool.view).expect("the view was drawn");
    let screen = View {
        view_proj: camera.view_proj(width / height),
        origin: Vec2::new(left, top),
        size: Vec2::new(width, height),
    };
    let gizmo = state.world_gizmo(&screen).expect("the manipulator");
    let up = Axis::Z.direction();
    let (on, dragged) = (gizmo.origin + up * gizmo.reach * 0.6, gizmo.reach * 0.5);
    let from = screen.project(on).expect("the arrow is in view");
    let to = (screen.project(on + up * dragged)).expect("its end is in view");
    assert_eq!(gizmo.pick(&screen, from), Some(Handle::Axis(Axis::Z)));

    // The button goes down on the arrow and the pointer goes up it: the entity is drawn there, and nothing is changed.
    for events in [
        vec![moved(from)],
        vec![button(from, true)],
        vec![moved((from + to) / 2.0)],
        vec![moved(to)],
    ] {
        frame(&ctx, &mut state, &mut text, events);
    }
    assert!(state.workbench.maps.world_tool.dragging());
    let stood = Vec3::from(at(1));
    let (_, shift) = made_up_viewer(&world)
        .picked_shift
        .expect("the drag is drawn");
    let (stands, wanted) = (shift.transform_point3(stood), stood + up * dragged);
    assert!(stands.distance(wanted) < 0.02, "{stands} is not {wanted}");
    assert_eq!(state.documents.len(), 0);
    let looks = super::viewer(&state.gta6.world).camera.clone();
    assert_eq!(
        (looks.yaw, looks.pitch),
        (camera.yaw, camera.pitch),
        "a drag of a handle turned the camera"
    );

    // Let go: one step of the map's document, drawn by the selection where the drag left it.
    frame(&ctx, &mut state, &mut text, vec![button(to, false)]);
    assert_eq!(errors(&state), Vec::<String>::new());
    assert!(!state.workbench.maps.world_tool.dragging());
    let (_, undo) = written(&state, &map);
    assert_eq!(undo, Some(format!("Moved 0x{:016X}", word(1))));
    let doc = state.meta_document_at(&map).expect("the map's document");
    assert_eq!(state.document(doc).expect("it").history.done().len(), 1);
    until(
        &mut state,
        &world,
        "the entity drawn where it was dragged",
        |_| {
            let drawn = drawn_at(&world, MAP, 0);
            drawn.is_some_and(|at| Vec3::from(at).distance(wanted) < 0.02)
        },
    );
    until(&mut state, &world, "the shift of the drag ended", |_| {
        made_up_viewer(&world).picked_shift.is_none()
    });
}
