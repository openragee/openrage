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
// ⚠ One of the two suites that share this module runs it.
#[allow(dead_code)]
pub fn an_object_added_to_the_projects_own_map_ships_in_a_build_for_a_fivem_server() {
    use or_io::decl::File;
    use or_maps::operation::PoseData;
    use or_project::content::Content;
    use or_project::{build_with, plan_with, Container, Module, Origin, Output};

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

    let cooker = |source: &Path, scratch: &Path| or_source::cook::cook_source(source, scratch);
    let root = folder.join("build");
    let built = build_with(&planned, &root, &Default::default(), Some(&cooker)).expect("it builds");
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
