//! What a flush of GTA V's edit store writes, as the two suites that ask it share it: a move of the first child of the hand-built
//! ladder, compared with the game's file, the same after its inverse, and a move made for a state the source has left.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use or_job::{Cancel, Progress};
use or_maps::changes::{source_changes, EntityChange, MapChanges, SourceChanges};
use or_maps::store;
use or_world::contract::{Address, EditPlace, EditSession, Keys, Opening, WorldInstall};
use or_world::kept;
use or_world::kit::Fixture;
use or_world::model::Index;
use or_world_gta5::Addressed;

use crate::edit_fixture::{child, fixture, OWN_AT, OWN_SOURCE, TO};

/// What the source in `dir` changed of the game's file it was made of.
fn changes(dir: &Path) -> MapChanges {
    match source_changes(dir).expect("the source compares with its base") {
        SourceChanges::Map(changes) => changes,
        SourceChanges::Types(_) => panic!("{} is a map file", dir.display()),
    }
}

/// The hand-built install's store opened over its scratch project: what keeps both alive, the project's folder and the session.
fn opened() -> (Fixture, tempfile::TempDir, PathBuf, Box<dyn EditSession>) {
    let fixture = fixture();
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (cancel, progress) = (Cancel::new(), Progress::new());
    let opening = Opening {
        config: scratch.path(),
        keys: Keys::None,
        cancel: &cancel,
        progress: &progress,
    };
    let install = (fixture.title.open(&fixture.world, &opening)).expect("the world opens");
    let file = scratch.path().join("the.index");
    let (index, _) =
        kept::refresh(fixture.title.id(), &fixture.world, &*install, &file).expect("it links");
    let (install, index): (Arc<dyn WorldInstall>, Arc<Index>) = (install, Arc::new(index));
    let edit = fixture.edit.as_ref().expect("the fixture has a store");
    let folder = edit.folder.clone().expect("the store is a folder");
    let place = EditPlace {
        install: &install,
        index: &index,
        folder: Some(&folder),
    };
    let session = edit.title.open(&place).expect("the store opens");
    (fixture, scratch, folder, session)
}

/// Every file under `dir` with what it holds.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut left = vec![dir.to_path_buf()];
    while let Some(dir) = left.pop() {
        for entry in std::fs::read_dir(&dir).expect("the folder lists") {
            let path = entry.expect("an entry").path();
            match path.is_dir() {
                true => left.push(path),
                false => {
                    let held = std::fs::read(&path).expect("the file reads");
                    found.insert(path, held);
                }
            }
        }
    }
    found
}

/// Delete both children of the ladder, the second with the far model that then stands for nothing; each inverse, the last first, leaves every guard and, flushed, every byte of the sources as the imports made them.
pub fn a_delete_with_its_chain_and_its_inverse_leave_the_sources_as_imported() {
    let (_fixture, _scratch, folder, mut session) = opened();
    let at = child();
    let hd = Address(at.file.clone());
    let lod = Address("platform:/levels/m_lod.ymap".to_owned());
    let stood = [session.guard(&hd), session.guard(&lod)];

    let first = store::delete(
        &at,
        u64::from(crate::world_fixture::hash("hd_a")),
        stood[0].clone(),
    );
    let first = session.apply(&first).expect("the first child goes");
    // The far model stays for the second child, and its map states one child fewer.
    assert_eq!(first.maps.len(), 2);
    let second = Addressed {
        guid: crate::hand_built::CHILD_GUIDS[1],
        ..at
    };
    let op = store::delete(
        &second,
        u64::from(crate::world_fixture::hash("hd_b")),
        session.guard(&hd),
    );
    let second = session
        .apply(&op)
        .expect("the second goes with the far model");
    assert_eq!(second.maps.len(), 2);
    let imported = files(&folder.join("maps"));
    assert_ne!([session.guard(&hd), session.guard(&lod)], stood);

    session.apply(&second.inverse).expect("the inverse applies");
    session.apply(&first.inverse).expect("the inverse applies");
    assert_eq!([session.guard(&hd), session.guard(&lod)], stood);
    session.flush().expect("the flush writes");
    assert!(files(&folder.join("maps")) == imported, "a byte differs");
    for source in ["m_hd.metadata.src", "m_lod.metadata.src"] {
        assert!(changes(&folder.join("maps").join(source)).is_empty());
    }
}

