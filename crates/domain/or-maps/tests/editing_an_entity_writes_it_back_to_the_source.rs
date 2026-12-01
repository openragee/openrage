//! An entity moved, turned, scaled, added or taken out is written back to the source it is in: the XML changes, the source cooks to a map
//! file that reads with the change and with nothing else, and the XML as it was puts the file back as it was.
//!
//! ⚠ The files are the crate's samples, so the clean checkout runs this.

use std::path::{Path, PathBuf};

use glam::{Quat, Vec3};
use or_io::decl::File;
use or_io::meta::typed::CMapData;
use or_maps::edit::{add_entity, edit_map, place_entity, pose_of, remove_entity};
use or_maps::facts::{cooked, Name};
use or_maps::import::{add_files, Incoming};
use or_maps::sample::{map_file, types_file, Archetype, Entity};
use or_world::transform::Pose;

/// A map set holding a map file of `entities` and a type file of two crates, and the folder of the map file's source.
fn source(dir: &Path, entities: &[Entity<'_>]) -> (PathBuf, PathBuf) {
    let folder = dir.join("maps");
    let map = map_file("harbour", entities, ([0.0; 3], [100.0; 3]));
    let types = types_file(
        "harbour_types",
        &[
            Archetype::new("prop_crate_a", [-1.0; 3], [1.0; 3]),
            Archetype::new("prop_crate_b", [-2.0; 3], [2.0; 3]),
        ],
    );
    add_files(
        &folder,
        &[
            Incoming {
                name: "harbour.ymap",
                bytes: &map,
                from_game: false,
                virtual_path: None,
            },
            Incoming {
                name: "harbour_types.ytyp",
                bytes: &types,
                from_game: false,
                virtual_path: None,
            },
        ],
        None,
    )
    .unwrap();
    (folder.clone(), folder.join("harbour.metadata.src"))
}

fn two_crates() -> Vec<Entity<'static>> {
    vec![
        Entity::at("prop_crate_a", [10.0, 20.0, 0.5], 1),
        Entity {
            yaw: 0.6,
            ..Entity::at("prop_crate_b", [14.0, 20.0, 0.5], 2)
        },
    ]
}

fn map_of(dir: &Path) -> CMapData {
    CMapData::from_bytes(&cooked(dir).unwrap()).unwrap()
}

#[test]
fn turning_and_scaling_are_stored_the_way_the_file_stores_them() {
    let scratch = tempfile::tempdir().unwrap();
    let (_, dir) = source(scratch.path(), &two_crates());
    let pose = pose_of(&map_of(&dir).entities[0]);
    let turned = Quat::from_rotation_z(1.2) * Quat::from_rotation_x(0.3);
    edit_map(&dir, |map| {
        place_entity(
            map,
            0,
            Pose {
                rotation: turned,
                scale_xy: 2.0,
                scale_z: 3.0,
                ..pose
            },
        )
    })
    .unwrap();
    let after = pose_of(&map_of(&dir).entities[0]);
    assert!(
        after.rotation.abs_diff_eq(turned, 1e-4) || after.rotation.abs_diff_eq(-turned, 1e-4),
        "{:?} vs {turned:?}",
        after.rotation
    );
    assert_eq!((after.scale_xy, after.scale_z), (2.0, 3.0));
    // The file stores the conjugate for an entity.
    let stored = map_of(&dir).entities[0].rotation;
    let conjugate = turned.conjugate();
    assert!((stored.x - conjugate.x).abs() < 1e-4 && (stored.w - conjugate.w).abs() < 1e-4);
}

#[test]
fn a_pose_that_is_not_a_number_is_refused_and_the_source_is_as_it_was() {
    let scratch = tempfile::tempdir().unwrap();
    let (_, dir) = source(scratch.path(), &two_crates());
    let before = std::fs::read(dir.join("metadata.xml")).unwrap();
    let pose = pose_of(&map_of(&dir).entities[0]);
    let refused = edit_map(&dir, |map| {
        place_entity(
            map,
            0,
            Pose {
                position: Vec3::new(f32::NAN, 0.0, 0.0),
                ..pose
            },
        )
    });
    assert!(refused.unwrap_err().to_string().contains("finite"));
    let past = edit_map(&dir, |map| place_entity(map, 9, pose));
    assert!(past.unwrap_err().to_string().contains("past the 2"));
    assert_eq!(std::fs::read(dir.join("metadata.xml")).unwrap(), before);
}

#[test]
fn an_entity_is_added_as_a_copy_with_a_guid_of_its_own_and_taken_out_with_the_links_renumbered() {
    let scratch = tempfile::tempdir().unwrap();
    // 0 is the LOD parent of 1 and 2; 3 stands alone.
    let entities = vec![
        Entity {
            children: 2,
            ..Entity::at("prop_crate_a", [0.0, 0.0, 0.0], 1)
        },
        Entity {
            parent: 0,
            ..Entity::at("prop_crate_a", [1.0, 0.0, 0.0], 2)
        },
        Entity {
            parent: 0,
            ..Entity::at("prop_crate_b", [2.0, 0.0, 0.0], 3)
        },
        Entity::at("prop_crate_b", [3.0, 0.0, 0.0], 4),
    ];
    let (_, dir) = source(scratch.path(), &entities);

    let pose = Pose {
        position: Vec3::new(50.0, 60.0, 0.0),
        rotation: Quat::IDENTITY,
        scale_xy: 1.0,
        scale_z: 1.0,
    };
    edit_map(&dir, |map| {
        let donor = map.entities[3].clone();
        let at = add_entity(map, &donor, Name::from_text("prop_crate_a"), pose)?;
        assert_eq!(at, 4);
        Ok(())
    })
    .unwrap();
    let map = map_of(&dir);
    assert_eq!(map.entities.len(), 5);
    let added = &map.entities[4];
    assert!(added.archetype_name == "prop_crate_a");
    assert_eq!(added.guid, 5, "a guid of its own: one past the largest");
    assert_eq!((added.parent_index, added.num_children), (-1, 0));
    assert_eq!(added.position.x, 50.0);

    // Taking out the middle child: the parent has one child fewer, the later ones move down.
    edit_map(&dir, |map| remove_entity(map, 1)).unwrap();
    let map = map_of(&dir);
    assert_eq!(map.entities.len(), 4);
    assert_eq!(map.entities[0].num_children, 1);
    assert_eq!(map.entities[1].guid, 3);
    assert_eq!(map.entities[1].parent_index, 0);

    // Taking out the parent: its child has none.
    edit_map(&dir, |map| remove_entity(map, 0)).unwrap();
    let map = map_of(&dir);
    assert_eq!(map.entities[0].guid, 3);
    assert_eq!(
        map.entities[0].parent_index, -1,
        "what named the parent as its own has none now"
    );
    assert!(edit_map(&dir, |map| remove_entity(map, 40))
        .unwrap_err()
        .to_string()
        .contains("past the"));
}
