//! `openrage-cli project` creates a project of loose files, prints its plan, builds it and
//! verifies the build, and says no when it cannot.

use std::path::Path;
use std::process::ExitCode;

fn project(args: &[&str]) -> ExitCode {
    let mut all = vec!["project".to_string()];
    all.extend(args.iter().map(|a| a.to_string()));
    or_cli::run(&all)
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a scratch path is UTF-8")
}

fn write(path: &Path, body: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

#[test]
fn a_project_of_loose_files_is_created_planned_built_and_verified() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("pack");
    let script = folder.join("client.lua");
    let data = folder.join("stream").join("a.bin");
    write(&script, b"print('hello')\n");
    write(&data, &[0, 1, 2, 255]);
    let file = folder.join("pack.openrage-proj");

    let created = project(&["create", text(&folder), text(&script), text(&data)]);
    assert_eq!(created, ExitCode::SUCCESS);
    assert!(file.is_file(), "no project file at {}", file.display());
    assert_eq!(
        project(&["create", text(&folder)]),
        ExitCode::FAILURE,
        "a second create replaced the project"
    );

    assert_eq!(project(&["plan", text(&file)]), ExitCode::SUCCESS);
    assert_eq!(project(&["build", text(&file)]), ExitCode::SUCCESS);
    let built = folder.join("build").join("pack");
    assert_eq!(
        std::fs::read(built.join("client.lua")).unwrap(),
        b"print('hello')\n"
    );
    assert_eq!(
        std::fs::read(built.join("stream").join("a.bin")).unwrap(),
        [0, 1, 2, 255]
    );
    assert!(built.join("fxmanifest.lua").is_file());
    assert_eq!(project(&["verify", text(&file)]), ExitCode::SUCCESS);

    write(&script, b"changed after the build");
    assert_eq!(
        project(&["verify", text(&file)]),
        ExitCode::FAILURE,
        "a build the project has moved past verified clean"
    );
}

#[test]
fn a_project_that_cannot_be_planned_exits_with_a_failure_and_changes_no_build() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("pack");
    let script = folder.join("client.lua");
    write(&script, b"a");
    let file = folder.join("pack.openrage-proj");
    assert_eq!(
        project(&["create", text(&folder), text(&script)]),
        ExitCode::SUCCESS
    );
    assert_eq!(project(&["build", text(&file)]), ExitCode::SUCCESS);
    let built = folder.join("build").join("pack").join("client.lua");

    std::fs::remove_file(&script).unwrap();

    assert_eq!(project(&["plan", text(&file)]), ExitCode::FAILURE);
    assert_eq!(project(&["build", text(&file)]), ExitCode::FAILURE);
    assert_eq!(
        std::fs::read(built).unwrap(),
        b"a",
        "a refused build touched the last one"
    );
}

#[test]
fn a_build_asked_to_land_on_its_own_project_is_refused_and_no_source_is_lost() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("pack");
    let script = folder.join("client.lua");
    let notes = folder.join("notes.txt");
    let psd = folder.join("raw").join("source.psd");
    write(&script, b"a");
    write(&notes, b"not a member");
    write(&psd, b"the artist's file");
    let file = folder.join("pack.openrage-proj");
    assert_eq!(
        project(&["create", text(&folder), text(&script)]),
        ExitCode::SUCCESS
    );

    // The resource is named for the project folder, so `--out` the folder above it is that folder.
    for _ in 0..2 {
        assert_eq!(
            project(&["build", text(&file), "--out", text(dir.path())]),
            ExitCode::FAILURE
        );
    }

    for kept in [&file, &script, &notes, &psd] {
        assert!(kept.is_file(), "{} is gone", kept.display());
    }
}