/// A move made for a state the map file has left, in an envelope that guards another file in its place: refused, with nothing moved.
// One of the two binaries that share this module asks it.
#[allow(dead_code)]
pub fn a_move_whose_envelope_guards_another_file_than_it_names_is_refused() {
    let (_fixture, _scratch, _folder, mut session) = opened();

    let at = child();
    let address = Address(at.file.clone());
    let archetype = u64::from(crate::world_fixture::hash("hd_a"));
    let stood = session.guard(&address);
    let first = store::move_to(&at, archetype, [1.0, 2.0, 3.0], stood.clone());
    session.apply(&first).expect("the first move applies");
    let held = session.guard(&address);
    assert_ne!(held, stood, "the move left the file in another state");

    let mut second = store::move_to(&at, archetype, [4.0, 5.0, 6.0], stood);
    let other = Address("platform:/levels/m_lod.ymap".to_owned());
    second.at = vec![(other.clone(), session.guard(&other))];
    let refused = session.apply(&second);
    assert!(
        matches!(&refused, Err(or_world::contract::EditError::Malformed(_))),
        "{:?}",
        refused.map(|applied| applied.maps)
    );
    assert_eq!(session.guard(&address), held, "nothing was moved");
    second.at = Vec::new();
    assert!(session.apply(&second).is_err(), "no guard at all");
    assert_eq!(session.guard(&address), held);
}

/// Move the child through the store, flush, and hold the source to exactly that move; then the inverse, flushed, to no change.
pub fn a_move_flushed_is_that_move_and_its_inverse_flushed_is_no_change() {
    let (_fixture, _scratch, folder, mut session) = opened();

    // The move as the World screen makes one: the turn and the scales stay the file's.
    let at = child();
    let address = Address(at.file.clone());
    let archetype = u64::from(crate::world_fixture::hash("hd_a"));
    let op = store::move_to(&at, archetype, TO.to_array(), session.guard(&address));
    let applied = session.apply(&op).expect("the move applies");
    let source = folder.join("maps").join("m_hd.metadata.src");
    assert!(source.is_dir(), "the game's map became a source");
    assert!(
        changes(&source).is_empty(),
        "the move was written before a flush"
    );

    let written = session.flush().expect("the flush writes");
    let named: Vec<&Address> = written.iter().map(|wrote| &wrote.at).collect();
    assert_eq!(named, [&address]);
    assert!(written[0].bytes > 0);
    let now = changes(&source);
    assert!(now.added.is_empty() && now.deleted.is_empty() && now.root.is_empty());
    let [kept] = now.changed.as_slice() else {
        panic!("{} entities changed", now.changed.len());
    };
    assert_eq!(kept.base.guid, at.guid);
    assert_eq!(
        kept.changes,
        [EntityChange::Moved {
            from: [150.0, 0.0, 0.0],
            to: TO.to_array()
        }]
    );

    // Two moves made for one state of the source: the second finds another state, and is refused with nothing changed.
    let stood = session.guard(&address);
    let first = store::move_to(&at, archetype, [1.0, 2.0, 3.0], stood.clone());
    let second = store::move_to(&at, archetype, [4.0, 5.0, 6.0], stood);
    let moved = session.apply(&first).expect("the first of the two applies");
    let refused = session.apply(&second);
    assert!(
        matches!(&refused, Err(or_world::contract::EditError::Stale(at)) if *at == address),
        "{:?}",
        refused.map(|applied| applied.maps)
    );
    session.apply(&moved.inverse).expect("its inverse applies");

    // The inverse, flushed, leaves the source stating what the game's file states.
    session
        .apply(&applied.inverse)
        .expect("the inverse applies");
    session.flush().expect("the flush writes");
    assert!(changes(&source).is_empty());
}

