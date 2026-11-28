//! The install built by hand with GTA V's edit store over a scratch project, as the kit and the store's own tests take it.

#![allow(dead_code)]

use glam::{Quat, Vec3};
use or_maps::operation::PoseData;
use or_maps::store;
use or_project::{Container, Module, Project};
use or_world::contract::{Address, EditSession};
use or_world::kit::{EditFixture, Fixture};
use or_world_gta5::Addressed;

/// Where the fixture's operation stands the first child of the ladder.
pub const TO: Vec3 = Vec3::new(150.0, 20.0, 5.0);

/// The first child of the ladder, as a pick names it.
pub fn child() -> Addressed {
    Addressed {
        file: "platform:/levels/m_hd.ymap".to_owned(),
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
    let entry = or_worlds::by_id(or_world_gta5::TITLE).expect("GTA V is registered");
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
    });
    fixture.keeps = Some(Box::new((fixture.keeps.take(), scratch)));
    fixture
}
