//! The install built by hand with GTA V's edit store over a scratch project, as the kit and the store's own tests take it.

#![allow(dead_code)]

use glam::{Quat, Vec3};
use or_maps::operation::PoseData;
use or_maps::store;
use or_project::{Container, Module, Project};
use or_world::contract::{Address, EditSession};
use or_world::kit::{EditFixture, Fixture, OwnFixture};
use or_world_gta5::Addressed;

/// Where the fixture's operation stands the first child of the ladder.
pub const TO: Vec3 = Vec3::new(150.0, 20.0, 5.0);

/// The source of the project that is a map of its own, which the install loads no map by the name of: empty until the fixture's second operation adds an object to it.
pub const OWN_SOURCE: &str = "world_added.metadata.src";
/// Where that operation stands the object, far from every map of the install.
pub const OWN_AT: Vec3 = Vec3::new(0.0, -5000.0, 5.0);

/// The first child of the ladder, as a pick names it.
pub fn child() -> Addressed {
    Addressed {
        file: "platform:/levels/m_hd.ymap".to_owned(),
        project: false,
        place: 0,
        guid: crate::hand_built::CHILD_GUIDS[0],
        inside: None,
    }
}

/// The install built by hand with the registry's edit store of GTA V over a project of one empty maps content.
pub fn fixture() -> Fixture {
    let mut fixture = crate::hand_built::fixture();
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let container = Container {
        modules: vec![Module::maps("maps", "maps")],
        outputs: Vec::new(),
    };
    let file = scratch.path().join("world.openrage-proj");
    Project::create(&file, &container, &[]).expect("a project is made");
    or_maps::adopt::start_module(scratch.path(), &container.modules[0]).expect("a maps content");
    let folder = (store::Project::in_folder(scratch.path()).and_then(|project| project.folder()))
        .expect("the folder of the maps content");
    let empty = or_world_gta5::create::map_file(
        &or_world_gta5::create::map("world_added"),
        &or_world_gta5::ArchetypeIndex::new(),
        or_io::meta::BinaryFormat::Pso,
    )
    .expect("an empty map saves");
    let own = or_maps::import::Incoming {
        name: "world_added.ymap",
        bytes: &empty,
        from_game: false,
        virtual_path: None,
    };
    let added = or_maps::import::add_files(&folder, &[own], None).expect("the map is a source");
    assert_eq!(added.refused, Vec::<(String, String)>::new());
    let add = |session: &dyn EditSession| {
        let pose = PoseData {
            position: OWN_AT.to_array(),
            rotation: Quat::IDENTITY.to_array(),
            scale_xy: 1.0,
            scale_z: 1.0,
        };
        let guard = session.guard(&Address(OWN_SOURCE.to_owned()));
        store::add(OWN_SOURCE, "hd_a", pose, None, guard)
    };
    let entry = or_world_registry::by_id(or_world_gta5::TITLE).expect("GTA V is registered");
    assert!(entry.edits.is_some(), "the registry states GTA V's store");
    let op = |session: &dyn EditSession| {
        let at = child();
        let pose = PoseData {
            position: TO.to_array(),
            rotation: Quat::IDENTITY.to_array(),
            scale_xy: 1.0,
            scale_z: 1.0,
        };
        let guard = session.guard(&Address(at.file.clone()));
        store::place(
            &at,
            u64::from(crate::world_fixture::hash("hd_a")),
            pose,
            guard,
        )
    };
    fixture.edit = Some(EditFixture {
        title: Box::new(store::Gta5Edits),
        folder: Some(scratch.path().to_path_buf()),
        map: fixture.scene.ladder.child_map,
        node: 0,
        to: TO,
        eye: crate::hand_built::NEAR_EYE,
        op: Box::new(op),
        own: Some(OwnFixture {
            eye: OWN_AT + Vec3::new(10.0, 0.0, 0.0),
            op: Box::new(add),
        }),
    });
    fixture.keeps = Some(Box::new((fixture.keeps.take(), scratch)));
    fixture
}