/// An object added to the project's own map and flushed is in the map file a build of the project for a FiveM server streams, in a resource its manifest declares a map; the extents the file states hold the object as far as the game's type file says it is drawn.
pub fn an_object_added_to_the_projects_own_map_ships_in_a_build_for_a_fivem_server() {
    use or_io::decl::File;
    use or_maps::operation::PoseData;
    use or_project::content::Content;
    use or_project::{build, plan_with, BuildOptions, Container, Module, Origin, Output};

    let (_fixture, _scratch, folder, mut session) = opened();
    let source = Address(OWN_SOURCE.to_owned());
    let pose = PoseData {
        position: OWN_AT.to_array(),
        rotation: glam::Quat::IDENTITY.to_array(),
        scale_xy: 1.0,
        scale_z: 1.0,
    };
    let before = session.guard(&source);
    let op = store::add(OWN_SOURCE, "hd_a", pose, None, before.clone());
    let applied = session.apply(&op).expect("the object is added");
    assert_eq!(applied.inverse.at.len(), 1);
    assert_ne!(session.guard(&source), before, "the source holds an edit");
    // The same envelope again was made for a state the source has left.
    assert!(matches!(
        session.apply(&op),
        Err(or_world::contract::EditError::Stale(_))
    ));
    let written = session.flush().expect("the store flushes");
    let named: Vec<&str> = written.iter().map(|wrote| wrote.at.0.as_str()).collect();
    assert_eq!(named, [OWN_SOURCE]);
    drop(session);

    let container = Container {
        modules: vec![Module::maps("maps", "maps")],
        outputs: vec![Output::fivem_resource("build", "city", &["maps"])],
    };
    let handed: Vec<_> = (container.modules.iter())
        .map(|module| or_maps::MapPack.contribution_for(&folder, module, &container.outputs[0]))
        .collect();
    let planned = plan_with(&container, "build", &folder, &handed).expect("the build exists");
    assert_eq!(planned.problems, Vec::<String>::new());
    let paths: Vec<&str> = planned.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["fxmanifest.lua", "stream/world_added.ymap"]);
    let manifest = (planned.files.iter()).find(|f| f.path == "fxmanifest.lua");
    let Some(Origin::Document(manifest)) = manifest.map(|f| &f.origin) else {
        panic!("the resource's manifest is no document of the plan");
    };
    assert!(manifest.contains("this_is_a_map 'yes'"), "{manifest}");

    let cooker = |source: &Path, scratch: &Path| {
        or_source::cook::cook_source(source, scratch).map_err(or_source::cook::sentences)
    };
    let root = folder.join("build");
    let built =
        build(&planned, &root, &BuildOptions::default().with_cook(&cooker)).expect("it builds");
    assert_eq!(built.verification.problems, Vec::<String>::new());
    let shipped = std::fs::read(built.folder.join("stream/world_added.ymap")).expect("the map");
    let map = or_io::meta::typed::CMapData::from_bytes(&shipped).expect("a map file");
    let [entity] = map.entities.as_slice() else {
        panic!("{} entities ship", map.entities.len());
    };
    assert_eq!(
        entity.archetype_name.hash,
        crate::world_fixture::hash("hd_a")
    );
    let at = glam::Vec3::new(entity.position.x, entity.position.y, entity.position.z);
    assert_eq!(at, OWN_AT);
    // No type file of the project declares the model: the extents are the game's box of it, spread as far as the game draws it.
    let (low, high) = (map.streaming_extents_min, map.streaming_extents_max);
    let reach = glam::Vec3::new(high.x - low.x, high.y - low.y, high.z - low.z);
    assert!(reach.min_element() > 2.0, "{low:?} {high:?}");
    assert!(low.x < OWN_AT.x && OWN_AT.x < high.x && low.y < OWN_AT.y && OWN_AT.y < high.y);
}

