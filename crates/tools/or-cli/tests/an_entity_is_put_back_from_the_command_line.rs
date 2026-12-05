//! `openrage-cli maps put-back` prints the plan `or_maps::put_back::plan` makes and writes nothing, writes with `--apply` what
//! `or_maps::put_back::apply` writes, keeps the list that takes it back with `--inverse`, prints the plan as data with `--json`, and
//! refuses what is not put back with its sentence and every source as it was.
//!
//! ⚠ The command prints, which a test cannot read back in its own process, so what it says is read from a child of this test
//! binary that calls `or_cli::run`. A process of its own is also what keeps an operation here from the schema snapshot another
//! test of a shared process installs: a record of a sample map is saved by the class its own file states.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use or_maps::import::{add_files, Incoming};
use or_maps::operation::EntityAddress;
use or_maps::sample::{child_map_file, map_file, Entity};
use or_maps::Maps;
use serde_json::{json, Value};

mod support;

const FAR: &str = "harbour_lod.metadata.src";
const NEAR: &str = "harbour.metadata.src";

fn maps(verb: &str, args: &[&str]) -> ExitCode {
    let mut all = vec!["maps".to_string(), verb.to_string()];
    all.extend(args.iter().map(|a| a.to_string()));
    support::scratch_config();
    or_cli::run(&all)
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a scratch path is UTF-8")
}

/// A project whose maps content holds a map of a crane's far model, and a map under it of the crane, a crate, and twin trees.
fn a_project(dir: &Path) -> PathBuf {
    std::fs::write(
        dir.join("harbour.openrage-proj"),
        r#"{
  "documents": [],
  "game": "both",
  "modules": [{ "id": "maps", "path": "maps", "type": "maps" }],
  "open": [],
  "outputs": [{ "id": "fivem", "kind": "fivem-resource", "name": "harbour", "take": ["maps"] }],
  "schema": 4
}"#,
    )
    .unwrap();
    let extents = ([0.0; 3], [100.0; 3]);
    let far = map_file(
        "harbour_lod",
        &[Entity {
            children: 1,
            ..Entity::at("crane_lod", [40.0, 40.0, 0.0], 20)
        }],
        extents,
    );
    let near = child_map_file(
        "harbour",
        "harbour_lod",
        &[
            Entity {
                parent: 0,
                in_parent_map: true,
                ..Entity::at("crane", [40.0, 40.0, 0.0], 1)
            },
            Entity::at("prop_crate_a", [10.0, 20.0, 0.5], 2),
            Entity::at("prop_tree", [30.0, 30.0, 0.0], 7),
            Entity::at("prop_tree", [34.0, 30.0, 0.0], 7),
        ],
        extents,
    );
    let incoming = |name: &'static str, bytes: &'static [u8]| Incoming {
        name,
        bytes,
        from_game: true,
        virtual_path: None,
    };
    let folder = dir.join("maps");
    let added = add_files(
        &folder,
        &[
            incoming("harbour_lod.ymap", far.leak()),
            incoming("harbour.ymap", near.leak()),
        ],
        None,
    )
    .unwrap();
    assert_eq!(added.refused, Vec::<(String, String)>::new());
    // The names a person typed, which a map file keeps the hash of alone.
    let mut model = Maps::read(&folder).unwrap();
    model.remember(&["crane", "crane_lod", "prop_crate_a"]);
    model.write(&folder).unwrap();
    dir.join("harbour.openrage-proj")
}

/// The XML of each source of the content.
fn sources(dir: &Path) -> BTreeMap<&'static str, Vec<u8>> {
    [FAR, NEAR]
        .into_iter()
        .map(|source| {
            let xml = dir.join("maps").join(source).join("metadata.xml");
            (source, std::fs::read(xml).unwrap())
        })
        .collect()
}

const CHILD_ENV: &str = "OPENRAGE_MAPS_PUT_BACK_ARGS";
const CHILD_TEST: &str = "run_maps_put_back_for_a_parent";
const SEPARATOR: char = '\u{1f}';

/// Not a test of its own: the body a parent's child process runs.
#[test]
fn run_maps_put_back_for_a_parent() {
    let Some(args) = std::env::var_os(CHILD_ENV) else {
        return;
    };
    let args: Vec<String> = (args.to_string_lossy().split(SEPARATOR))
        .map(str::to_string)
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    std::process::exit(match maps("put-back", &args) == ExitCode::SUCCESS {
        true => 0,
        false => 1,
    });
}

/// What `openrage-cli maps put-back <args>` prints and what it says of an error, with whether it succeeded.
fn said(args: &[&str]) -> (String, String, bool) {
    let output = Command::new(std::env::current_exe().expect("this test binary"))
        .args([CHILD_TEST, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, args.join(&SEPARATOR.to_string()))
        .output()
        .expect("this test binary runs as a child");
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
        output.status.success(),
    )
}

