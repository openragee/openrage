//! A session holds the sources of a pack open as typed roots: a list of operations done through it and flushed once leaves every file
//! byte for byte as doing the list one by one leaves it, an operation it refuses and a flush that is refused change nothing, and an
//! inverse is refused when its source is not as the inverse states it.
//!
//! ⚠ The files are the crate's samples, so the clean checkout runs this.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use or_io::meta::instance::HashedString;
use or_maps::edit::{read_archetype, read_entity};
use or_maps::import::{add_files, Incoming};
use or_maps::operation::{
    apply, digest_of, Attached, EntityAddress, Error, Extents, Inserted, Operation, PortalMembers,
    PoseData, Record, RoomMembers, Session,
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

fn incoming(name: &'static str, bytes: Vec<u8>) -> Incoming<'static> {
    Incoming {
        name,
        bytes: bytes.leak(),
        from_game: false,
        virtual_path: None,
    }
}

/// A pack of one set made of `files`.
fn pack_of(dir: &Path, files: Vec<Incoming<'static>>) -> PathBuf {
    let folder = dir.join("maps");
    let added = add_files(&folder, &files, None).unwrap();
    assert_eq!(added.refused, Vec::<(String, String)>::new());
    folder
}

/// A pack of one set: `harbour`, whose entity 0 is the LOD parent of 1 and 2 and whose 3 stands alone past the extents it states,
/// `yard` with one entity, a type file of two crates, and a type file of one interior.
fn pack(dir: &Path) -> PathBuf {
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
    let types = types_file(
        "harbour_types",
        &[
            Archetype::new("prop_crate_a", [-1.0; 3], [1.0; 3]),
            Archetype::new("prop_crate_b", [-2.0; 3], [2.0; 3]),
        ],
    );
    pack_of(
        dir,
        vec![
            incoming("harbour.ymap", harbour),
            incoming("yard.ymap", yard),
            incoming("harbour_types.ytyp", types),
            incoming(
                "villa_types.ytyp",
                types_file_with_interiors("villa_types", &[], &[VILLA]),
            ),
        ],
    )
}

/// The pack of [`pack`] with `pier`, whose parent map is `harbour` and whose two entities name its entities 0 and 3 as their LOD parents.
fn pack_with_a_child_map(dir: &Path) -> PathBuf {
    let folder = pack(dir);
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
    let added = add_files(&folder, &[incoming("pier.ymap", pier)], None).unwrap();
    assert_eq!(added.refused, Vec::<(String, String)>::new());
    folder
}

/// Every file under `folder`, by its path inside it.
fn files(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, into: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, into);
            } else {
                let inside = path.strip_prefix(root).unwrap().to_path_buf();
                into.insert(inside, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(folder, folder, &mut found);
    found
}

/// A pack `make` makes, `N` times over as the same files: an import gives each source an id of its own, so the copies are of one import.
fn copies<const N: usize>(make: fn(&Path) -> PathBuf) -> ([tempfile::TempDir; N], [PathBuf; N]) {
    let scratch = [(); N].map(|()| tempfile::tempdir().unwrap());
    let first = make(scratch[0].path());
    let made = files(&first);
    let folders = std::array::from_fn(|at| {
        let folder = scratch[at].path().join("maps");
        for (inside, bytes) in &made {
            let file = folder.join(inside);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, bytes).unwrap();
        }
        folder
    });
    (scratch, folders)
}

/// The files of `one` that `other` does not hold with the same bytes, and the ones only `other` holds.
fn differing(one: &BTreeMap<PathBuf, Vec<u8>>, other: &BTreeMap<PathBuf, Vec<u8>>) -> Vec<PathBuf> {
    (one.iter())
        .filter(|(path, bytes)| other.get(*path) != Some(bytes))
        .map(|(path, _)| path.clone())
        .chain(other.keys().filter(|p| !one.contains_key(*p)).cloned())
        .collect()
}

fn pose(position: [f32; 3]) -> PoseData {
    PoseData {
        position,
        rotation: glam::Quat::from_rotation_z(1.1).to_array(),
        scale_xy: 2.0,
        scale_z: 0.75,
    }
}

fn place(source: &str, entity: usize, position: [f32; 3]) -> Operation {
    Operation::PlaceEntity {
        source: source.into(),
        entity,
        pose: pose(position),
        expects: None,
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

/// `operation` with no digest stated: what two ways of doing an operation give alike.
fn bare(operation: &Operation) -> Operation {
    let mut bare = operation.clone();
    bare.set_expects(None);
    bare
}

/// One step of a list: the operation to do next, which may read the pack as the steps before it left it on disk.
type Step = fn(&Path) -> Operation;

/// ⚠ A variant with no step here fails `a_list_done_through_a_session_and_flushed_once_leaves_what_doing_it_one_by_one_leaves`.
const STEPS: &[Step] = &[
    // Past the extents, with the boxes of the type file as it was imported.
    |_| place(HARBOUR, 1, [420.0, -66.5, 12.25]),
    |_| Operation::AddEntity {
        source: HARBOUR.into(),
        archetype: "prop_crate_b".into(),
        pose: pose([-300.0, 8.0, 1.0]),
        donor: None,
        expects: None,
    },
    // A copy of an entity of another source, which the session holds too.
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
    // The LOD parent of two.
    |_| remove(0),
    |folder| Operation::InsertEntity {
        source: HARBOUR.into(),
        entity: 1,
        record: Record::entity(&read_entity(&folder.join(YARD), 0).unwrap()).unwrap(),
        parent_num_children: None,
        children: Vec::new(),
        extents: None,
        expects: None,
    },
    |folder| {
        let mut entity = read_entity(&folder.join(HARBOUR), 2).unwrap();
        entity.archetype_name = HashedString::new("prop_crate_a");
        entity.lod_dist = 55.5;
        Operation::ReplaceEntity {
            source: HARBOUR.into(),
            entity: 2,
            record: Record::entity(&entity).unwrap(),
            extents: None,
            expects: None,
        }
    },
    |_| Operation::SetExtents {
        source: HARBOUR.into(),
        extents: Extents {
            entities_extents_min: [-1.5, -2.5, -3.5],
            entities_extents_max: [2.0, 2.5, 3.0],
            streaming_extents_min: [-4.25, -4.5, -4.75],
            streaming_extents_max: [0.1, 0.2, 0.3],
        },
        expects: None,
    },
    // The box of a crate grows: what the extents grow to hold after this is not what they would have held before.
    |folder| {
        let mut archetype = read_archetype(&folder.join(TYPES), 1).unwrap();
        archetype.bb_max.z = 77.125;
        Operation::ReplaceArchetype {
            source: TYPES.into(),
            archetype: 1,
            record: Record::archetype(&archetype).unwrap(),
            expects: None,
        }
    },
    |_| Operation::GrowExtents {
        source: HARBOUR.into(),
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
    // Of the archetype the step before declared.
    |_| Operation::AddEntity {
        source: HARBOUR.into(),
        archetype: "prop_new_crate".into(),
        pose: pose([900.0, 0.0, 0.0]),
        donor: None,
        expects: None,
    },
    |_| Operation::RemoveArchetype {
        source: TYPES.into(),
        archetype: 0,
        expects: None,
    },
    |folder| {
        let mut archetype = read_archetype(&folder.join(TYPES), 0).unwrap();
        archetype.name = HashedString::new("prop_crate_d");
        archetype.bb_min.x = -9.5;
        Operation::InsertArchetype {
            source: TYPES.into(),
            archetype: 0,
            record: Record::archetype(&archetype).unwrap(),
            expects: None,
        }
    },
    |_| place(HARBOUR, 0, [-777.0, 5.0, 3.0]),
    |_| place(YARD, 0, [60.0, 61.0, 1.0]),
    // The XML of a source the session holds with an operation done to it.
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
    |_| place(YARD, 0, [-90.0, 61.0, 1.0]),
    // Two entities at once, named last first, with one renumbering.
    |_| Operation::RemoveEntities {
        source: HARBOUR.into(),
        entities: vec![3, 1],
        extents: None,
        expects: None,
    },
    // Two copies of an entity of another source put in at once.
    |folder| {
        let record = Record::entity(&read_entity(&folder.join(YARD), 0).unwrap()).unwrap();
        let put = |entity| Inserted {
            entity,
            record: record.clone(),
            children: Vec::new(),
        };
        Operation::InsertEntities {
            source: HARBOUR.into(),
            entities: vec![put(2), put(1)],
            num_children: Vec::new(),
            extents: None,
            expects: None,
        }
    },
    |_| Operation::SetNumChildren {
        source: HARBOUR.into(),
        entity: 0,
        num_children: 7,
        expects: None,
    },
    // The links of `pier` into its parent map, for the entity 1 taken out of that map: the link to 3 names 2.
    |_| Operation::RenumberForRemoved {
        source: PIER.into(),
        removed: vec![1],
        expects: None,
    },
    // And for an entity put in at its start: both links name the one after.
    |_| Operation::RenumberForInserted {
        source: PIER.into(),
        inserted: vec![0],
        expects: None,
    },
    // The operations of an interior, each on the villa as the steps before it left it. The first four are held to be sure.
    |_| Operation::SetRoom {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        room: 2,
        members: RoomMembers {
            name: Some("scullery".into()),
            bb_max: Some([13.5, 5.0, 3.0]),
            timecycle_name: Some("villa_steam".into()),
            ..RoomMembers::default()
        },
    },
    |_| Operation::SetPortal {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        portal: 2,
        members: PortalMembers {
            flags: Some(0x2000),
            corners: Some(vec![
                [8.5, 3.0, 0.0],
                [10.5, 3.0, 0.0],
                [10.5, 3.0, 2.5],
                [8.5, 3.0, 2.5],
            ]),
            ..PortalMembers::default()
        },
    },
    |_| Operation::AttachEntity {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        entity: 1,
        room: None,
        portal: Some(1),
        at: Some(0),
    },
    |_| Operation::DetachEntity {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        entity: 1,
        room: Some(1),
        portal: None,
    },
    // An attic between the hall and the scullery, which with the cellar is named one later.
    |_| Operation::AddRoom {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        room: Some(2),
        members: RoomMembers {
            name: Some("attic".into()),
            bb_min: Some([-5.0, -5.0, 3.0]),
            bb_max: Some([5.0, 5.0, 5.5]),
            ..RoomMembers::default()
        },
        attached_objects: vec![1],
    },
    |_| Operation::AddPortal {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        portal: None,
        members: PortalMembers {
            room_from: Some(2),
            room_to: Some(1),
            corners: Some(vec![
                [0.0, 0.0, 3.0],
                [2.0, 0.0, 3.0],
                [2.0, 2.0, 3.0],
                [0.0, 2.0, 3.0],
            ]),
            ..PortalMembers::default()
        },
        attached_objects: Vec::new(),
    },
    // The portal of the cellar leads from the attic: the scullery counts one fewer and the attic one more.
    |_| Operation::SetPortal {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        portal: 2,
        members: PortalMembers {
            room_from: Some(2),
            ..PortalMembers::default()
        },
    },
    |_| Operation::RemovePortal {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        portal: 1,
    },
    // The scullery, which no portal names now and whose one entity of a set the step before it moves out.
    |_| Operation::MoveEntityOutOfSet {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        set: 0,
        entity: 0,
        to: Some(2),
        attached: vec![Attached {
            room: Some(4),
            portal: None,
            at: Some(0),
        }],
    },
    |_| Operation::RemoveRoom {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        room: 3,
    },
    |_| Operation::AddInteriorEntity {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        archetype_name: "prop_stool".into(),
        pose: pose([9.0, 1.0, -3.0]),
        donor: None,
        room: Some(3),
    },
    |_| Operation::RemoveInteriorEntity {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        entity: 0,
    },
    // A copy of the entity the villa holds first now, put in before it and into the hall.
    |folder| {
        let villa = read_archetype(&folder.join(VILLA_TYPES), 0).unwrap();
        let or_io::meta::typed::CBaseArchetypeDefAny::CMloArchetypeDef(villa) = villa else {
            panic!("the villa is an interior");
        };
        Operation::InsertInteriorEntity {
            source: VILLA_TYPES.into(),
            expects: None,
            archetype: 0,
            entity: 0,
            record: Record::entity(&villa.entities[0]).unwrap(),
            attached: vec![Attached {
                room: Some(1),
                portal: None,
                at: None,
            }],
        }
    },
    |_| Operation::AddEntitySet {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        set: None,
        name: "villa_dawn".into(),
        entities: Vec::new(),
    },
    |_| Operation::MoveEntityIntoSet {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        entity: 3,
        set: 2,
        location: 1,
        at: None,
    },
    |_| Operation::RemoveEntitySet {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        set: 1,
    },
    |_| Operation::AddTimeCycleModifier {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        modifier: None,
        name: "villa_noon".into(),
        sphere: [2.5, -1.0, 1.5, 3.25],
        percentage: 60.0,
        range: 2.5,
        start_hour: 11,
        end_hour: 14,
    },
    |_| Operation::RemoveTimeCycleModifier {
        source: VILLA_TYPES.into(),
        expects: None,
        archetype: 0,
        modifier: 0,
    },
];

/// The operations of an interior a session holds to be sure, and does with no save: members of a room, members of a portal that
/// leave its two rooms as they are, and an entity put into or taken out of one list. Every other one renumbers or counts, and is
/// done as `apply` does it.
fn of_an_interior_and_proven_at_once(operation: &Operation) -> bool {
    let rooms_stay =
        |members: &PortalMembers| members.room_from.is_none() && members.room_to.is_none();
    match operation {
        Operation::SetPortal { members, .. } => !rooms_stay(members),
        Operation::AddRoom { .. }
        | Operation::RemoveRoom { .. }
        | Operation::AddPortal { .. }
        | Operation::RemovePortal { .. }
        | Operation::AddInteriorEntity { .. }
        | Operation::RemoveInteriorEntity { .. }
        | Operation::InsertInteriorEntity { .. }
        | Operation::AddEntitySet { .. }
        | Operation::RemoveEntitySet { .. }
        | Operation::MoveEntityIntoSet { .. }
        | Operation::MoveEntityOutOfSet { .. }
        | Operation::AddTimeCycleModifier { .. }
        | Operation::RemoveTimeCycleModifier { .. } => true,
        _ => false,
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
    (listed.split('`').skip(1).step_by(2))
        .map(str::to_string)
        .collect()
}

#[test]
fn a_list_done_through_a_session_and_flushed_once_leaves_what_doing_it_one_by_one_leaves() {
    let (_scratch, [one_by_one, flushed_once, flushed_each]) = copies(pack_with_a_child_map);
    let imported = files(&one_by_one);
    assert_eq!(
        differing(&imported, &files(&flushed_once)),
        Vec::<PathBuf>::new(),
        "the three packs start as the same files"
    );
    let mut once = Session::open(&flushed_once).unwrap();
    let mut each = Session::open(&flushed_each).unwrap();
    let mut covered = BTreeSet::new();
    for (number, step) in STEPS.iter().enumerate() {
        let operation = step(&one_by_one);
        let name = operation.name();
        covered.insert(name.to_string());
        let applied = apply(&one_by_one, &operation)
            .unwrap_or_else(|e| panic!("step {number} ({name}), one by one: {e}"));
        assert!(
            applied.edited.changed(),
            "step {number} ({name}) changes its source"
        );
        for (session, way) in [
            (&mut once, "flushed once"),
            (&mut each, "flushed each time"),
        ] {
            let done = session
                .apply(&operation)
                .unwrap_or_else(|e| panic!("step {number} ({name}), {way}: {e}"));
            assert_eq!(done.added, applied.added, "step {number} ({name}), {way}");
            assert_eq!(
                bare(&done.inverse),
                bare(&applied.inverse),
                "step {number} ({name}), {way}: the session gives the inverse the proof gives"
            );
            assert_eq!(
                done.inverse
                    .expects()
                    .map(|d| d == applied.inverse.expects().unwrap()),
                // What a rewrite leaves is an XML, which has its digest, and so has what several entities put in at once leave, an
                // operation no session holds to be sure and does as `apply` does it, as it does the operations of an interior that
                // renumber or count; a root an operation changed has none yet.
                Some(
                    matches!(name, "rewrite_source" | "insert_entities")
                        || of_an_interior_and_proven_at_once(&operation)
                ),
                "step {number} ({name}), {way}"
            );
        }
        assert!(once.unwritten(), "step {number} ({name})");
        assert_eq!(
            differing(&imported, &files(&flushed_once)),
            Vec::<PathBuf>::new(),
            "step {number} ({name}): a session writes nothing before its flush"
        );
        let written = each.flush().unwrap();
        assert!(!each.unwritten());
        assert_eq!(
            differing(&files(&one_by_one), &files(&flushed_each)),
            Vec::<PathBuf>::new(),
            "step {number} ({name}): flushed after each operation"
        );
        let [written] = written.as_slice() else {
            panic!("step {number} ({name}) wrote {written:?}");
        };
        assert_eq!(written.source, operation.source());
        assert_eq!(
            written.file,
            flushed_each.join(operation.source()).join("metadata.xml")
        );
        assert_eq!(written.digest, digest_of(&applied.edited.after));
        assert_eq!(Some(written.digest.as_str()), applied.inverse.expects());
        assert!(written.proven, "step {number} ({name})");
    }
    assert_eq!(covered, variants(), "every operation has a step");

    let written = once.flush().unwrap();
    assert_eq!(
        differing(&files(&one_by_one), &files(&flushed_once)),
        Vec::<PathBuf>::new(),
        "one flush after the whole list"
    );
    assert_eq!(
        written
            .iter()
            .map(|w| w.source.as_str())
            .collect::<Vec<_>>(),
        [HARBOUR, TYPES, PIER, VILLA_TYPES, YARD]
    );
    for source in &written {
        assert_eq!(
            source.digest,
            digest_of(&std::fs::read(&source.file).unwrap())
        );
        assert!(source.proven, "{}", source.source);
    }
    assert!(!once.unwritten());
    assert_eq!(
        once.flush().unwrap(),
        [],
        "a flush with nothing to write writes nothing"
    );
}

#[test]
fn a_flush_the_disk_refuses_puts_back_what_it_wrote_and_the_roots_are_kept() {
    let (_scratch, [one_by_one, held]) = copies(pack);
    let imported = files(&held);
    let list = [
        place(HARBOUR, 1, [420.0, -66.5, 12.25]),
        place(YARD, 0, [60.0, 61.0, 1.0]),
    ];
    let mut session = Session::open(&held).unwrap();
    for operation in &list {
        apply(&one_by_one, operation).unwrap();
        session.apply(operation).unwrap();
    }
    // ⚠ A folder where the writer puts the XML before it renames it: `yard` is written after `harbour`, and cannot be.
    let in_the_way = held.join(YARD).join("metadata.xml.part");
    std::fs::create_dir(&in_the_way).unwrap();

    let refused = session.flush().unwrap_err();
    assert!(matches!(refused, Error::Write(_)), "{refused:?}");
    assert!(refused.to_string().contains("metadata.xml"), "{refused}");
    assert_eq!(
        differing(&imported, &files(&held)),
        Vec::<PathBuf>::new(),
        "the source written before the one that could not be is put back"
    );
    assert!(session.unwritten());

    std::fs::remove_dir(&in_the_way).unwrap();
    assert_eq!(session.flush().unwrap().len(), 2);
    assert_eq!(
        differing(&files(&one_by_one), &files(&held)),
        Vec::<PathBuf>::new()
    );
}

/// A screen holds a session for as long as it is open, and something else writes the sources meanwhile: the session names each
/// source that changed under it, reads again the one it did nothing to, and writes what it holds of the other over the file only
/// once it is told to keep it.
#[test]
fn a_source_changed_on_disk_under_a_session_is_named_and_read_again_or_kept_over_the_disk() {
    let (_scratch, [held, one_by_one]) = copies(pack);
    let mine = place(HARBOUR, 1, [420.0, -66.5, 12.25]);
    let mut session = Session::open(&held).unwrap();
    session.apply(&mine).unwrap();
    // `yard` is held with nothing left to write: an edit and what takes it back.
    let there = session.apply(&place(YARD, 0, [60.0, 61.0, 1.0])).unwrap();
    session.apply(&there.inverse).unwrap();
    assert_eq!(session.changed_on_disk(), Vec::<String>::new());
    let at = |source: &str, index| EntityAddress {
        source: source.to_string(),
        index,
    };
    // The session reads through what it holds, which the disk does not hold yet.
    assert_eq!(session.entity(&at(HARBOUR, 1)).unwrap().position.x, 420.0);
    assert_eq!(
        read_entity(&held.join(HARBOUR), 1).unwrap().position.x,
        14.0
    );
    let crates = session.archetype(&at(TYPES, 1)).unwrap();
    assert!(crates.name == "prop_crate_b");
    let past = session.entity(&at(HARBOUR, 9)).unwrap_err();
    assert!(
        matches!(&past, Error::Source { at, .. } if at == HARBOUR),
        "{past:?}"
    );

    // Something that is not the session edits both sources.
    apply(&held, &place(YARD, 0, [-7.0, 8.0, 9.0])).unwrap();
    apply(&held, &place(HARBOUR, 2, [1.0, 2.0, 3.0])).unwrap();
    let outside = files(&held);
    assert_eq!(session.changed_on_disk(), [HARBOUR, YARD]);
    assert!(session.holds_unwritten(HARBOUR) && !session.holds_unwritten(YARD));
    let refused = session.flush().unwrap_err();
    assert!(
        matches!(&refused, Error::Changed { at } if at == HARBOUR),
        "{refused:?}"
    );

    // The one it did nothing to is read again, and an inverse given for what it held is refused.
    session.read_again(YARD);
    assert_eq!(session.entity(&at(YARD, 0)).unwrap().position.x, -7.0);
    let stale = session.apply(&there.inverse).unwrap_err();
    assert!(matches!(stale, Error::Stale { .. }), "{stale:?}");
    assert_eq!(session.changed_on_disk(), [HARBOUR]);

    // The other is kept over the disk: the flush writes what the session held, and the edit made outside it is gone.
    session.keep_over_the_disk(HARBOUR);
    assert_eq!(session.changed_on_disk(), Vec::<String>::new());
    assert_eq!(differing(&outside, &files(&held)), Vec::<PathBuf>::new());
    let [written] = session.flush().unwrap().try_into().unwrap();
    assert_eq!(written.source, HARBOUR);
    apply(&one_by_one, &mine).unwrap();
    apply(&one_by_one, &place(YARD, 0, [-7.0, 8.0, 9.0])).unwrap();
    assert_eq!(
        differing(&files(&one_by_one), &files(&held)),
        Vec::<PathBuf>::new(),
        "`harbour` holds the session's edit alone, and `yard` the one made outside"
    );
}

/// Do `operation` one by one in a pack and through a session in another, both made by `make`: the two give one inverse, and each
/// way's, applied newest first to what that way wrote, puts every byte back.
fn the_two_ways_give_one_inverse(
    make: fn(&Path) -> PathBuf,
    operations: &[&dyn Fn(&Path) -> Operation],
    taken_back_by: &[&str],
) {
    let (_scratch, [one_by_one, held]) = copies(make);
    let before = files(&held);
    let mut session = Session::open(&held).unwrap();
    let mut inverses = Vec::new();
    let mut on_disk = Vec::new();
    for (operation, by) in operations.iter().zip(taken_back_by) {
        let operation = operation(&one_by_one);
        let applied = apply(&one_by_one, &operation).unwrap();
        let done = session.apply(&operation).unwrap();
        assert_eq!(applied.inverse.name(), *by, "{}", operation.name());
        assert_eq!(
            bare(&done.inverse),
            bare(&applied.inverse),
            "{}",
            operation.name()
        );
        inverses.push(done.inverse);
        on_disk.push(applied.inverse);
    }
    session.flush().unwrap();
    assert_eq!(
        differing(&files(&one_by_one), &files(&held)),
        Vec::<PathBuf>::new()
    );
    for inverse in inverses.iter().rev() {
        session.apply(inverse).unwrap();
    }
    session.flush().unwrap();
    assert_eq!(differing(&before, &files(&held)), Vec::<PathBuf>::new());
    // ⚠ Each one by one reads the source again from the XML the operation before it wrote, which is not the file the inverse was proven on.
    for inverse in on_disk.iter().rev() {
        apply(&one_by_one, inverse)
            .unwrap_or_else(|e| panic!("the inverse {} one by one: {e}", inverse.name()));
    }
    assert_eq!(
        differing(&before, &files(&one_by_one)),
        Vec::<PathBuf>::new()
    );
}

/// A file read again from the XML an operation wrote names no class it holds no record of, and saves no record of one: the inverse of
/// the operation that took the last record of a class out is the XML, in a session as one by one.
#[test]
fn the_last_record_of_a_class_taken_out_of_a_file_is_put_back_by_the_xml() {
    let take_out = |source: &'static str, entity| {
        move |_: &Path| Operation::RemoveEntity {
            source: source.into(),
            entity,
            extents: None,
            expects: None,
        }
    };
    let archetype_out = |archetype| {
        move |_: &Path| Operation::RemoveArchetype {
            source: TYPES.into(),
            archetype,
            expects: None,
        }
    };
    // The one entity of `yard`; in `harbour`, every entity but the last is put back as a record.
    the_two_ways_give_one_inverse(pack, &[&take_out(YARD, 0)], &["rewrite_source"]);
    the_two_ways_give_one_inverse(
        pack,
        &[
            &take_out(HARBOUR, 3),
            &take_out(HARBOUR, 0),
            &take_out(HARBOUR, 1),
            &take_out(HARBOUR, 0),
        ],
        &[
            "insert_entity",
            "insert_entity",
            "insert_entity",
            "rewrite_source",
        ],
    );
    the_two_ways_give_one_inverse(
        pack,
        &[&archetype_out(1), &archetype_out(0)],
        &["insert_archetype", "rewrite_source"],
    );

    // What the file no longer names, neither way adds to it: a session keeps no root that still could. The first entity of a map
    // that holds none is built and no copy, and these samples are RBM, whose class carries a signature nothing derives.
    let (_scratch, [one_by_one, held]) = copies(pack);
    let add = Operation::AddEntity {
        source: YARD.into(),
        archetype: "prop_crate_a".into(),
        pose: pose([1.0, 2.0, 3.0]),
        donor: Some(EntityAddress {
            source: HARBOUR.into(),
            index: 0,
        }),
        expects: None,
    };
    let mut session = Session::open(&held).unwrap();
    apply(&one_by_one, &take_out(YARD, 0)(&one_by_one)).unwrap();
    session.apply(&take_out(YARD, 0)(&held)).unwrap();
    session.flush().unwrap();
    let emptied = files(&held);
    assert_eq!(
        differing(&files(&one_by_one), &emptied),
        Vec::<PathBuf>::new()
    );
    let one = apply(&one_by_one, &add).unwrap_err().to_string();
    assert!(one.contains("signature"), "{one}");
    // ⚠ At the operation and not at the flush: a record built here is saved before it is kept, since nothing else shows the file
    // lays it out, and a root left holding one it cannot save could not give the record its removal carries.
    let refused = session.apply(&add).unwrap_err();
    assert!(
        matches!(
            &refused,
            Error::Refused { name: "add_entity", at, why } if at == YARD && why.contains("signature")
        ),
        "{refused:?}"
    );
    assert!(!session.unwritten());
    assert_eq!(session.flush().unwrap(), Vec::new());
    assert_eq!(differing(&emptied, &files(&held)), Vec::<PathBuf>::new());
}