/// An add goes to a map of the project's own, under a guard of that map: one into a source that holds a map of the game's, one whose envelope guards another file than its body names and one into a source the content lacks are each refused, with nothing added; and an object added after the last one was taken out states the guid that one stated, which nothing in the map then states twice.
// ⚠ One of the two suites that share this module runs it.
#[allow(dead_code)]
pub fn an_add_is_refused_outside_a_map_of_the_projects_own_and_a_guid_given_again_is_stated_once() {
    use or_io::decl::File;
    use or_maps::operation::PoseData;
    use or_world::contract::EditError;

    let (_fixture, _scratch, folder, mut session) = opened();
    let pose = |x: f32| PoseData {
        position: (OWN_AT + glam::Vec3::X * x).to_array(),
        rotation: glam::Quat::IDENTITY.to_array(),
        scale_xy: 1.0,
        scale_z: 1.0,
    };
    let own = Address(OWN_SOURCE.to_owned());

    // The first move of the child makes a source of the game's map, which is no map of the project's own.
    let at = child();
    let archetype = u64::from(crate::world_fixture::hash("hd_a"));
    let game = Address(at.file.clone());
    let moved = store::move_to(&at, archetype, TO.to_array(), session.guard(&game));
    session.apply(&moved).expect("the child moves");
    let imported = "m_hd.metadata.src";
    let guard = session.guard(&Address(imported.to_owned()));
    let into_the_games = store::add(imported, "hd_a", pose(0.0), None, guard);
    let Err(EditError::Refused(why)) = session.apply(&into_the_games) else {
        panic!("an object was added to a map of the game's");
    };
    assert!(why.contains("no map of the project's own"), "{why}");

    let mut elsewhere = store::add(OWN_SOURCE, "hd_a", pose(0.0), None, session.guard(&own));
    elsewhere.at = vec![(game.clone(), session.guard(&game))];
    assert!(matches!(
        session.apply(&elsewhere),
        Err(EditError::Malformed(_))
    ));

    let lacking = "no_such.metadata.src";
    let guard = session.guard(&Address(lacking.to_owned()));
    let nowhere = store::add(lacking, "hd_a", pose(0.0), None, guard);
    assert!(matches!(
        session.apply(&nowhere),
        Err(EditError::NoSuchAddress(Address(named))) if named == lacking
    ));
    // Nothing went into the project's own map, which states no box while it places nothing.
    let rows = session.own_maps();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].label.as_str(), rows[0].boxes), (OWN_SOURCE, None));

    let add = |session: &mut dyn EditSession, x: f32| {
        let op = store::add(OWN_SOURCE, "hd_a", pose(x), None, session.guard(&own));
        session.apply(&op).expect("the object is added")
    };
    let first = add(&mut *session, 0.0);
    let second = add(&mut *session, 1.0);
    session.apply(&second.inverse).expect("the second goes");
    let third = add(&mut *session, 2.0);
    assert!(session.own_maps()[0].boxes.is_some());
    session.flush().expect("the store flushes");
    let stated = |folder: &Path| {
        let source = folder.join("maps").join(OWN_SOURCE);
        let bytes = or_maps::facts::cooked(&source).expect("the source cooks");
        let map = or_io::meta::typed::CMapData::from_bytes(&bytes).expect("to a map");
        let entities = map.entities.iter();
        entities.map(|e| (e.guid, e.position.x)).collect::<Vec<_>>()
    };
    // One more than the largest guid left: the guid of the object taken out, on the one that came after.
    assert_eq!(
        stated(&folder),
        [(1, OWN_AT.x), (2, OWN_AT.x + 2.0)],
        "the first and the third, each under its own guid"
    );
    session.apply(&third.inverse).expect("the third goes");
    session.apply(&first.inverse).expect("the first goes");
    session.flush().expect("the store flushes");
    assert_eq!(stated(&folder), []);
}

/// An object taken out of the project's own map is put back by the inverse of the deletion, drawn again and written: one built there, and one that is a copy of another.
// ⚠ Each of the two suites that share this module runs it: with a snapshot installed the inverse was once refused.
pub fn an_object_taken_out_of_the_projects_own_map_is_put_back_by_the_inverse_and_written() {
    use or_io::decl::File;
    use or_maps::operation::{EntityAddress, PoseData};

    let (_fixture, _scratch, folder, mut session) = opened();
    let own = Address(OWN_SOURCE.to_owned());
    let archetype = u64::from(crate::world_fixture::hash("hd_a"));
    let add = |session: &mut dyn EditSession, x: f32, donor: Option<EntityAddress>| {
        let pose = PoseData {
            position: (OWN_AT + glam::Vec3::X * x).to_array(),
            rotation: glam::Quat::IDENTITY.to_array(),
            scale_xy: 1.0,
            scale_z: 1.0,
        };
        let op = store::add(OWN_SOURCE, "hd_a", pose, donor, session.guard(&own));
        session.apply(&op).expect("the object is added")
    };
    let built = add(&mut *session, 0.0, None);
    let first = EntityAddress {
        source: OWN_SOURCE.to_owned(),
        index: 0,
    };
    add(&mut *session, 1.0, Some(first));
    add(&mut *session, 2.0, None);
    let map = built.maps[0];
    let drawn = |session: &dyn EditSession| session.body(map).map(|body| body.nodes().len());
    assert_eq!(drawn(&*session), Some(3));

    // The last, built there, and then the copy: each goes and comes back at its place under its guid.
    for (place, guid) in [(2, 3), (1, 2)] {
        let at = Addressed {
            file: OWN_SOURCE.to_owned(),
            project: true,
            place,
            guid,
            inside: None,
        };
        let gone = store::delete(&at, archetype, session.guard(&own));
        let gone = session.apply(&gone).expect("the object goes");
        assert_eq!(drawn(&*session), Some(2));
        session
            .apply(&gone.inverse)
            .expect("the inverse puts it back");
        assert_eq!(drawn(&*session), Some(3));
    }
    session.flush().expect("the store flushes");
    let source = folder.join("maps").join(OWN_SOURCE);
    let bytes = or_maps::facts::cooked(&source).expect("the source cooks");
    let written = or_io::meta::typed::CMapData::from_bytes(&bytes).expect("to a map");
    let stated: Vec<_> = (written.entities.iter())
        .map(|e| (e.guid, e.position.x))
        .collect();
    assert_eq!(
        stated,
        [(1, OWN_AT.x), (2, OWN_AT.x + 1.0), (3, OWN_AT.x + 2.0)]
    );
}

