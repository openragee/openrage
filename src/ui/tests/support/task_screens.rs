//! Shells on a map pack, a particle pack and a weapon pack.

use crate::state::front_door::Template;
use crate::ui::dock::Workspace;
use crate::ui::tests::support::front_door::a_project;
use crate::ui::tests::support::project_screens::until;
use crate::ui::tests::support::shell::Shell;
use or_maps::sample::{map_file, types_file, Archetype, Entity};
use std::path::{Path, PathBuf};

/// A map file placing two crates, one turned, and the type file declaring them.
fn the_files() -> (Vec<u8>, Vec<u8>) {
    let map = map_file(
        "harbour",
        &[
            Entity::at("prop_crate_a", [10.0, 20.0, 0.5], 1),
            Entity {
                yaw: 0.6,
                ..Entity::at("prop_crate_b", [16.0, 20.0, 0.5], 2)
            },
        ],
        ([8.0, 18.0, -1.0], [18.0, 22.0, 2.0]),
    );
    let types = types_file(
        "harbour_types",
        &[
            Archetype::new("prop_crate_a", [-1.0; 3], [1.0; 3]),
            Archetype::new("prop_crate_b", [-1.0; 3], [1.0; 3]),
        ],
    );
    (map, types)
}

pub(crate) fn write(path: &Path, body: &[u8]) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
    path.to_path_buf()
}

/// A shell on a map pack `harbour`, which holds the map file and the type file of `the_files` once the scan has read them.
pub(crate) fn a_maps_shell(dir: &Path) -> Shell {
    let file = a_project(dir, "harbour", Template::Maps);
    let mut shell = Shell::new(crate::state::ThemeChoice::Dark);
    shell.state.load_project_from(file);
    let (map, types) = the_files();
    let drop = dir.join("drop");
    shell.state.add_maps(vec![
        write(&drop.join("harbour.ymap"), &map),
        write(&drop.join("harbour_types.ytyp"), &types),
    ]);
    shell.state.active_workspace = Workspace::Map;
    // The names the install gives are known to the index; a map file keeps only their hashes.
    for name in ["prop_crate_a", "prop_crate_b"] {
        shell
            .state
            .install
            .name_index
            .add(crate::state::name_index::NameIndexCategory::Model, name);
    }
    shell.settled();
    until(&mut shell, "the maps", |s| {
        s.state
            .shown_scene()
            .is_some_and(|scene| scene.placed.len() == 2)
    });
    shell
}

pub(crate) fn at(p: glam::Vec2) -> egui::Pos2 {
    egui::pos2(p.x, p.y)
}

/// A `.ypt` that holds the effects `effects`, each firing one emitter rule and one particle rule of its own.
fn a_ypt(name: &str, effects: &[&str]) -> Vec<u8> {
    or_particle_model::sample::list_of(name, effects)
}

pub(crate) const EFFECTS: [&str; 2] = ["fx_spark", "fx_smoke"];

/// A shell on a particle pack `sparks`, which holds the file `fx_test` of `EFFECTS` once the scan has read it and its source is cooked.
pub(crate) fn a_particles_shell(dir: &Path) -> Shell {
    let file = a_project(dir, "sparks", Template::Particles);
    let mut shell = Shell::new(crate::state::ThemeChoice::Dark);
    shell.state.load_project_from(file);
    let dropped = write(
        &dir.join("drop").join("fx_test.ypt"),
        &a_ypt("fx_test", &EFFECTS),
    );
    shell.state.add_particles(vec![dropped]);
    shell.state.active_workspace = Workspace::Particle;
    shell.settled();
    until(&mut shell, "the effects", |s| {
        s.state
            .particles_pack()
            .and_then(|p| p.read.as_ref().ok())
            .is_some_and(|read| read.effects().len() == EFFECTS.len())
    });
    shell
}

pub(crate) const WEAPONS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<CWeaponInfoBlob>
  <Infos>
    <Item>
      <Infos>
        <Item type="CWeaponInfo">
          <Name>WEAPON_TESTPISTOL</Name>
          <Model>w_pi_testpistol</Model>
          <Slot>SLOT_PISTOL</Slot>
          <Group>GROUP_PISTOL</Group>
          <Damage value="26.0" />
          <ClipSize value="12" />
          <AimingInfo ref="PISTOL_AIM" />
          <AttachPoints>
            <Item>
              <AttachBone>WAPClip</AttachBone>
              <Components>
                <Item><Name>COMPONENT_TESTPISTOL_CLIP_01</Name><Default value="true" /></Item>
              </Components>
            </Item>
          </AttachPoints>
        </Item>
        <Item type="CWeaponInfo">
          <Name>WEAPON_TESTRIFLE</Name>
          <Model>w_ar_testrifle</Model>
          <Group>GROUP_RIFLE</Group>
          <Damage value="40.0" />
        </Item>
      </Infos>
    </Item>
  </Infos>
  <Name>TEST</Name>
</CWeaponInfoBlob>"#;

/// A shell on a weapon pack `arsenal`, which holds the two weapons of `WEAPONS` once the scan has read them.
pub(crate) fn a_weapons_shell(dir: &Path) -> Shell {
    let file = a_project(dir, "arsenal", Template::Weapons);
    let mut shell = Shell::new(crate::state::ThemeChoice::Dark);
    shell.state.load_project_from(file);
    let dropped = write(&dir.join("drop").join("weapons.meta"), WEAPONS.as_bytes());
    shell.state.add_weapons(vec![dropped]);
    shell.state.active_workspace = Workspace::Weapons;
    shell.settled();
    until(&mut shell, "the weapons", |s| {
        s.state
            .weapons_pack()
            .and_then(|p| p.read.as_ref().ok())
            .is_some_and(|read| read.model.weapons.len() == 2)
    });
    shell
}
