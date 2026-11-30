//! What an operation does where the pack holds less than it reads: an entity of an archetype no type file of the pack declares, the
//! last entity or archetype of a file, and the first of a file that holds none.
//!
//! ⚠ The files are the crate's samples and what `or_world_gta5::create` makes, so the clean checkout runs this.

use std::path::{Path, PathBuf};

use or_maps::edit::read_entity;
use or_maps::import::{add_files, Incoming};
use or_maps::operation::{apply_all, Operation, PoseData};
use or_maps::sample::{map_file, types_file, Archetype, Entity};

const HARBOUR: &str = "harbour.metadata.src";

/// A pack of the files `files`, by the name each ships under.
fn pack(dir: &Path, files: &[(&str, Vec<u8>)]) -> PathBuf {
    let folder = dir.join("maps");
    let incoming: Vec<Incoming<'_>> = (files.iter())
        .map(|(name, bytes)| Incoming {
            name,
            bytes,
            from_game: false,
            virtual_path: None,
        })
        .collect();
    let added = add_files(&folder, &incoming, None).unwrap();
    assert_eq!(added.refused, Vec::<(String, String)>::new());
    folder
}

fn pose(position: [f32; 3]) -> PoseData {
    PoseData {
        position,
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale_xy: 1.0,
        scale_z: 1.0,
    }
}

fn crate_types() -> Vec<u8> {
    types_file(
        "harbour_types",
        &[Archetype::new("prop_crate_a", [-1.0; 3], [1.0; 3])],
    )
}

/// ⚠ The reading the owner is to rule on, held as it stands so a change of it is seen: a new entity takes one more than the largest
/// guid of its map, so the one added after the entity with the largest guid went takes that guid, and the comparison, which trusts a
/// guid one entity of each file states, reads a deletion and an addition as one entity kept.
#[test]
fn an_entity_added_after_the_one_with_the_largest_guid_went_takes_its_guid_and_compares_as_that_entity_changed(
) {
    use or_maps::changes::{source_changes, EntityChange, Matched, SourceChanges};

    let scratch = tempfile::tempdir().unwrap();
    let harbour = map_file(
        "harbour",
        &[
            Entity::at("prop_crate_a", [10.0, 20.0, 0.5], 1),
            Entity::at("prop_crate_a", [14.0, 20.0, 0.5], 2),
            Entity::at("prop_tree", [18.0, 20.0, 0.5], 3),
        ],
        ([0.0, 0.0, -0.5], [100.0; 3]),
    );
    let folder = pack(
        scratch.path(),
        &[
            ("harbour.ymap", harbour),
            ("harbour_types.ytyp", crate_types()),
        ],
    );
    let list = [
        Operation::RemoveEntity {
            source: HARBOUR.into(),
            expects: None,
            entity: 2,
            extents: None,
        },
        Operation::AddEntity {
            source: HARBOUR.into(),
            expects: None,
            archetype: "prop_crate_b".into(),
            pose: pose([60.0, 70.0, 0.5]),
            donor: None,
        },
    ];
    apply_all(&folder, &list, false).unwrap();
    assert_eq!(read_entity(&folder.join(HARBOUR), 2).unwrap().guid, 3);

    let SourceChanges::Map(changes) = source_changes(&folder.join(HARBOUR)).unwrap() else {
        panic!("a map file");
    };
    assert_eq!((changes.added.len(), changes.deleted.len()), (0, 0));
    let [kept] = changes.changed.as_slice() else {
        panic!("one entity kept and changed: {:?}", changes.changed);
    };
    assert_eq!(kept.matched, Matched::Guid);
    assert_eq!((kept.base.guid, kept.now.guid), (3, 3));
    assert!(kept
        .changes
        .iter()
        .any(|change| matches!(change, EntityChange::Archetype { .. })));
}
