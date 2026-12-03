//! A click of the GTA VI World screen, on a world built by hand: the session answers it from what
//! its viewer selected and the shapes the viewer holds, and tells the viewer what the bridge tints.

use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use glam::Vec3;
use or_io::gta6::map::stream::{StreamEntity, StreamMap};
use or_io::gta6::map::Aabb;
use or_renderer::FlyCamera;
use or_world::pick::{Shape, ShapeLod};
use or_world_gta6::index::tests_support::index_with;
use or_world_gta6::index::MapRow;

use super::stream::World;
use super::Viewer;
use crate::state::prefs::Game;
use crate::state::rpf9_scan::{body_path, View};
use crate::state::world_session::gta6::Gta6Session;
use crate::state::world_session::{ray_through, Picking, WorldKey, WorldSession};
use crate::ui::panels::world_viewer::plain::selection_lines;

pub(super) const TREE: u64 = 100;
pub(super) const LAMP: u64 = 200;
/// The map the world holds, by name, and where its body lies in the made-up archive.
pub(super) const MAP: u32 = 55;
pub(super) const OFFSET: u64 = 0x4_2000;
/// The width of the view over its height.
pub(super) const ASPECT: f32 = 16.0 / 9.0;
/// Where the tree and the lamp stand: ahead of a camera at the origin that looks along +Y, the lamp to its right.
pub(super) const TREE_AT: [f32; 3] = [0.0, 20.0, 0.0];
pub(super) const LAMP_AT: [f32; 3] = [6.0, 20.0, 0.0];

/// The viewer the session of these tests is a shell over, in place of the one of the process.
fn made_up_viewer() -> MutexGuard<'static, Viewer> {
    static VIEWER: LazyLock<Mutex<Viewer>> = LazyLock::new(Mutex::default);
    VIEWER.lock().unwrap_or_else(|p| p.into_inner())
}

fn entity(word: u64, at: [f32; 3]) -> StreamEntity {
    StreamEntity {
        archetype_word: word,
        archetype_name: 1,
        position: at,
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale_xy: 1.0,
        scale_z: 1.0,
        lod_dist: 400.0,
        child_lod_dist: 0.0,
        num_children: 0,
        lod_level: 5,
        flags: 0,
        interior: false,
        parent: None,
    }
}

pub(super) fn made_up_map() -> StreamMap {
    let boxed = |half: f32| Aabb {
        min: [-half; 3],
        max: [half; 3],
    };
    StreamMap {
        name: MAP,
        block: 0,
        parent: 0,
        flags: 0,
        content_flags: 1,
        streaming_extents: boxed(500.0),
        entities_extents: boxed(100.0),
        lod_parents: Vec::new(),
        entities: vec![entity(TREE, TREE_AT), entity(LAMP, LAMP_AT)],
        prop_lists: Vec::new(),
        grass_lists: 0,
        grass: Vec::new(),
    }
}

/// A box a metre a side about its model's origin, as the one level of a model.
pub(super) fn cube() -> Arc<Shape> {
    let corners = (0..8).map(|k| {
        let side = |bit: u32| if k >> bit & 1 == 1 { 0.5 } else { -0.5 };
        Vec3::new(side(0), side(1), side(2))
    });
    let faces: [[u32; 4]; 6] = [
        [0, 1, 3, 2],
        [4, 6, 7, 5],
        [0, 4, 5, 1],
        [2, 3, 7, 6],
        [0, 2, 6, 4],
        [1, 5, 7, 3],
    ];
    let indices: Vec<u32> = (faces.iter())
        .flat_map(|[a, b, c, d]| [*a, *b, *c, *a, *c, *d])
        .collect();
    let mut lod = ShapeLod::until(f32::INFINITY);
    lod.push(corners, &indices);
    Arc::new(Shape { lods: vec![lod] })
}

pub(super) fn camera() -> FlyCamera {
    FlyCamera {
        position: Vec3::ZERO,
        yaw: 0.0,
        pitch: 0.0,
        ..Viewer::default().camera
    }
}

/// Where `at` is drawn in the view of `camera`, across and down, each from 0 to 1.
pub(super) fn pixel_of(camera: &FlyCamera, at: [f32; 3]) -> (f32, f32) {
    let drawn = camera.view_proj(ASPECT).project_point3(Vec3::from(at));
    ((drawn.x + 1.0) / 2.0, (1.0 - drawn.y) / 2.0)
}