/// An inverse whose record holds a member that the class of an entity lacks in a map made from nothing is refused, and whole: the map would not save, so the session is left holding it as the deletion left it; and the inverse as the deletion made it, whose record holds no such member whatever snapshot is installed, puts the object back.
// ⚠ Each of the two suites that share this module runs it: with a snapshot installed the record of a deletion was once laid out by the snapshot's class, with the member this test puts in by hand.
pub fn an_inverse_whose_record_the_projects_own_map_cannot_hold_is_refused_whole_and_the_deletions_own_puts_the_object_back(
) {
    use or_io::decl::File;
    use or_io::meta::Value;
    use or_maps::operation::{Operation, PoseData};
    use or_world::contract::{EditError, Envelope};

    let (_fixture, _scratch, folder, mut session) = opened();
    let own = Address(OWN_SOURCE.to_owned());
    let archetype = u64::from(crate::world_fixture::hash("hd_a"));
    let mut maps = Vec::new();
    for x in [0.0, 1.0] {
        let pose = PoseData {
            position: (OWN_AT + glam::Vec3::X * x).to_array(),
            rotation: glam::Quat::IDENTITY.to_array(),
            scale_xy: 1.0,
            scale_z: 1.0,
        };
        let op = store::add(OWN_SOURCE, "hd_a", pose, None, session.guard(&own));
        maps = session.apply(&op).expect("the object is added").maps;
    }
    let at = Addressed {
        file: OWN_SOURCE.to_owned(),
        project: true,
        place: 1,
        guid: 2,
        inside: None,
    };
    let gone = store::delete(&at, archetype, session.guard(&own));
    let gone = session.apply(&gone).expect("the object goes");

    let mut listed: serde_json::Value =
        serde_json::from_slice(&gone.inverse.body).expect("an inverse is a list of operations");
    let mut operations: Vec<Operation> =
        serde_json::from_value(listed["operations"].take()).expect("the operations of the list");
    let mut wider = 0;
    for operation in &mut operations {
        let records: Vec<&mut or_maps::operation::Record> = match operation {
            Operation::InsertEntity { record, .. } => vec![record],
            Operation::InsertEntities { entities, .. } => {
                entities.iter_mut().map(|put| &mut put.record).collect()
            }
            _ => Vec::new(),
        };
        for record in records {
            let (Value::Pointer(Some(entity)) | Value::Struct(entity)) = &mut record.0 else {
                panic!("a record is a struct");
            };
            let named = |(name, _): &(String, Value)| name.as_str() == "lodLevel";
            let stated = entity.fields.iter().any(named);
            assert!(!stated, "the record of a deletion states `lodLevel`");
            entity.set("lodLevel", Value::UInt(0));
            wider += 1;
        }
    }
    assert_eq!(wider, 1);
    listed["operations"] = serde_json::to_value(&operations).expect("operations have a JSON");
    let wider = Envelope {
        kind: gone.inverse.kind,
        at: gone.inverse.at.clone(),
        body: serde_json::to_vec(&listed)
            .expect("a list has a JSON")
            .into(),
    };
    let Err(EditError::Refused(why)) = session.apply(&wider) else {
        panic!("a record the map cannot hold was put into it");
    };
    assert!(why.contains("the save would drop it"), "{why}");
    let drawn = |session: &dyn EditSession| session.body(maps[0]).map(|body| body.nodes().len());
    assert_eq!(drawn(&*session), Some(1));

    // ⚠ Under the guard the deletion left, which an edit the refusal left behind would have made stale.
    session
        .apply(&gone.inverse)
        .expect("the inverse puts it back");
    assert_eq!(drawn(&*session), Some(2));
    session.flush().expect("the store flushes");
    let source = folder.join("maps").join(OWN_SOURCE);
    let bytes = or_maps::facts::cooked(&source).expect("the source cooks");
    let written = or_io::meta::typed::CMapData::from_bytes(&bytes).expect("to a map");
    assert_eq!(written.entities.len(), 2);
}
