//! Three things meet in `or_maps::operation`: a session that holds the sources open, the deletion of an entity with its chain
//! across files, and what an operation does where the pack holds less than it reads. Each is held here through the other two: a
//! chain deletion done through a session and taken back by its inverses leaves every byte, the links of a child map are
//! renumbered so the rule that names a broken one stays silent, and a session says and does what one by one says and does for an
//! archetype the pack does not declare, a type file that does not cook and the first record of a file that holds none.
//!
//! ⚠ The files are the crate's samples and what `or_world_gta5::create` makes, so the clean checkout runs this.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use or_maps::delete;
use or_maps::edit::read_entity;
use or_maps::import::{add_files, Incoming};
use or_maps::operation::{apply, EntityAddress, Error, Operation, PoseData, Record, Session};
use or_maps::sample::{child_map_file, map_file, Entity};

const SLOD: &str = "city_slod.metadata.src";
const LOD: &str = "city_lod.metadata.src";
const CITY: &str = "city.metadata.src";

/// A pack of the files `files`, by the name each ships under.
fn pack_of(dir: &Path, files: &[(&str, Vec<u8>)]) -> PathBuf {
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
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale_xy: 1.0,
        scale_z: 1.0,
    }
}

fn at(source: &str, index: usize) -> EntityAddress {
    EntityAddress {
        source: source.to_string(),
        index,
    }
}

/// An entity that names the entity `parent` of the parent map as its LOD parent.
fn under<'a>(archetype: &'a str, position: [f32; 3], guid: u32, parent: i32) -> Entity<'a> {
    Entity {
        parent,
        in_parent_map: true,
        ..Entity::at(archetype, position, guid)
    }
}

/// Three map files, each the parent map of the next. `city_slod` holds a block that stands for the far models of the tower and of
/// the row, and a far model of the shed's far model; `city_lod` holds those three far models, each under `city_slod`; `city` holds
/// the tower, two houses and the shed, each under its far model in `city_lod`, and a length of fence under a far model of its own
/// file.
fn city(dir: &Path) -> PathBuf {
    let extents = ([0.0; 3], [100.0; 3]);
    let slod = map_file(
        "city_slod",
        &[
            Entity {
                children: 2,
                ..Entity::at("slod_block", [10.0, 10.0, 0.0], 101)
            },
            Entity {
                children: 1,
                ..Entity::at("slod_far", [90.0, 10.0, 0.0], 102)
            },
        ],
        extents,
    );
    let lod = child_map_file(
        "city_lod",
        "city_slod",
        &[
            Entity {
                children: 1,
                ..under("lod_tower", [10.0, 10.0, 0.0], 201, 0)
            },
            Entity {
                children: 2,
                ..under("lod_row", [20.0, 10.0, 0.0], 202, 0)
            },
            Entity {
                children: 1,
                ..under("lod_shed", [90.0, 10.0, 0.0], 203, 1)
            },
        ],
        extents,
    );
    let city = child_map_file(
        "city",
        "city_lod",
        &[
            under("tower", [10.0, 12.0, 3.0], 301, 0),
            under("house", [18.0, 10.0, 0.0], 302, 1),
            under("house", [22.0, 10.0, 0.0], 303, 1),
            under("shed", [90.0, 10.0, 0.0], 304, 2),
            Entity {
                children: 1,
                ..Entity::at("fence_far", [70.0, 70.0, 0.0], 305)
            },
            Entity {
                parent: 4,
                ..Entity::at("fence", [70.0, 70.0, 0.0], 306)
            },
        ],
        extents,
    );
    pack_of(
        dir,
        &[
            ("city_slod.ymap", slod),
            ("city_lod.ymap", lod),
            ("city.ymap", city),
        ],
    )
}

/// The tower and the shed of `city`: the far model of each goes with it, the far model of the shed's far model too, and the block
/// stays, since it still stands for the row.
fn tower_and_shed() -> [EntityAddress; 2] {
    [at(CITY, 0), at(CITY, 3)]
}