/// Poll `session` until `done` says so of it.
fn until(session: &mut Gta6Session, what: &str, done: impl Fn(&mut Gta6Session) -> bool) {
    let limit = Instant::now() + Duration::from_secs(20);
    loop {
        session.poll();
        if done(session) {
            return;
        }
        assert!(Instant::now() < limit, "{what} did not come");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Click the view of `session` at `across` and `down`, and what the click came to once it is answered.
fn click(session: &mut Gta6Session, (across, down): (f32, f32)) -> Picking {
    let ray = ray_through(&session.camera(), ASPECT, across, down).expect("a ray");
    session.click(ray);
    assert!(session.pick_pending());
    until(session, "the answer of a click", |session| {
        !session.pick_pending()
    });
    session.picking()
}

#[test]
fn a_click_at_a_pixel_selects_the_entity_that_stands_there_and_a_click_on_the_sky_lets_go() {
    let _english = crate::i18n::pin("en");
    let mut row: MapRow = bytemuck::Zeroable::zeroed();
    (row.name, row.offset, row.modes) = (MAP, OFFSET, 1);
    row.boxes = [
        -500.0, -500.0, -500.0, 500.0, 500.0, 500.0, -100.0, -100.0, -100.0, 100.0, 100.0, 100.0,
    ];
    let archive = PathBuf::from("made-up.rpf");
    let index = Arc::new(index_with(
        vec![archive.clone()],
        &[(TREE, 400.0, Some(0x1000)), (LAMP, 400.0, Some(0x2000))],
        vec![row],
        Vec::new(),
    ));
    let install = PathBuf::from("a-build");
    *made_up_viewer() = Viewer {
        root: Some(install.clone()),
        world: Some(World::of_maps(
            Arc::clone(&index),
            Vec3::ZERO,
            1.0,
            vec![made_up_map()],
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
    let mut session = Gta6Session::over(key, made_up_viewer);

    // Nothing is on the device yet: nothing draws, and a click on the tree meets nothing.
    until(&mut session, "the models waited for", |_| {
        let mut viewer = made_up_viewer();
        viewer
            .selected(&mut Vec::new())
            .is_some_and(|s| s.wanted.len() == 2)
    });
    let tree = pixel_of(&camera(), TREE_AT);
    assert_eq!(
        tree,
        (0.5, 0.5),
        "the tree stands in the middle of the view"
    );
    assert!(matches!(click(&mut session, tree), Picking::Missed(_)));

    // Its models come to the device, as the bridge says they do, each with the shape a click tests.
    let wanted = (made_up_viewer().selected(&mut Vec::new())).expect("a selection");
    for (_, model) in &wanted.wanted {
        let mut viewer = made_up_viewer();
        viewer.hold_shape(*model, cube());
        viewer.selected(&mut vec![(*model, Some(true))]);
    }
    until(&mut session, "the two entities drawn", |_| {
        let mut viewer = made_up_viewer();
        viewer
            .selected(&mut Vec::new())
            .is_some_and(|s| s.instances.len() == 2)
    });

    // A click on the tree selects it, named by its archive, its map's body and its place there.
    let Picking::Picked(picked) = click(&mut session, tree) else {
        panic!("the click on the tree picked nothing");
    };
    let file = format!("{} {OFFSET:#X}", archive.display());
    assert_eq!(
        (picked.name.file.as_str(), picked.name.place),
        (file.as_str(), 0)
    );
    assert_eq!(picked.name.address, format!("{file} 0"));
    assert_eq!(picked.name.archetype, TREE);
    assert_eq!(picked.position, Vec3::from(TREE_AT));
    // The panel says what the session holds.
    let lines = selection_lines(&picked);
    assert!(lines.contains(&format!("Map file: {file}")), "{lines:?}");
    let place = "Entity 0 of what the file places".to_owned();
    assert!(lines.contains(&place), "{lines:?}");
    // The bridge is told what to tint, and the Map screen which body to open at which entity.
    let tinted = made_up_viewer().picked.expect("the viewer is told");
    assert_eq!((tinted.node, tinted.whole), ((MAP, 0), false));
    assert_eq!(
        session.picked_document(),
        Some((body_path(&archive, OFFSET, View::Headerless), 0))
    );

    // The lamp to its right is another entity of the same map.
    let lamp = pixel_of(&camera(), LAMP_AT);
    assert!(lamp.0 > 0.5 && lamp.0 < 1.0 && lamp.1 == 0.5, "{lamp:?}");
    let Picking::Picked(picked) = click(&mut session, lamp) else {
        panic!("the click on the lamp picked nothing");
    };
    assert_eq!((picked.name.place, picked.name.archetype), (1, LAMP));
    assert_eq!(made_up_viewer().picked.map(|t| t.node), Some((MAP, 1)));
    assert_eq!(session.picked_document().map(|(_, place)| place), Some(1));

    // A click on the sky lets go, and says why nothing is picked.
    let sky = click(&mut session, (0.5, 0.02));
    assert!(matches!(sky, Picking::Missed(_)), "{sky:?}");
    assert_eq!(made_up_viewer().picked, None);
    assert_eq!(session.picked_document(), None);

    // Escape's way: what is picked is let go at once, for the bridge too.
    assert!(click(&mut session, tree).picked().is_some());
    assert!(made_up_viewer().picked.is_some());
    session.clear_pick();
    assert_eq!(session.picking(), Picking::Nothing);
    assert_eq!(made_up_viewer().picked, None);
    assert!(!session.pick_pending() && session.picked_document().is_none());

    // A model the bridge says left the device is no longer met: its shape went with it.
    assert!(click(&mut session, tree).picked().is_some());
    let tree_model = (wanted.wanted.iter())
        .map(|(_, model)| *model)
        .find(|model| model.offset == 0x1000)
        .expect("the tree's model");
    made_up_viewer().selected(&mut vec![(tree_model, Some(false))]);
    assert!(matches!(click(&mut session, tree), Picking::Missed(_)));
}
