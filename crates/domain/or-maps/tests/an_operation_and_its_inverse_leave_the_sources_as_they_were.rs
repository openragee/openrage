//! Every operation of the vocabulary of world edits, followed by the inverse `apply` gives for it, leaves every file of the pack byte for
//! byte as it was; its JSON reads back as itself; and one that cannot be done is refused by name with nothing changed.
//!
//! ⚠ The files are the crate's samples, so the clean checkout runs this.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use or_maps::edit::{read_archetype, read_entity};
use or_maps::import::{add_files, Incoming};
use or_maps::operation::{
    apply, Attached, EntityAddress, Extents, Operation, PortalMembers, PoseData, Record,
    RoomMembers,
};
use or_maps::sample::{
    child_map_file, map_file, types_file, types_file_with_interiors, Archetype, Entity, VILLA,
};

const HARBOUR: &str = "harbour.metadata.src";
const YARD: &str = "yard.metadata.src";
const PIER: &str = "pier.metadata.src";
const TYPES: &str = "harbour_types.metadata.src";
/// The type file whose one archetype is the interior `or_maps::sample::VILLA`.
const VILLA_TYPES: &str = "villa_types.metadata.src";

/// A pack of one set: `harbour`, whose entity 0 is the LOD parent of 1 and 2 and whose 3 stands alone, `yard` with one entity, `pier`,
/// whose parent map is `harbour` and whose two entities name its entities 0 and 3 as their LOD parents, a type file of two crates, and
/// a type file of one interior. The extents `harbour` states hold none of what stands past 100.
fn pack(dir: &Path) -> PathBuf {
    let folder = dir.join("maps");
    let harbour = map_file(
        "harbour",
        &[
            Entity {
                children: 2,
                ..Entity::at("prop_crate_a", [10.0, 20.0, 0.5], 1)
            },
            Entity {
                parent: 0,
                yaw: 0.6,
                ..Entity::at("prop_crate_a", [14.0, 20.0, 0.5], 2)
            },
            Entity {
                parent: 0,
                ..Entity::at("prop_crate_b", [18.0, 20.0, 0.5], 3)
            },
            Entity::at("prop_crate_b", [150.0, 30.0, 0.5], 4),
        ],
        ([0.0; 3], [100.0; 3]),
    );
    let yard = map_file(
        "yard",
        &[Entity {
            scale: 1.5,
            ..Entity::at("prop_crate_b", [-40.0, 5.0, 2.0], 9)
        }],
        ([-50.0; 3], [50.0; 3]),
    );
    let pier = child_map_file(
        "pier",
        "harbour",
        &[
            Entity {
                parent: 0,
                in_parent_map: true,
                ..Entity::at("prop_crate_a", [30.0, 20.0, 0.5], 21)
            },
            Entity {
                parent: 3,
                in_parent_map: true,
                ..Entity::at("prop_crate_b", [34.0, 20.0, 0.5], 22)
            },
        ],
        ([0.0; 3], [100.0; 3]),
    );
    let types = types_file(
        "harbour_types",
        &[
            Archetype::new("prop_crate_a", [-1.0; 3], [1.0; 3]),
            Archetype::new("prop_crate_b", [-2.0; 3], [2.0; 3]),
        ],
    );
    let villa = types_file_with_interiors("villa_types", &[], &[VILLA]);
    let incoming = |name: &'static str, bytes: &'static [u8]| Incoming {
        name,
        bytes,
        from_game: false,
        virtual_path: None,
    };
    let added = add_files(
        &folder,
        &[
            incoming("harbour.ymap", harbour.leak()),
            incoming("yard.ymap", yard.leak()),
            incoming("pier.ymap", pier.leak()),
            incoming("harbour_types.ytyp", types.leak()),
            incoming("villa_types.ytyp", villa.leak()),
        ],
        None,
    )
    .unwrap();
    assert_eq!(added.refused, Vec::<(String, String)>::new());
    folder
}