/// A deletion planned for a screen that holds a session is of the files as the session holds them: an entity taken out and not yet
/// written has moved the indexes the plan names.
#[test]
fn a_deletion_planned_in_a_session_is_of_the_files_as_the_session_holds_them() {
    let (_scratch, [one_by_one, held]) = copies(city);
    let mut session = Session::open(&held).unwrap();
    assert_eq!(
        delete::plan_in(&mut session, &tower_and_shed()).unwrap(),
        delete::plan(&held, &tower_and_shed()).unwrap(),
        "with nothing done, the session holds what the disk holds"
    );
    // The first house is taken out, in the session and not on its disk: the shed is entity 2 of `city` from here on.
    let house = Operation::RemoveEntity {
        source: CITY.into(),
        expects: None,
        entity: 1,
        extents: None,
    };
    session.apply(&house).unwrap();
    apply(&one_by_one, &house).unwrap();
    let shed = [at(CITY, 2)];
    let planned = delete::plan_in(&mut session, &shed).unwrap();
    assert_eq!(planned, delete::plan(&one_by_one, &shed).unwrap());
    let gone: Vec<(String, String)> = (planned.goes.iter())
        .map(|going| {
            (
                going.entity.at.source.clone(),
                going.entity.archetype.shown(),
            )
        })
        .collect();
    let named = |source: &str, archetype: &str| {
        let hash = or_io::string_hash(archetype.as_bytes());
        (source.to_string(), or_maps::Name::of(hash).shown())
    };
    assert_eq!(
        gone,
        [
            named(CITY, "shed"),
            named(LOD, "lod_shed"),
            named(SLOD, "slod_far")
        ],
        "the shed with its two far models"
    );
    assert_ne!(
        delete::plan(&held, &shed).unwrap(),
        planned,
        "the disk of the session still holds the house, and names it by that index"
    );

    delete::apply_in(&mut session, &planned).unwrap();
    session.flush().unwrap();
    delete::apply(&one_by_one, &planned).unwrap();
    assert_eq!(
        differing(&files(&one_by_one), &files(&held)),
        Vec::<PathBuf>::new()
    );
}

/// The deletion of the far model of the row of `city`, planned before a third house is put under that far model: a plan that is
/// stale, whose last operation, the renumbering of `city`, is refused because the new house still names what goes.
fn a_stale_plan(folder: &Path) -> Vec<Operation> {
    let planned = delete::plan(folder, &[at(LOD, 1)]).unwrap();
    assert_eq!(planned.operations.len(), 4, "{:?}", planned.operations);
    let house = Record::entity(&read_entity(&folder.join(CITY), 1).unwrap()).unwrap();
    apply(
        folder,
        &Operation::InsertEntity {
            source: CITY.into(),
            expects: None,
            entity: 6,
            record: house,
            parent_num_children: None,
            children: Vec::new(),
            extents: None,
        },
    )
    .unwrap();
    assert_eq!(read_entity(&folder.join(CITY), 6).unwrap().parent_index, 1);
    planned.operations
}

#[test]
fn a_session_dropped_after_a_refusal_writes_nothing_of_what_it_did_before_it_and_one_that_is_flushed_does(
) {
    let (_scratch, [dropped, flushed, sound, whole]) = copies(city);
    let stale = a_stale_plan(&dropped);
    for folder in [&flushed, &sound, &whole] {
        assert_eq!(a_stale_plan(folder), stale);
    }
    let before = files(&dropped);
    let by_hand = |session: &mut Session| {
        let stopped = (stale.iter()).try_for_each(|operation| session.apply(operation).map(|_| ()));
        assert!(matches!(stopped, Err(Error::Refused { .. })), "{stopped:?}");
        assert!(
            session.unwritten(),
            "three operations of a deletion that is sound only whole"
        );
    };
    let moved = Operation::PlaceEntity {
        source: SLOD.into(),
        expects: None,
        entity: 0,
        pose: pose([11.0, 10.0, 0.0]),
    };
    let xml_of_slod = [Path::new(SLOD).join("metadata.xml")];

    // Dropping a session never writes to disk, whether an operation was refused or not.
    {
        let mut session = Session::open(&dropped).unwrap();
        by_hand(&mut session);
    }
    assert_eq!(differing(&before, &files(&dropped)), Vec::<PathBuf>::new());

    // Calling flush explicitly writes what was done; further unwritten edits dropped afterwards are not written.
    {
        let mut session = Session::open(&flushed).unwrap();
        by_hand(&mut session);
        assert_eq!(session.flush().unwrap().len(), 3);
        let after = files(&flushed);
        assert_eq!(differing(&before, &after).len(), 3);
        session.apply(&moved).unwrap();
        drop(session);
        assert_eq!(differing(&after, &files(&flushed)), Vec::<PathBuf>::new());
    }

    // A sound session dropped without flush writes nothing; calling flush writes the edit.
    {
        let mut session = Session::open(&sound).unwrap();
        session.apply(&moved).unwrap();
    }
    assert_eq!(differing(&before, &files(&sound)), Vec::<PathBuf>::new());
    {
        let mut session = Session::open(&sound).unwrap();
        session.apply(&moved).unwrap();
        session.flush().unwrap();
    }
    assert_eq!(differing(&before, &files(&sound)), xml_of_slod);

    // A list refused and taken back whole leaves the session as it was before the list: flushing writes what was done before the list.
    {
        let mut session = Session::open(&whole).unwrap();
        session.apply(&moved).unwrap();
        session.apply_all(&stale).unwrap_err();
        session.flush().unwrap();
    }
    assert_eq!(differing(&before, &files(&whole)), xml_of_slod);
}
