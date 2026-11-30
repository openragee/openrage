use std::path::PathBuf;

use bytemuck::Zeroable;
use or_io::gta6::map::stream::{StreamEntity, StreamLink, StreamMap, StreamPropList};
use or_io::gta6::map::Aabb;

use super::*;
use crate::index::tests_support::index_with;
use crate::index::MapRow;

const TREE: u64 = 100;
const LAMP: u64 = 200;
const ROOM: u64 = 300;

fn entity(word: u64, at: [f32; 3], lod_dist: f32) -> StreamEntity {
    StreamEntity {
        archetype_word: word,
        archetype_name: 1,
        position: at,
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale_xy: 1.0,
        scale_z: 1.0,
        lod_dist,
        child_lod_dist: 0.0,
        num_children: 0,
        lod_level: 0,
        flags: 0,
        interior: false,
        parent: None,
    }
}

fn boxed(min: [f32; 3], max: [f32; 3]) -> Aabb {
    Aabb { min, max }
}

/// An instance that stands at `at` with its axes along the world's.
fn plain(at: [f32; 3]) -> [[f32; 4]; 3] {
    [
        [1.0, 0.0, 0.0, at[0]],
        [0.0, 1.0, 0.0, at[1]],
        [0.0, 0.0, 1.0, at[2]],
    ]
}

/// A list of lamps of level 1 that states no distance, with these instances.
fn lamps(instances: Vec<[[f32; 4]; 3]>) -> StreamPropList {
    StreamPropList {
        archetype_word: LAMP,
        archetype_name: 2,
        position: [15.0, 5.0, 5.0],
        lod_dist: 0.0,
        child_lod_dist: 0.0,
        instance_lod_dist: 50.0,
        lod_level: 1,
        flags: 0,
        num_children: 0,
        parent: None,
        batch_aabb: boxed([0.0; 3], [30.0, 10.0, 10.0]),
        tints: vec![[51, 102, 255, 255]; instances.len()],
        parent_instances: Vec::new(),
        instances,
    }
}

/// A map of two entities, an interior and a list of two lamps, whose parent map is named 77.
fn made_up() -> StreamMap {
    let mut child = entity(TREE, [10.0, 0.0, 0.0], -1.0);
    child.parent = Some(StreamLink {
        map: Some(0),
        index: 3,
        instance: Some(1),
    });
    let mut interior = entity(ROOM, [0.0, 50.0, 0.0], 80.0);
    interior.interior = true;
    // Turned a quarter about Z and moved to (5, 6, 7): its x axis is the world's y.
    let turned = [
        [0.0, 1.0, 0.0, 5.0],
        [-1.0, 0.0, 0.0, 6.0],
        [0.0, 0.0, 1.0, 7.0],
    ];
    StreamMap {
        name: 55,
        block: 9,
        parent: 0,
        flags: 0,
        content_flags: 1,
        streaming_extents: boxed([-100.0; 3], [100.0; 3]),
        entities_extents: boxed([-50.0; 3], [50.0; 3]),
        lod_parents: vec![77],
        entities: vec![entity(TREE, [1.0, 2.0, 3.0], 40.0), child, interior],
        prop_lists: vec![lamps(vec![turned, plain([20.0, 0.0, 0.0])])],
        grass_lists: 0,
        grass: Vec::new(),
    }
}

/// A map of the base game named `name`, held back for the reason `held`, in the box `from` to
/// `to`, with the run `parents` of the index's parent names.
fn map_row(name: u32, held: u32, from: [f32; 3], to: [f32; 3], parents: (u32, u32)) -> MapRow {
    let mut boxes = [0.0; 12];
    for (slot, corner) in boxes.chunks_mut(3).zip([from, to, from, to]) {
        slot.copy_from_slice(&corner);
    }
    MapRow {
        name,
        held,
        parents_from: parents.0,
        parents_len: parents.1,
        boxes,
        modes: 1,
        ..MapRow::zeroed()
    }
}

fn wanted_by(streamer: &Streamer) -> Vec<u32> {
    let mut wanted: Vec<u32> = streamer.wanted.keys().copied().collect();
    wanted.sort_unstable();
    wanted
}

#[test]
fn a_script_managed_map_read_empty_as_a_parent_stays_wanted_where_a_camera_that_starts_past_its_child_drops_it(
) {
    let near = ([-10.0; 3], [10.0; 3]);
    // The script-managed 2 streams in 150 m from the origin; 1, whose parent it is, 60 m from it.
    let mut managed = map_row(2, 2, [-100.0; 3], [100.0; 3], (0, 0));
    managed.group = 7;
    let maps = vec![map_row(1, 0, near.0, near.1, (0, 1)), managed];
    let index = Arc::new(index_with(
        vec![PathBuf::from("made-up.rpf")],
        &[],
        maps,
        vec![2],
    ));
    let empty = StreamMap {
        name: 2,
        entities: Vec::new(),
        prop_lists: Vec::new(),
        ..made_up()
    };
    let started = || {
        let mut streamer = Streamer::new(Arc::clone(&index));
        streamer.set_enabled(Enabled {
            modes: 1,
            groups: vec![7],
        });
        streamer
    };
    let past_the_child = View::at(Vec3::new(100.0, 0.0, 0.0), 1.0);

    // A camera that comes from the child: the map is read as a parent, and kept past the child.
    let mut came = started();
    came.rewant(&View::at(Vec3::ZERO, 1.0));
    assert!(came.insert(2, read_map(&index, &empty)));
    came.rewant(&past_the_child);
    assert_eq!(wanted_by(&came), vec![2]);

    // A camera that starts past the child: the map is read for itself, found empty and dropped.
    let mut fresh = started();
    fresh.rewant(&past_the_child);
    assert_eq!(wanted_by(&fresh), vec![2]);
    assert!(!fresh.insert(2, read_map(&index, &empty)));
    fresh.rewant(&past_the_child);
    assert_eq!(wanted_by(&fresh), Vec::<u32>::new());

    // ⚠ The forest holds no node of it either way: the count of maps wanted differs, what draws does not.
    assert_eq!(came.forest.len().1, fresh.forest.len().1);
}