/// A room put between the hall and the kitchen of the villa, so the kitchen and the cellar are named one later.
fn add_room() -> Operation {
    Operation::AddRoom {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        room: Some(2),
        members: RoomMembers {
            name: Some("attic".into()),
            bb_min: Some([-5.0, -5.0, 3.0]),
            bb_max: Some([5.0, 5.0, 5.5]),
            timecycle_name: Some("villa_attic_dust".into()),
            floor_id: Some(1),
            ..RoomMembers::default()
        },
        attached_objects: Vec::new(),
    }
}

/// The portal between the hall and the kitchen taken out: each counts one portal fewer.
fn remove_portal() -> Operation {
    Operation::RemovePortal {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        portal: 1,
    }
}

/// The chair taken out of the villa: every later entity is named one earlier by the room or the portal that attaches it.
fn remove_interior_entity() -> Operation {
    Operation::RemoveInteriorEntity {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        entity: 1,
    }
}

/// The set of the party taken out with the two entities it holds.
fn remove_entity_set() -> Operation {
    Operation::RemoveEntitySet {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        set: 0,
    }
}

fn remove_time_cycle_modifier() -> Operation {
    Operation::RemoveTimeCycleModifier {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        modifier: 0,
    }
}

/// The table moved out of the kitchen into the set of the night, before the candle it holds.
fn move_entity_into_set() -> Operation {
    Operation::MoveEntityIntoSet {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        entity: 2,
        set: 1,
        location: 2,
        at: Some(0),
    }
}

/// Every file under `folder`, by its path.
fn files(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(dir: &Path, into: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, into);
            } else {
                into.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(folder, &mut found);
    found
}

fn pose(position: [f32; 3]) -> PoseData {
    PoseData {
        position,
        rotation: glam::Quat::from_rotation_z(1.1).to_array(),
        scale_xy: 2.0,
        scale_z: 0.75,
    }
}

fn place() -> Operation {
    Operation::PlaceEntity {
        source: HARBOUR.into(),
        entity: 1,
        pose: pose([420.0, -66.5, 12.25]),
        expects: None,
    }
}

fn remove_several(entities: &[usize]) -> Operation {
    Operation::RemoveEntities {
        source: HARBOUR.into(),
        expects: None,
        entities: entities.to_vec(),
        extents: None,
    }
}

/// The extents a removal is handed to state: none `harbour` states, and none its entities would grow it to.
const STATED: Extents = Extents {
    entities_extents_min: [-7.5, -8.5, -9.5],
    entities_extents_max: [300.0, 301.0, 302.0],
    streaming_extents_min: [-600.25, -600.5, -600.75],
    streaming_extents_max: [600.1, 600.2, 600.3],
};

/// A child and the entity that stands alone taken out of `harbour`, with the extents the map is to state afterwards.
fn remove_several_stating() -> Operation {
    Operation::RemoveEntities {
        source: HARBOUR.into(),
        expects: None,
        entities: vec![1, 3],
        extents: Some(STATED),
    }
}

/// The links of `pier` renumbered for the entity 1 taken out of `harbour`, which neither of its entities names.
fn renumber() -> Operation {
    Operation::RenumberForRemoved {
        source: PIER.into(),
        expects: None,
        removed: vec![1],
    }
}

fn remove(entity: usize) -> Operation {
    Operation::RemoveEntity {
        source: HARBOUR.into(),
        entity,
        extents: None,
        expects: None,
    }
}

/// The inverse of `operation`, once it is applied to the pack in `folder`.
fn inverse_of(folder: &Path, operation: &Operation) -> Operation {
    apply(folder, operation).expect("applies").inverse
}

/// One case: an operation to try on a fresh pack, which a case may first change.
type Case = fn(&Path) -> Operation;

