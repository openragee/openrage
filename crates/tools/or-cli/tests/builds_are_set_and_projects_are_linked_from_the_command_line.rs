//! `openrage-cli project` names a second build so it cannot read as a part of a split, changes a build
//! the way the Builds window does (content, split, ceilings, file types), and links a whole project,
//! or just its Files content, whose own links it does not follow.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use or_project::container::SHIP_UNCHANGED_KEY;
use serde_json::{json, Value};

mod support;

fn project(args: &[&str]) -> ExitCode {
    let mut all = vec!["project".to_string()];
    all.extend(args.iter().map(|a| a.to_string()));
    support::scratch_config();
    or_cli::run(&all)
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a scratch path is UTF-8")
}

fn write(path: &Path, body: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

fn json_of(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

/// A project called `name` in its own folder under `dir`, holding the files named.
fn made(dir: &Path, name: &str, files: &[&str]) -> PathBuf {
    let folder = dir.join(name);
    let mut args = vec!["create".to_string(), text(&folder).to_string()];
    for file in files {
        write(&folder.join(file), file.as_bytes());
        args.push(text(&folder.join(file)).to_string());
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    assert_eq!(project(&args), ExitCode::SUCCESS);
    folder.join(format!("{name}.openrage-proj"))
}

#[test]
fn a_build_is_changed_from_the_command_line_and_a_refusal_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let file = made(dir.path(), "pack", &["client.lua", "data/handling.meta"]);
    assert_eq!(
        project(&["add-build", text(&file), "--kind", "dlc"]),
        ExitCode::SUCCESS
    );
    assert_eq!(
        project(&[
            "set-build",
            text(&file),
            "pack_dlc",
            "--name",
            "pack_pd",
            "--split",
            "on",
            "--max-files",
            "40",
            "--max-bytes",
            "1048576",
            "--limits",
            "clothing_drawables=128,metadata_entries=900",
            "--ship-unchanged",
            "on",
            "--target",
            "enhanced",
        ]),
        ExitCode::SUCCESS
    );
    let top = json_of(&file);
    let dlc = &top["outputs"][1];
    assert_eq!(dlc["id"], "pack_dlc", "a rename keeps the id");
    assert_eq!(dlc["name"], "pack_pd");
    assert_eq!(dlc["split"], true);
    assert_eq!(
        (dlc["max_files"].clone(), dlc["max_bytes"].clone()),
        (json!(40), json!(1_048_576))
    );
    assert_eq!(
        dlc["limits"],
        json!({ "clothing_drawables": 128, "metadata_entries": 900 })
    );
    assert_eq!(dlc[SHIP_UNCHANGED_KEY], true);
    assert_eq!(dlc["target"], "enhanced");

    // A ceiling and a figure are taken away with `none`, and so is the edition with `authored`.
    assert_eq!(
        project(&[
            "set-build",
            text(&file),
            "pack_dlc",
            "--max-files",
            "none",
            "--limits",
            "clothing_drawables=none",
            "--target",
            "authored",
        ]),
        ExitCode::SUCCESS
    );
    let dlc = json_of(&file)["outputs"][1].clone();
    assert!(dlc.get("max_files").is_none() && dlc.get("target").is_none());
    assert_eq!(dlc["limits"], json!({ "metadata_entries": 900 }));

    // The content a build takes is the list given.
    assert_eq!(
        project(&["set-build", text(&file), "pack_dlc", "--take", ""]),
        ExitCode::SUCCESS
    );
    assert_eq!(json_of(&file)["outputs"][1]["take"], json!([]));
    assert_eq!(
        project(&["set-build", text(&file), "pack_dlc", "--take", "files"]),
        ExitCode::SUCCESS
    );
    assert_eq!(json_of(&file)["outputs"][1]["take"], json!(["files"]));

    // Refusals: each leaves the file as it was.
    let before = std::fs::read(&file).unwrap();
    for (what, args) in [
        ("a name another build writes", vec!["--name", "PACK"]),
        ("content the project lacks", vec!["--take", "ghost"]),
        ("a total as a figure", vec!["--limits", "files=3"]),
    ] {
        let mut all = vec!["set-build", text(&file), "pack_dlc"];
        all.extend(args);
        assert_eq!(project(&all), ExitCode::FAILURE, "{what}");
        assert_eq!(std::fs::read(&file).unwrap(), before, "{what} wrote");
    }
    for (what, args) in [
        ("a count that is not one", vec!["--max-files", "many"]),
        ("a switch that is neither", vec!["--split", "maybe"]),
        ("a pair with no value", vec!["--limits", "figure"]),
        ("nothing to change", vec![]),
    ] {
        let mut all = vec!["set-build", text(&file), "pack_dlc"];
        all.extend(args);
        assert_eq!(project(&all), ExitCode::from(2), "{what}");
    }
    assert_eq!(
        project(&["set-build", text(&file), "nope", "--split", "on"]),
        ExitCode::FAILURE
    );
}
