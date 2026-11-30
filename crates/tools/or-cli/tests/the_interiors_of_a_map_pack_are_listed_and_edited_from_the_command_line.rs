//! `openrage-cli maps interior` lists the interiors of a project's type files with their rooms, portals and entity sets and what the
//! rules say of each, its JSON lists what its text lists, an interior is named by its source and its index, and `--apply` does a
//! list of operations as `maps apply` does: whole, with nothing written on a dry run, and refused when it was made for another state.
//!
//! ⚠ The command prints with `println!`, which a test cannot read back in its own process, so what it says is read from a child of
//! this test binary that calls `or_cli::run` between two markers.
//!
//! ⚠ A test binary of its own, and no test of the crate's library, some of whose tests install a schema snapshot: a save lays a
//! file whose shape an edit changed out through the schema its process installed, and the engine's classes state members a sample
//! type file's do not.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use or_maps::import::{add_files, Incoming};
use or_maps::interior::interiors_of;
use or_maps::sample::{map_file, types_file_with_interiors, Entity, Interior, VILLA};
use serde_json::{json, Value};

const VILLA_TYPES: &str = "villa_types.metadata.src";

/// A project in `dir` whose maps content holds a map file of one entity and a type file whose one archetype is `interior`.
fn a_project_with(dir: &Path, interior: Interior<'_>) -> PathBuf {
    std::fs::write(
        dir.join("villa.openrage-proj"),
        r#"{
  "documents": [],
  "game": "both",
  "modules": [{ "id": "maps", "path": "maps", "type": "maps" }],
  "open": [],
  "outputs": [{ "id": "fivem", "kind": "fivem-resource", "name": "villa", "take": ["maps"] }],
  "schema": 4
}"#,
    )
    .unwrap();
    let yard = map_file(
        "yard",
        &[Entity::at("prop_chair", [1.0, 2.0, 3.0], 9)],
        ([-50.0; 3], [50.0; 3]),
    );
    let villa = types_file_with_interiors("villa_types", &[], &[interior]);
    let incoming = |name: &'static str, bytes: Vec<u8>| Incoming {
        name,
        bytes: bytes.leak(),
        from_game: false,
        virtual_path: None,
    };
    let files = [
        incoming("yard.ymap", yard),
        incoming("villa_types.ytyp", villa),
    ];
    let added = add_files(&dir.join("maps"), &files, None).unwrap();
    assert_eq!(added.refused, Vec::<(String, String)>::new());
    dir.join("villa.openrage-proj")
}

const CHILD_ENV: &str = "OPENRAGE_MAPS_INTERIOR_ARGS";
const CHILD_TEST: &str = "run_maps_interior_for_a_parent";
const SEPARATOR: char = '\u{1f}';
const BEGIN: &str = "\u{1e}stdout begins\u{1e}";
const END: &str = "\u{1e}stdout ends\u{1e}";

/// Not a test of its own: the body a parent's child process runs.
#[test]
fn run_maps_interior_for_a_parent() {
    let Some(args) = std::env::var_os(CHILD_ENV) else {
        return;
    };
    let mut all = vec!["maps".to_string(), "interior".to_string()];
    all.extend(
        (args.to_string_lossy().split(SEPARATOR))
            .filter(|arg| !arg.is_empty())
            .map(str::to_string),
    );
    // ⚠ Flushed: a marker with no line end stays in the buffer, and the command's own lines would come out before it.
    let mark = |marker: &str| {
        print!("{marker}");
        std::io::Write::flush(&mut std::io::stdout()).expect("stdout takes the marker");
    };
    mark(BEGIN);
    let code = or_cli::run(&all);
    mark(END);
    if code != ExitCode::SUCCESS {
        std::process::exit(1);
    }
}

