use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use glam::Vec3;
use or_io::gta6::map::stream::{StreamEntity, StreamLink, StreamMap, StreamPropList};
use or_io::gta6::map::Aabb;
use or_world::pick::{By, Ray, Shape, ShapeLod};
use or_world::streaming::{Level, View};

use super::*;
use crate::index::tests_support::index_with;
use crate::index::MapRow;
use crate::stream::{Chunk, Instance, LaidBody, Streamer, Swap};

const TREE: u64 = 100;
const LAMP: u64 = 200;
const ROOM: u64 = 300;
/// The map the tests place, by name, and where its body lies in the made-up archive.
const MAP: u32 = 55;
const OFFSET: u64 = 0x4_2000;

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

/// An instance that stands at `at` with its axes along the world's.
fn plain(at: [f32; 3]) -> [[f32; 4]; 3] {
    [
        [1.0, 0.0, 0.0, at[0]],
        [0.0, 1.0, 0.0, at[1]],
        [0.0, 0.0, 1.0, at[2]],
    ]
}

/// A tree 20 m ahead of the origin along y, a second 60 m ahead, an interior, and a list of two lamps to the east.
fn made_up() -> StreamMap {
    let far = entity(TREE, [0.0, 60.0, 0.0]);
    let mut interior = entity(ROOM, [0.0, -50.0, 0.0]);
    interior.interior = true;
    let lamps = vec![plain([30.0, 0.0, 0.0]), plain([40.0, 0.0, 0.0])];
    StreamMap {
        name: MAP,
        block: 0,
        parent: 0,
        flags: 0,
        content_flags: 1,
        streaming_extents: Aabb {
            min: [-500.0; 3],
            max: [500.0; 3],
        },
        entities_extents: Aabb {
            min: [-100.0; 3],
            max: [100.0; 3],
        },
        lod_parents: Vec::new(),
        entities: vec![entity(TREE, [0.0, 20.0, 0.0]), far, interior],
        prop_lists: vec![StreamPropList {
            archetype_word: LAMP,
            archetype_name: 2,
            position: [35.0, 0.0, 0.0],
            lod_dist: 400.0,
            child_lod_dist: 0.0,
            instance_lod_dist: 400.0,
            lod_level: 5,
            flags: 0,
            num_children: 0,
            parent: None,
            batch_aabb: Aabb {
                min: [29.0, -1.0, -1.0],
                max: [41.0, 1.0, 1.0],
            },
            tints: Vec::new(),
            parent_instances: Vec::new(),
            instances: lamps,
        }],
        grass_lists: 0,
        grass: Vec::new(),
    }
}

/// The made-up map, the first tree the far model of the second.
fn linked() -> StreamMap {
    let mut map = made_up();
    map.entities[1].parent = Some(StreamLink {
        map: None,
        index: 0,
        instance: None,
    });
    map
}

fn index() -> Arc<WorldIndex> {
    index_in("made-up.rpf")
}

/// The index of the tests, its one archive at `archive`.
fn index_in(archive: &str) -> Arc<WorldIndex> {
    let mut row: MapRow = bytemuck::Zeroable::zeroed();
    (row.name, row.offset, row.modes) = (MAP, OFFSET, 1);
    row.boxes = [
        -500.0, -500.0, -500.0, 500.0, 500.0, 500.0, -100.0, -100.0, -100.0, 100.0, 100.0, 100.0,
    ];
    Arc::new(index_with(
        vec![PathBuf::from(archive)],
        &[
            (TREE, 400.0, Some(0x1000)),
            (LAMP, 400.0, Some(0x2000)),
            (ROOM, 80.0, None),
        ],
        vec![row],
        Vec::new(),
    ))
}