/// What the command prints for `args`, which it is to do.
fn printed(args: &[&str]) -> String {
    let (printed, error, succeeded) = said(args);
    assert!(succeeded, "{printed}{error}");
    // The harness of the child says which test it runs before the command prints.
    let from = printed.find("content ").or_else(|| printed.find('{'));
    printed[from.unwrap_or(0)..].to_string()
}

/// The JSON the command prints for `args` with `--json`.
fn json_of(args: &[&str]) -> Value {
    let mut all = args.to_vec();
    all.push("--json");
    let (printed, error, succeeded) = said(&all);
    assert!(succeeded, "{printed}{error}");
    let from = printed.find('{').expect("an object is printed");
    let mut read = serde_json::Deserializer::from_str(&printed[from..]).into_iter::<Value>();
    read.next().expect("an object").expect("the JSON reads")
}

#[test]
fn a_deleted_building_is_planned_by_its_index_in_the_base_written_only_when_asked_and_taken_back_by_the_list_kept(
) {
    let dir = tempfile::tempdir().unwrap();
    let file = a_project(dir.path());
    let project = text(&file);
    let maps_folder = dir.path().join("maps");
    let made = sources(dir.path());
    let crane = EntityAddress {
        source: NEAR.into(),
        index: 0,
    };
    let chain = or_maps::delete::plan(&maps_folder, &[crane]).unwrap();
    or_maps::delete::apply(&maps_folder, &chain).unwrap();
    let deleted = sources(dir.path());
    assert_ne!(deleted, made);

    let name = format!("{NEAR}:base:0");
    let plan = printed(&[project, &name]);
    let expected = format!(
        "content maps:\n  \
         comes back  {NEAR} entity 0 of the base, crane at (40, 40, 0), guid 1 as entity 0: chosen\n  \
         comes back  {FAR} entity 0 of the base, crane_lod at (40, 40, 0), guid 20 as entity 0: the far model of what comes back\n\
         would change {NEAR}/metadata.xml\n\
         would change {FAR}/metadata.xml\n\
         content maps: 2 operations would change 2 sources; nothing was written (write it with --apply)\n\
         {NEAR} holds 1 change of its base now, which is what a discard of the map would lose\n"
    );
    assert!(plan.starts_with(&expected), "{plan}");
    assert_eq!(sources(dir.path()), deleted, "a plan writes nothing");
    let json = json_of(&[project, &name]);
    let returns = &json["plan"]["returns"];
    assert_eq!(json["applied"], false);
    assert_eq!(returns[0]["why"], "chosen");
    assert_eq!(returns[0]["base"]["archetype"]["text"], "crane");
    assert_eq!(returns[1]["why"], "far-model");
    assert_eq!(
        (&returns[1]["source"], &returns[1]["index"]),
        (&json!(FAR), &json!(0))
    );
    assert_eq!(json["changes_left"], 1);
    assert_eq!(sources(dir.path()), deleted, "nor does the plan as data");

    let back = dir.path().join("back.json");
    let back = text(&back);
    let done = printed(&[project, &name, "--apply", "--inverse", back]);
    for line in [
        format!("changed {NEAR}/metadata.xml\n"),
        "content maps: 2 operations changed 2 sources\n".to_string(),
        format!("the list that takes it back is {back}: `maps apply` does it\n"),
        format!("{NEAR} states what its base states after this\n"),
    ] {
        assert!(done.contains(&line), "{line:?} in {done}");
    }
    assert_eq!(
        sources(dir.path()),
        made,
        "the building is back as the base has it"
    );

    // The list kept is one `maps apply` takes, and leaves the sources as the deletion left them.
    assert_eq!(maps("apply", &[project, back]), ExitCode::SUCCESS);
    assert_eq!(sources(dir.path()), deleted);

    // Named by its far model, the building comes back under it, and the plan says which entity each stands under.
    let name = format!("{FAR}:base:0");
    let json = json_of(&[project, &name]);
    let returns = &json["plan"]["returns"];
    assert_eq!(
        (&returns[0]["source"], &returns[0]["why"]),
        (&json!(FAR), &json!("chosen"))
    );
    assert_eq!(returns[1]["source"], NEAR);
    assert_eq!(
        returns[1]["why"]["under"],
        json!({ "source": FAR, "index": 0 })
    );
    let plan = printed(&[project, &name]);
    let line = format!(
        "  comes back  {NEAR} entity 0 of the base, crane at (40, 40, 0), guid 1 as entity 0: \
         under entity 0 of the base of {FAR}\n"
    );
    assert!(plan.contains(&line), "{plan}");
}