/// What `openrage-cli maps interior <args>` prints, what it says of an error, and whether it succeeded.
fn said(args: &[&str]) -> (String, String, bool) {
    let output = Command::new(std::env::current_exe().expect("this test binary"))
        .args([CHILD_TEST, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, args.join(&SEPARATOR.to_string()))
        .output()
        .expect("this test binary runs as a child");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let printed = (stdout.split_once(BEGIN))
        .map(|(_, rest)| rest.split_once(END).map_or(rest, |(printed, _)| printed))
        .unwrap_or_default()
        .to_string();
    (
        printed,
        String::from_utf8_lossy(&output.stderr).into_owned(),
        output.status.success(),
    )
}

/// The villa as its file names it: a type file keeps the hash of a name, and the content remembers none.
fn villa_by_hash() -> String {
    format!("hash_{:08X}", or_io::string_hash(b"villa"))
}

#[test]
fn the_listing_as_json_lists_what_its_text_lists() {
    let dir = tempfile::tempdir().unwrap();
    let project = a_project_with(dir.path(), VILLA);
    let path = project.to_str().unwrap();
    let (text, errors, clean) = said(&[path]);
    let (data, _, clean_as_data) = said(&[path, "--json"]);
    assert!(clean && clean_as_data, "{text}{errors}");

    let json: Value = serde_json::from_str(&data).unwrap_or_else(|e| panic!("{e}: {data}"));
    assert_eq!(json[0]["module"], "maps");
    let interiors = json[0]["interiors"].as_array().unwrap();
    let [villa] = interiors.as_slice() else {
        panic!("one interior: {data}");
    };
    assert_eq!(villa["source"], VILLA_TYPES);
    assert_eq!(villa["archetype"], 0);
    assert_eq!(villa["name"], villa_by_hash());
    assert_eq!(villa["entities"], VILLA.entities.len());
    assert_eq!(villa["time_cycle_modifiers"], VILLA.modifiers.len());
    let rooms = villa["rooms"].as_array().unwrap();
    assert_eq!(rooms.len(), 4);
    assert_eq!(
        rooms[1],
        json!({
            "name": "hall", "bb_min": [-5.0, -5.0, 0.0], "bb_max": [5.0, 5.0, 3.0], "flags": 0,
            "floor_id": 0, "portal_count": 2, "attached_objects": [0, 1],
        })
    );
    let portals = villa["portals"].as_array().unwrap();
    assert_eq!(portals.len(), 3);
    assert_eq!(portals[0]["room_from"], 1);
    assert_eq!(portals[0]["room_to"], 0);
    assert_eq!(portals[0]["corners"].as_array().unwrap().len(), 4);
    assert_eq!(portals[0]["attached_objects"], json!([4]));
    let sets = villa["entity_sets"].as_array().unwrap();
    assert_eq!(sets.len(), 2);
    assert_eq!(sets[0]["entities"].as_array().unwrap().len(), 2);
    assert_eq!(sets[0]["entities"][1]["location"], 3);
    assert_eq!(villa["broken"], json!([]));
    assert_eq!(villa["findings"], json!([]));

    // The text is the lines of the same listing, under the content and the interior, and holds no other line.
    let source = dir.path().join("maps").join(VILLA_TYPES);
    let listed = &interiors_of(&or_maps::facts::cooked(&source).unwrap(), None).unwrap()[0];
    let mut lines = listed.listed.lines().into_iter();
    let mut expected = vec![
        "content maps: 1 interior(s)".to_string(),
        format!(
            "  {VILLA_TYPES}:0 `{}`: {}",
            villa_by_hash(),
            lines.next().unwrap()
        ),
    ];
    expected.extend(lines.map(|line| format!("    {line}")));
    assert_eq!(text.lines().collect::<Vec<_>>(), expected);
    assert!(
        text.contains("    room 1 `hall`: box -5,-5,0 to 5,5,3"),
        "{text}"
    );
    assert!(text.contains("    portal 0: room 1 to room 0"), "{text}");
    assert!(text.contains("    entity set 1 `"), "{text}");
}
