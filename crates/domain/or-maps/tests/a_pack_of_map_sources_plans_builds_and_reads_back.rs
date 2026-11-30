//! A module of map sources goes through the one plan and the one build: a map file imports to a metadata source and builds back to a
//! file that reads equal, each source cooks to `stream/<name>.<extension>`, a type file is registered by the line that tells the game to
//! read it, and the verifier reads the built resource back; a pack that breaks a rule is refused before anything is written, and the cell
//! of a singleplayer DLC is derived from what the content hands over.
//!
//! ⚠ The files are made here, from the sample module of the crate: the clean checkout runs this, and the install-gated suites hold the
//! source form and the rules to the files of a mounted game.

use std::path::{Path, PathBuf};

use or_maps::contributions;
use or_maps::import::{add_files, Incoming};
use or_maps::sample::{map_file, types_file, Archetype, Entity};
use or_project::{Container, Module, Output, OutputKind, Plan};

const CRATE_A: &str = "prop_crate_a";
const CRATE_B: &str = "prop_crate_b";

/// A map file placing two crates, whose extents hold them.
pub fn harbour_map() -> Vec<u8> {
    map_file(
        "harbour",
        &[
            Entity::at(CRATE_A, [10.0, 20.0, 0.5], 1),
            Entity {
                yaw: 0.6,
                ..Entity::at(CRATE_B, [14.0, 20.0, 0.5], 2)
            },
        ],
        ([8.0, 18.0, -1.0], [16.0, 22.0, 2.0]),
    )
}

pub fn harbour_types() -> Vec<u8> {
    types_file(
        "harbour_types",
        &[
            Archetype::new(CRATE_A, [-1.0; 3], [1.0; 3]),
            Archetype::new(CRATE_B, [-1.0; 3], [1.0; 3]),
        ],
    )
}

/// The module folder `dir/maps` holding the map file and the type file as sources of one set.
fn module(dir: &Path) -> PathBuf {
    let folder = dir.join("maps");
    let (map, types) = (harbour_map(), harbour_types());
    let added = add_files(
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
    assert_eq!(added.refused, Vec::<(String, String)>::new());
    assert_eq!(added.set_made.as_deref(), Some("harbour"));
    folder
}

fn container(kind: OutputKind) -> Container {
    let mut output = Output::fivem_resource("fivem", "harbour", &["maps"]);
    output.kind = kind;
    Container {
        modules: vec![Module::maps("maps", "maps")],
        outputs: vec![output],
    }
}

fn plan(container: &Container, folder: &Path) -> Plan {
    let contributions = or_maps::contributions(container, folder);
    or_project::plan_with(container, "fivem", folder, &contributions).expect("the output exists")
}

#[test]
fn a_singleplayer_dlc_cell_is_derived_from_what_the_content_hands_over() {
    let dir = tempfile::tempdir().unwrap();
    module(dir.path());
    let container = container(OutputKind::FivemResource);
    let handed = contributions(&container, dir.path());
    assert_eq!(handed.len(), 1);
    assert_eq!(
        or_project::cannot_ship(&handed[0], &OutputKind::FivemResource),
        None
    );
    // A `.ymap` streams from `stream/`, and no data file of the retail packs registers one: the install keeps its map data inside
    // nested archives, which `content.xml` registers, so a map that would sit loose locks the cell.
    let said = or_project::cannot_ship(&handed[0], &OutputKind::SingleplayerDlc)
        .expect("a map file outside every archive locks the cell");
    assert!(said.contains("stream/harbour.ymap"), "{said}");
}

/// A module holding only the type file, as one set.
fn types_only(dir: &Path) -> PathBuf {
    let folder = dir.join("maps");
    let types = harbour_types();
    let added = add_files(
        &folder,
        &[Incoming {
            name: "harbour_types.ytyp",
            bytes: &types,
            from_game: false,
            virtual_path: None,
        }],
        None,
    )
    .unwrap();
    assert_eq!(added.refused, Vec::<(String, String)>::new());
    folder
}

/// The install registers a type file by an `.ityp` name from a nested archive (684 of 685, `where_the_install_keeps_its_map_files`), so a
/// type file that would sit loose in the pack, as a FiveM resource has it, is a placement no pack of the game shows, with a map file or
/// without one. Handed over for the pack it sits in an archive and ships
/// (`a_content_of_type_files_and_models_plans_and_builds_as_a_singleplayer_dlc`).
#[test]
fn a_type_file_that_would_sit_loose_locks_a_singleplayer_dlc() {
    let dir = tempfile::tempdir().unwrap();
    types_only(dir.path());
    let handed = contributions(&container(OutputKind::FivemResource), dir.path());
    assert_eq!(
        or_project::cannot_ship(&handed[0], &OutputKind::FivemResource),
        None,
        "a FiveM resource streams a type file from `stream/`"
    );
    let said = or_project::cannot_ship(&handed[0], &OutputKind::SingleplayerDlc)
        .expect("a type file that would sit loose locks the cell");
    assert!(said.contains("stream/harbour_types.ytyp"), "{said}");

    let planned = plan(&container(OutputKind::SingleplayerDlc), dir.path());
    assert!(
        planned
            .problems
            .iter()
            .any(|p| p.contains("stream/harbour_types.ytyp")),
        "the plan of a singleplayer DLC says it too: {:?}",
        planned.problems
    );
}