/// A box a metre a side about its model's origin, as the one level of a model.
fn cube() -> Arc<Shape> {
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

/// What the streamer selects of the made-up map from the origin, every model on the device.
fn selected(index: &Arc<WorldIndex>) -> Selected {
    let mut streamer = Streamer::new(Arc::clone(index));
    let view = View::at(Vec3::ZERO, 1.0);
    streamer.stream(&view);
    assert!(streamer.insert(MAP, super::super::read_map(index, &made_up())));
    streamer.select(&view, &|_| Some(true))
}

fn shapes(selected: &Selected) -> HashMap<ModelRef, Arc<Shape>> {
    (selected.models.iter()).map(|m| (*m, cube())).collect()
}

fn none(_: u64) -> Option<String> {
    None
}

fn ray(to: [f32; 3]) -> Ray {
    Ray::along(Vec3::ZERO, Vec3::from(to)).expect("a ray")
}

#[test]
fn a_ray_meets_the_entity_it_points_at_which_is_named_by_its_archive_its_body_and_its_place() {
    let index = index();
    let selected = selected(&index);
    let bodies = Bodies::made_up(Arc::clone(&index), vec![made_up()]);
    let named = |word: u64| (word == TREE).then(|| "a_tree".to_owned());
    let shapes = shapes(&selected);
    let pick = |to: [f32; 3]| pick(&ray(to), &selected, &shapes, &|_| true, &bodies, &named);

    let found = pick([0.0, 1.0, 0.0])
        .expect("it is named")
        .expect("it is met");
    let file = format!("{} {OFFSET:#X}", index.archives[0].display());
    let picked = &found.picked;
    assert_eq!(
        (picked.name.file.as_str(), picked.name.place),
        (file.as_str(), 0)
    );
    assert_eq!(picked.name.address, format!("{file} 0"));
    assert_eq!(picked.name.archetype, TREE);
    assert_eq!(picked.name.archetype_name.as_deref(), Some("a_tree"));
    assert_eq!(picked.node, (u64::from(MAP), 0));
    assert_eq!(picked.position, Vec3::new(0.0, 20.0, 0.0));
    assert_eq!(picked.scale, Vec3::ONE);
    assert_eq!(picked.level, Level::OrphanHd);
    assert_eq!((picked.by, picked.distance), (By::Triangles, 19.5));
    assert_eq!(found.body, (index.archives[0].clone(), OFFSET, 0));
    assert_eq!((found.tinted.node, found.tinted.whole), ((MAP, 0), false));

    // An instance of a list is named by its list's place after the entities, and stands where it does.
    let lamp = pick([30.0, 0.0, 0.0]).expect("named").expect("met");
    assert_eq!(lamp.picked.name.place, 3);
    assert_eq!(lamp.picked.name.archetype, LAMP);
    assert_eq!(lamp.picked.name.archetype_name, None);
    assert_eq!(lamp.picked.position, Vec3::new(30.0, 0.0, 0.0));
    let far = pick([40.0, 0.0, 0.0]).expect("named").expect("met");
    assert_eq!(
        far.picked.distance, 29.5,
        "the nearer lamp of the two on the ray"
    );

    // Up, where nothing stands, nothing is met.
    assert_eq!(pick([0.0, 0.0, 1.0]), Ok(None));
}

#[test]
fn a_model_the_device_does_not_hold_is_not_met_and_what_stands_behind_it_is() {
    let index = index();
    let selected = selected(&index);
    let bodies = Bodies::made_up(Arc::clone(&index), vec![made_up()]);
    let tree = (selected.instances.iter())
        .find(|i| i.node == (MAP, 0))
        .map(|i| selected.models[i.model as usize])
        .expect("the tree draws");
    let lamp = (selected.instances.iter())
        .find(|i| i.node == (MAP, 3))
        .map(|i| selected.models[i.model as usize])
        .expect("the lamps draw");
    // The lamps' model alone is on the device: the tree ahead is not met, the lamp is.
    let held: HashMap<ModelRef, Arc<Shape>> = HashMap::from([(lamp, cube())]);
    let pick = |to: [f32; 3]| pick(&ray(to), &selected, &held, &|_| true, &bodies, &none);
    assert_ne!(tree, lamp);
    assert_eq!(pick([0.0, 1.0, 0.0]), Ok(None));
    assert!(pick([1.0, 0.0, 0.0]).expect("named").is_some());
}

#[test]
fn a_node_is_named_with_its_level_its_far_model_and_whether_it_places_an_interior() {
    let map = linked();
    let stated = |place: u32| {
        let stated = node_of(&map, place).expect("a node");
        (
            stated.word,
            stated.level,
            stated.parent,
            stated.interior.is_some(),
        )
    };
    assert_eq!(stated(0), (TREE, Level::OrphanHd, None, false));
    assert_eq!(stated(1), (TREE, Level::OrphanHd, Some((MAP, 0)), false));
    assert_eq!(stated(2), (ROOM, Level::OrphanHd, None, true));
    assert_eq!(stated(3), (LAMP, Level::OrphanHd, None, false));
    assert_eq!(node_of(&map, 4), None, "past the last list");
}

/// One instance of the model `model` of a selection, of the node `place` of the map.
fn instance(model: u32, place: u32, at: [f32; 3]) -> Instance {
    Instance {
        model,
        node: (MAP, place),
        rows: plain(at),
        centre: Vec3::from(at),
        radius: 1.0,
        fade: 1.0,
        tint: [1.0; 3],
        ambient: crate::ambient::OUTDOORS,
        cast_only: false,
    }
}

#[test]
fn what_an_interior_draws_selects_the_entity_that_places_it_whole_and_a_far_model_is_named() {
    let index = index();
    let bodies = Bodies::made_up(Arc::clone(&index), vec![linked()]);
    let chair = ModelRef {
        archive: 0,
        offset: 0x9000,
        entry: None,
    };
    // A chair the interior draws, 5 m ahead, and the far tree behind it.
    let selected = Selected {
        models: vec![chair],
        instances: vec![
            instance(0, 2, [0.0, 5.0, 0.0]),
            instance(0, 1, [0.0, 9.0, 0.0]),
        ],
        ..Selected::default()
    };
    let shapes = shapes(&selected);
    let found = pick(
        &ray([0.0, 1.0, 0.0]),
        &selected,
        &shapes,
        &|_| true,
        &bodies,
        &none,
    )
    .expect("named")
    .expect("met");
    assert_eq!(found.picked.name.place, 2);
    assert_eq!(found.picked.name.archetype, ROOM);
    assert_eq!(
        found.picked.position,
        Vec3::new(0.0, -50.0, 0.0),
        "where the interior's entity stands, not the chair"
    );
    assert!(found.tinted.whole);
    let behind = instance(0, 2, [7.0, 7.0, 7.0]);
    assert!(
        found.tinted.holds(&behind, chair),
        "everything of the interior"
    );
    assert!(found.tinted.holds(&selected.instances[0], chair));

    // The far tree is named with the model that stands for it from afar, and nothing else is tinted with it.
    let only = Selected {
        models: vec![chair],
        instances: vec![
            instance(0, 1, [0.0, 9.0, 0.0]),
            instance(0, 0, [3.0, 9.0, 0.0]),
        ],
        ..Selected::default()
    };
    let found = pick(
        &ray([0.0, 1.0, 0.0]),
        &only,
        &shapes,
        &|_| true,
        &bodies,
        &none,
    )
    .expect("named")
    .expect("met");
    let (parent, name) = found.picked.parent.clone().expect("it has a far model");
    assert_eq!(parent, (u64::from(MAP), 0));
    assert_eq!(name.map(|name| name.place), Some(0));
    assert!(!found.tinted.whole);
    assert!(found.tinted.holds(&only.instances[0], chair));
    assert!(!found.tinted.holds(&only.instances[1], chair));

    // A node the body does not hold, and a map the index does not, are errors and no pick.
    let lost = Selected {
        models: vec![chair],
        instances: vec![instance(0, 40, [0.0, 5.0, 0.0])],
        ..Selected::default()
    };
    let refused = pick(
        &ray([0.0, 1.0, 0.0]),
        &lost,
        &shapes,
        &|_| true,
        &bodies,
        &none,
    );
    assert!(
        matches!(refused, Err(PickError::NoNode { place: 40, .. })),
        "{refused:?}"
    );
    let mut elsewhere = instance(0, 0, [0.0, 5.0, 0.0]);
    elsewhere.node = (77, 0);
    let lost = Selected {
        models: vec![chair],
        instances: vec![elsewhere],
        ..Selected::default()
    };
    let refused = pick(
        &ray([0.0, 1.0, 0.0]),
        &lost,
        &shapes,
        &|_| true,
        &bodies,
        &none,
    );
    assert_eq!(refused, Err(PickError::NoMap(77)));
}

#[test]
fn an_instance_a_frame_does_not_draw_is_not_met() {
    let waited = ModelRef {
        archive: 0,
        offset: 0x7000,
        entry: None,
    };
    let chunk = |at: u32, gate| Chunk {
        centre: Vec3::ZERO,
        radius: 100.0,
        from: at,
        to: at + 1,
        gate,
    };
    let mut shadow = instance(0, 2, [0.0, 30.0, 0.0]);
    shadow.cast_only = true;
    // A held parent until its child's model is ready, the child from then, and a thing that only casts a shadow.
    let selected = Selected {
        models: vec![waited],
        instances: vec![
            instance(0, 0, [0.0, 10.0, 0.0]),
            instance(0, 1, [0.0, 20.0, 0.0]),
            shadow,
        ],
        chunks: vec![
            chunk(0, Some((0, false))),
            chunk(1, Some((0, true))),
            chunk(2, None),
        ],
        swaps: vec![Swap {
            waits: vec![waited],
            ..Swap::default()
        }],
        ..Selected::default()
    };
    let fades = |ready: bool| columns(&selected, &|_| ready).fade;
    assert_eq!(fades(false), [1.0, 0.0, 0.0], "the parent until then");
    assert_eq!(fades(true), [0.0, 1.0, 0.0], "the child from then");
    let columns = columns(&selected, &|_| true);
    assert_eq!(columns.node[1], (u64::from(MAP), 1));
    assert_eq!(columns.len(), selected.instances.len());
}

#[test]
fn an_archive_whose_path_holds_a_space_is_one_word_of_the_address() {
    let index = index_in("a build/made-up.rpf");
    let selected = selected(&index);
    let bodies = Bodies::made_up(Arc::clone(&index), vec![made_up()]);
    let shapes = shapes(&selected);
    let found = pick(
        &ray([0.0, 1.0, 0.0]),
        &selected,
        &shapes,
        &|_| true,
        &bodies,
        &none,
    )
    .expect("named")
    .expect("met");
    let archive = index.archives[0].display().to_string();
    let name = &found.picked.name;
    assert_eq!(name.address, format!("\"{archive}\" {OFFSET:#X} 0"));
    // The words a shell makes of it: the archive, the offset, the entity.
    let words: Vec<&str> = (name.address.split('"'))
        .enumerate()
        .flat_map(|(at, part)| match at % 2 {
            1 => vec![part],
            _ => part.split_whitespace().collect(),
        })
        .collect();
    assert_eq!(words, [archive.as_str(), "0x42000", "0"]);
    assert_eq!(name.file, format!("{archive} {OFFSET:#X}"));
}

#[test]
fn what_another_node_places_exactly_where_the_picked_stands_is_named_as_its_twin() {
    let index = index();
    let bodies = Bodies::made_up(Arc::clone(&index), vec![made_up()]);
    let model = ModelRef {
        archive: 0,
        offset: 0x9000,
        entry: None,
    };
    let at = [0.0, 5.0, 0.0];
    let mut unseen = instance(0, 2, at);
    unseen.cast_only = true;
    // The same placement stated by two entities, by a third that only casts its shadow, and another model's.
    let selected = Selected {
        models: vec![
            model,
            ModelRef {
                offset: 0x9100,
                ..model
            },
        ],
        instances: vec![
            instance(0, 0, at),
            instance(0, 1, at),
            unseen,
            instance(1, 3, at),
        ],
        ..Selected::default()
    };
    let shapes = shapes(&selected);
    let found = pick(
        &ray([0.0, 1.0, 0.0]),
        &selected,
        &shapes,
        &|_| true,
        &bodies,
        &none,
    )
    .expect("named")
    .expect("met");
    assert_eq!(
        found.picked.name.place, 0,
        "the first of those at one distance"
    );
    let twins: Vec<u32> = found.picked.twins.iter().map(|twin| twin.place).collect();
    assert_eq!(twins, [1]);
}

#[test]
fn a_map_an_edit_holds_is_drawn_and_named_as_the_edit_stands_it_and_as_its_archive_has_it_once_let_go(
) {
    let index = index();
    let mut streamer = Streamer::new(Arc::clone(&index));
    let view = View::at(Vec3::ZERO, 1.0);
    streamer.stream(&view);
    assert!(streamer.insert(MAP, super::super::read_map(&index, &made_up())));
    let bodies = Bodies::made_up(Arc::clone(&index), vec![made_up()]).over(streamer.laid.clone());
    let (up, stood) = ([0.0, 20.0, 10.0], [0.0, 1.0, 0.0]);
    let meets = |streamer: &mut Streamer, to: [f32; 3]| {
        let selected = streamer.select(&view, &|_| Some(true));
        let shapes = shapes(&selected);
        pick(&ray(to), &selected, &shapes, &|_| true, &bodies, &none).expect("named")
    };
    let read = meets(&mut streamer, stood).expect("the tree stands where its archive has it");
    assert_eq!(
        meets(&mut streamer, up),
        None,
        "and nothing stands above it"
    );

    // The tree stood ten metres up by an edit: the map is read again from what the edit holds.
    let mut moved = made_up();
    moved.entities[0].position = up;
    streamer.laid.put(
        MAP,
        Some(LaidBody {
            map: moved.clone(),
            sections: None,
        }),
    );
    assert!(streamer.relay(MAP), "what draws changed");
    let found = meets(&mut streamer, up).expect("the tree is drawn where the edit stands it");
    assert_eq!(found.picked.position, Vec3::from(up));
    assert_eq!(
        (found.picked.name.place, found.picked.name.archetype),
        (0, TREE)
    );
    let behind = meets(&mut streamer, stood).expect("the far tree, along the same ray");
    assert_eq!(behind.picked.name.place, 1, "and no longer where it stood");
    // What was picked before the edit is said again as the edit stands it, tinted by its new rows.
    let again = restated(&read, &moved).expect("the map still holds it");
    assert_eq!(again.picked.position, Vec3::from(up));
    assert_eq!(again.tinted.rows, found.tinted.rows);
    assert_eq!(again.picked.sphere, found.picked.sphere);

    // Taken out by an edit, it is gone, and what was picked names nothing the map holds.
    let mut without = made_up();
    without.entities.drain(..2);
    let there_now = without.entities[0].archetype_word;
    streamer.laid.put(
        MAP,
        Some(LaidBody {
            map: without.clone(),
            sections: None,
        }),
    );
    assert!(streamer.relay(MAP));
    assert_eq!(meets(&mut streamer, up), None);
    assert_eq!(meets(&mut streamer, stood), None);
    assert_eq!(there_now, ROOM, "another archetype stands at its place now");
    assert_eq!(restated(&read, &without), None);

    // Let go, the map is read from its archive again: a made-up archive holds none, so the test gives the streamer what it read.
    streamer.laid.put(MAP, None);
    assert_eq!(bodies.read(MAP).expect("read"), made_up());
}

#[test]
fn a_map_laid_again_while_a_reader_held_its_body_is_taken_in_as_it_is_laid_now() {
    let index = index();
    let mut streamer = Streamer::new(Arc::clone(&index));
    let view = View::at(Vec3::ZERO, 1.0);
    let bodies = Bodies::made_up(Arc::clone(&index), vec![made_up()]).over(streamer.laid.clone());
    let lay = |streamer: &Streamer, map: StreamMap| {
        let sections = None;
        streamer.laid.put(MAP, Some(LaidBody { map, sections }));
    };
    // The body laid first is the one a reader reads once the first turn asked for the map.
    lay(&streamer, made_up());
    streamer.stream(&view);
    // ⚠ Time for the reader to have read it: read later, it reads the second body, and the test holds whatever takes it in.
    std::thread::sleep(std::time::Duration::from_millis(400));
    let up = [0.0, 20.0, 10.0];
    let mut moved = made_up();
    moved.entities[0].position = up;
    lay(&streamer, moved);
    assert!(
        !streamer.relay(MAP),
        "not loaded yet, nothing drawn changed"
    );
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !streamer.loaded.contains_key(&MAP) {
        assert!(std::time::Instant::now() < limit, "the map was not read");
        std::thread::sleep(std::time::Duration::from_millis(2));
        streamer.stream(&view);
    }
    let selected = streamer.select(&view, &|_| Some(true));
    let shapes = shapes(&selected);
    let met = pick(&ray(up), &selected, &shapes, &|_| true, &bodies, &none).expect("named");
    let found = met.expect("the tree stands where the body laid last has it");
    assert_eq!(found.picked.position, Vec3::from(up));
}