/// ⚠ A variant with no case here fails `every_operation_followed_by_its_inverse_leaves_every_source_byte_for_byte_as_it_was`.
const CASES: &[Case] = &[
    // A pose past the extents: the inverse carries the record and the extents it grew.
    |_| place(),
    // A copy of the map's first entity, placed past the extents.
    |_| Operation::AddEntity {
        source: HARBOUR.into(),
        archetype: "prop_crate_b".into(),
        pose: pose([-300.0, 8.0, 1.0]),
        donor: None,
        expects: None,
    },
    // A copy of an entity of another map file, of an archetype known by its hash alone.
    |_| Operation::AddEntity {
        source: HARBOUR.into(),
        archetype: format!("hash_{:08X}", or_io::string_hash(b"prop_crate_a")),
        pose: pose([20.0, 20.0, 1.0]),
        donor: Some(EntityAddress {
            source: YARD.into(),
            index: 0,
        }),
        expects: None,
    },
    // The LOD parent of two: both lose their parent and the later ones move down.
    |_| remove(0),
    // A child in the middle: its parent counts one fewer.
    |_| remove(1),
    |folder| inverse_of(folder, &remove(0)),
    |folder| inverse_of(folder, &remove(1)),
    // A child and the entity that stands alone, named last first: the parent counts one fewer and nothing is renumbered twice.
    |_| remove_several(&[3, 1]),
    // The LOD parent and one of its two children: the other child is left with no parent, and moves down by one.
    |_| remove_several(&[0, 2]),
    |folder| inverse_of(folder, &remove_several(&[3, 1])),
    |folder| inverse_of(folder, &remove_several(&[0, 2])),
    // A removal handed extents, and its inverse, which carries the extents it replaced.
    |_| remove_several_stating(),
    |folder| inverse_of(folder, &remove_several_stating()),
    |_| Operation::SetNumChildren {
        source: HARBOUR.into(),
        expects: None,
        entity: 3,
        num_children: 5,
    },
    // The link of `pier` to the entity 3 of `harbour` names 2; its link to 0 stays.
    |_| renumber(),
    |folder| inverse_of(folder, &renumber()),
    |folder| inverse_of(folder, &place()),
    // An archetype of an entity changed, as the record a person edited: no extents move.
    |folder| {
        let mut entity = read_entity(&folder.join(HARBOUR), 3).unwrap();
        entity.archetype_name = or_io::meta::instance::HashedString::new("prop_crate_a");
        entity.lod_dist = 55.5;
        Operation::ReplaceEntity {
            source: HARBOUR.into(),
            entity: 3,
            record: Record::entity(&entity).unwrap(),
            extents: None,
            expects: None,
        }
    },
    // Entity 3 stands past the extents the map states.
    |_| Operation::GrowExtents {
        source: HARBOUR.into(),
        expects: None,
    },
    |_| Operation::SetExtents {
        source: HARBOUR.into(),
        extents: Extents {
            entities_extents_min: [-1.5, -2.5, -3.5],
            entities_extents_max: [200.0, 201.0, 202.0],
            streaming_extents_min: [-400.25, -400.5, -400.75],
            streaming_extents_max: [0.1, 0.2, 0.3],
        },
        expects: None,
    },
    |_| Operation::AddArchetype {
        source: TYPES.into(),
        name: "prop_new_crate".into(),
        asset: Some("prop_new_crate_lod".into()),
        donor: Some(EntityAddress {
            source: TYPES.into(),
            index: 1,
        }),
        expects: None,
    },
    |_| Operation::RemoveArchetype {
        source: TYPES.into(),
        archetype: 0,
        expects: None,
    },
    |folder| {
        inverse_of(
            folder,
            &Operation::RemoveArchetype {
                source: TYPES.into(),
                archetype: 0,
                expects: None,
            },
        )
    },
    |folder| {
        let mut archetype = read_archetype(&folder.join(TYPES), 1).unwrap();
        archetype.bb_max.z = 7.125;
        archetype.name = or_io::meta::instance::HashedString::new("prop_crate_c");
        Operation::ReplaceArchetype {
            source: TYPES.into(),
            archetype: 1,
            record: Record::archetype(&archetype).unwrap(),
            expects: None,
        }
    },
    |folder| {
        let xml = std::fs::read_to_string(folder.join(YARD).join("metadata.xml")).unwrap();
        let rewritten = xml.replace("contentFlags value=\"65\"", "contentFlags value=\"66\"");
        assert_ne!(rewritten, xml);
        Operation::RewriteSource {
            source: YARD.into(),
            xml: rewritten,
            expects: None,
        }
    },
    // The operations of an interior, each on the villa as it was imported.
    |_| add_room(),
    |folder| inverse_of(folder, &add_room()),
    |_| Operation::SetRoom {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        room: 2,
        members: RoomMembers {
            name: Some("scullery".into()),
            bb_max: Some([13.5, 5.0, 3.0]),
            blend: Some(0.25),
            secondary_timecycle_name: Some("villa_steam".into()),
            flags: Some(96),
            exterior_visibilty_depth: Some(2),
            ..RoomMembers::default()
        },
    },
    // The cellar opens to the outside, before the two portals after the front door: it and the outside each count one more.
    |_| Operation::AddPortal {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        portal: Some(1),
        members: PortalMembers {
            room_from: Some(3),
            room_to: Some(0),
            flags: Some(8),
            opacity: Some(40),
            corners: Some(vec![
                [12.0, -1.0, -3.0],
                [12.0, 1.0, -3.0],
                [12.0, 1.0, -0.75],
                [12.0, -1.0, -0.75],
            ]),
            ..PortalMembers::default()
        },
        attached_objects: vec![3],
    },
    |_| remove_portal(),
    |folder| inverse_of(folder, &remove_portal()),
    // The portal of the cellar leads from the hall: the kitchen counts one fewer and the hall one more.
    |_| Operation::SetPortal {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        portal: 2,
        members: PortalMembers {
            room_from: Some(1),
            mirror_priority: Some(2),
            ..PortalMembers::default()
        },
    },
    // And its corners and its flags alone, which count nothing.
    |_| Operation::SetPortal {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        portal: 2,
        members: PortalMembers {
            flags: Some(0x2000),
            audio_occlusion: Some(0x1234_5678),
            corners: Some(vec![
                [8.5, 3.0, 0.0],
                [10.5, 3.0, 0.0],
                [10.5, 3.0, 2.5],
                [8.5, 3.0, 2.5],
            ]),
            ..PortalMembers::default()
        },
    },
    // The chair is attached to the portal of the kitchen too, before nothing: the first of its list.
    |_| Operation::AttachEntity {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        entity: 1,
        room: None,
        portal: Some(1),
        at: None,
    },
    // The shell leaves the hall, where it was the first of two.
    |_| Operation::DetachEntity {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        entity: 0,
        room: Some(1),
        portal: None,
    },
    // A copy of the table, in the cellar.
    |_| Operation::AddInteriorEntity {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        archetype_name: "prop_stool".into(),
        pose: pose([9.0, 1.0, -3.0]),
        donor: Some(2),
        room: Some(3),
    },
    |_| remove_interior_entity(),
    |folder| inverse_of(folder, &remove_interior_entity()),
    |_| Operation::AddEntitySet {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        set: Some(1),
        name: "villa_dawn".into(),
        entities: Vec::new(),
    },
    |_| remove_entity_set(),
    // The set put back with the two entities it held, each in its room.
    |folder| inverse_of(folder, &remove_entity_set()),
    |_| move_entity_into_set(),
    |folder| inverse_of(folder, &move_entity_into_set()),
    // The crate of the party leaves its set for the cellar, before the chair: every index from 1 up moves.
    |_| Operation::MoveEntityOutOfSet {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        set: 0,
        entity: 1,
        to: Some(1),
        attached: vec![Attached {
            room: Some(3),
            portal: None,
            at: Some(0),
        }],
    },
    |_| Operation::AddTimeCycleModifier {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        modifier: Some(1),
        name: "villa_noon".into(),
        sphere: [2.5, -1.0, 1.5, 3.25],
        percentage: 60.0,
        range: 2.5,
        start_hour: 11,
        end_hour: 14,
    },
    |_| remove_time_cycle_modifier(),
    |folder| inverse_of(folder, &remove_time_cycle_modifier()),
];

