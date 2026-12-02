//! A project of loose files builds a resource that reads back the same, builds the same
//! twice, and never damages the last good build.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use or_project::{build, plan, verify, BuildError, Container, Output, Plan, Project};

fn write(path: &Path, body: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

/// Every file under `dir` by its `/` path, with its bytes.
fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(base, &path, out);
            } else {
                let rel = path
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// A project folder holding `files`, created through the container and read back.
fn project(dir: &Path, files: &[(&str, &[u8])]) -> Project {
    project_in(&dir.join("pack"), files)
}

/// The same project, in the folder `folder`.
fn project_in(folder: &Path, files: &[(&str, &[u8])]) -> Project {
    let members: Vec<PathBuf> = files
        .iter()
        .map(|(rel, body)| {
            write(&folder.join(rel), body);
            folder.join(rel)
        })
        .collect();
    let mut container = Container::default();
    container
        .outputs
        .push(Output::fivem_resource("fivem", "pack", &["files"]));
    let file = folder.join("pack.openrage-proj");
    Project::create(&file, &container, &members).expect("a new project");
    Project::load(&file).expect("it reads back")
}

fn planned(project: &Project) -> Plan {
    plan(
        &project.container,
        "fivem",
        &project.folder(),
        &project.sources(),
    )
    .expect("the output is declared")
}

#[test]
fn a_build_that_fails_midway_leaves_the_previous_output_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let project = project(
        dir.path(),
        &[
            ("a.lua", b"a"),
            ("b.lua", b"b"),
            ("c.lua", b"c"),
            ("d.lua", b"d"),
        ],
    );
    let root = dir.path().join("out");
    let good = build(
        &planned(&project),
        &root,
        &or_project::BuildOptions::default(),
    )
    .unwrap();
    let before = snapshot(&good.folder);

    // Edit the project, plan it, and lose a file before the build reaches it: `a.lua` and
    // `b.lua` are written by then, and `c.lua` is not there to copy.
    write(&project.folder().join("a.lua"), b"edited");
    let plan = planned(&project);
    std::fs::remove_file(project.folder().join("c.lua")).unwrap();
    let failed =
        build(&plan, &root, &or_project::BuildOptions::default()).expect_err("a file went missing");

    assert!(matches!(failed, BuildError::Io { .. }), "{failed}");
    assert!(failed.to_string().contains("c.lua"), "{failed}");
    assert_eq!(
        snapshot(&root.join("pack")),
        before,
        "the last good build changed"
    );
    // The build, the hidden file that says OpenRage built it and the one that records its items,
    // and no staging folder.
    let left = names(&root);
    assert_eq!(
        left,
        [".pack.openrage-build", ".pack.openrage-items.json", "pack"],
        "the failed build left a folder behind: {left:?}"
    );
}

#[test]
fn a_file_an_asset_escrow_locks_ships_as_it_came_and_is_named_and_not_opened() {
    let dir = tempfile::tempdir().unwrap();
    // What follows the marker is no texture dictionary: a reader handed it would stop the build, as the test above shows.
    let locked = [
        or_project::resource::ESCROW_MARKER.as_slice(),
        b"but not really",
    ]
    .concat();
    let project = project(
        dir.path(),
        &[("a.lua", b"fine"), ("stream/sealed.ytd", &locked)],
    );
    let root = dir.path().join("out");

    let built = build(
        &planned(&project),
        &root,
        &or_project::BuildOptions::default(),
    )
    .expect("a locked file does not stop a build");

    assert_eq!(built.verification.problems, Vec::<String>::new());
    assert_eq!(built.verification.locked, ["stream/sealed.ytd"]);
    assert!(
        built
            .verification
            .reloaded
            .iter()
            .all(|r| r.path != "stream/sealed.ytd"),
        "no reader opened it"
    );
    assert_eq!(
        std::fs::read(root.join("pack/stream/sealed.ytd")).unwrap(),
        locked,
        "it ships byte for byte"
    );
    let read_back = verify(&planned(&project), &root.join("pack"));
    assert_eq!(read_back.locked, ["stream/sealed.ytd"]);
    assert!(read_back.problems.is_empty(), "{:?}", read_back.problems);
}

/// ⚠ What reads a built folder agrees with the build on a locked file: the check of a resource names it by the same marker and opens
/// it no more than the build did, and the acceptance sheet counts it under its kind though no reader saw what it holds.
#[test]
fn a_built_folder_with_a_locked_file_is_read_as_the_build_read_it() {
    let dir = tempfile::tempdir().unwrap();
    let locked = [
        or_project::resource::ESCROW_MARKER.as_slice(),
        b"but not really",
    ]
    .concat();
    let project = project(
        dir.path(),
        &[("a.lua", b"fine"), ("stream/sealed.ytd", &locked)],
    );
    let root = dir.path().join("out");
    let built = build(
        &planned(&project),
        &root,
        &or_project::BuildOptions::default(),
    )
    .expect("a locked file does not stop a build");
    assert_eq!(built.verification.locked, ["stream/sealed.ytd"]);

    let report = or_project::resource::check(&built.folder, &Default::default());
    assert_eq!((report.streamed, report.opened, report.locked), (1, 0, 1));
    let about: Vec<&str> = (report.findings.iter())
        .filter(|f| f.file.as_deref() == Some("stream/sealed.ytd"))
        .map(|f| f.code)
        .collect();
    assert_eq!(about, ["file-locked"]);
    assert_eq!(report.count(or_project::content::rule::Severity::Error), 0);

    let kinds = or_project::acceptance::kinds_in(&built.folder).expect("a folder a build wrote");
    assert_eq!(kinds.get("ytd"), Some(&1), "{kinds:?}");
}

/// The names in `dir`, hidden ones too, in order.
fn names(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    found.sort();
    found
}

#[test]
fn a_folder_that_openrage_did_not_build_is_never_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let project = project(dir.path(), &[("a.lua", b"a")]);
    let root = dir.path().join("out");
    write(&root.join("pack/mine.txt"), b"a resource written by hand");
    let before = snapshot(&root.join("pack"));

    for run in 1..=2 {
        let refused = build(
            &planned(&project),
            &root,
            &or_project::BuildOptions::default(),
        )
        .expect_err(&format!("build {run} was allowed"));
        assert!(matches!(refused, BuildError::Refused(_)), "{refused}");
        assert!(
            refused.to_string().contains("did not build"),
            "it does not say why: {refused}"
        );
        assert_eq!(snapshot(&root.join("pack")), before, "build {run}");
    }
    assert_eq!(
        names(&root),
        ["pack"],
        "a refused build left a folder beside it"
    );
}