#[test]
fn a_map_file_emptied_of_its_entities_gets_them_back_from_the_inverse_of_what_emptied_it() {
    // ⚠ `yard` holds one entity. A map file with none declares no entity, and one is put back into it only where a schema snapshot
    // is staged, so the inverse given must be one that applies to the file as it is read again: the XML as it was, where none is.
    let emptying: [Operation; 2] = [
        Operation::RemoveEntity {
            source: YARD.into(),
            expects: None,
            entity: 0,
            extents: None,
        },
        Operation::RemoveEntities {
            source: YARD.into(),
            expects: None,
            entities: vec![0],
            extents: None,
        },
    ];
    for operation in emptying {
        let name = operation.name();
        let scratch = tempfile::tempdir().unwrap();
        let folder = pack(scratch.path());
        let before = files(&folder);
        let applied = apply(&folder, &operation).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(applied.edited.changed(), "{name}");
        apply(&folder, &applied.inverse)
            .unwrap_or_else(|e| panic!("the inverse of {name}, {}: {e}", applied.inverse.name()));
        assert!(
            files(&folder) == before,
            "{name}: the sources are not as they were after its inverse"
        );
    }
}

/// The names of the operations, as the type itself lists them when it refuses a name.
fn variants() -> BTreeSet<String> {
    let refused = serde_json::from_str::<Operation>(r#"{ "op": "no such operation" }"#)
        .unwrap_err()
        .to_string();
    let (_, listed) = refused
        .split_once("expected one of")
        .unwrap_or_else(|| panic!("the refusal lists the operations: {refused}"));
    listed
        .split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect()
}

#[test]
fn every_operation_followed_by_its_inverse_leaves_every_source_byte_for_byte_as_it_was() {
    let mut covered = BTreeSet::new();
    for (number, case) in CASES.iter().enumerate() {
        let scratch = tempfile::tempdir().unwrap();
        let folder = pack(scratch.path());
        let operation = case(&folder);
        let name = operation.name();
        covered.insert(name.to_string());

        let before = files(&folder);
        let applied =
            apply(&folder, &operation).unwrap_or_else(|e| panic!("case {number} ({name}): {e}"));
        let after = files(&folder);
        assert_ne!(after, before, "case {number} ({name}) changes a source");
        assert!(applied.edited.changed(), "case {number} ({name})");
        assert_eq!(
            after.get(&applied.edited.file),
            Some(&applied.edited.after),
            "case {number} ({name}) says what it wrote"
        );
        // The inverse says what to put back, and is the whole XML only for an operation that states XML.
        assert_eq!(
            applied.inverse.name() == "rewrite_source",
            name == "rewrite_source",
            "case {number} ({name}) is taken back by {}",
            applied.inverse.name()
        );

        let undone = apply(&folder, &applied.inverse)
            .unwrap_or_else(|e| panic!("the inverse of case {number} ({name}): {e}"));
        let restored = files(&folder);
        for (path, bytes) in &before {
            assert!(
                restored.get(path) == Some(bytes),
                "case {number} ({name}): {} is not as it was after its inverse",
                path.display()
            );
        }
        assert_eq!(
            restored.len(),
            before.len(),
            "case {number} ({name}) leaves no file behind"
        );

        // The inverse of the inverse does the operation again.
        apply(&folder, &undone.inverse)
            .unwrap_or_else(|e| panic!("case {number} ({name}) done again: {e}"));
        assert!(
            files(&folder) == after,
            "case {number} ({name}) done again writes what it wrote"
        );
    }
    let variants = variants();
    assert!(
        variants.contains("place_entity") && variants.len() > 1,
        "{variants:?}"
    );
    assert_eq!(
        covered, variants,
        "every operation has a case that its inverse takes back"
    );
}
