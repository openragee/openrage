//! A singleplayer DLC and an `.oiv` leave out a source of the game's own content that the person did
//! not change, as a FiveM resource does, and ship it when the build says so. What they leave out is
//! also left out of the documents that name their files, so a pack never registers a file it does not
//! hold. The cooker here is a stand-in, since this crate knows no kind of source.

use std::path::Path;

use or_project::{
    plan_with, Container, Contribution, ManifestEntry, Module, Origin, Output, OutputKind, Plan,
    PlannedFile,
};
use sha2::{Digest, Sha256};

const HANDLING: &str = "<?xml version=\"1.0\"?>\n<CHandlingDataMgr/>\n";
const ORIGINAL: &[u8] = b"the game's own bytes";
const COOKED: &str = "stream/bark_set.bin";

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn document(path: &str, text: &str) -> PlannedFile {
    PlannedFile {
        path: path.to_string(),
        origin: Origin::Document(text.to_string()),
    }
}

/// A source folder that cooks to `path`, said to be the game's own when `ORIGINAL` is its payload.
fn source(project: &Path, path: &str) -> PlannedFile {
    PlannedFile {
        path: path.to_string(),
        origin: Origin::Cook {
            source: project.join("sources/bark_set.fake.src"),
            kind: "fake".into(),
            name: "bark_set".into(),
            bytes: ORIGINAL.len() as u64,
            game: vec![sha(ORIGINAL)],
        },
    }
}

fn container(kind: OutputKind, ship_unchanged: bool, takes: &[&str]) -> Container {
    let mut output = Output::of(kind, "out", "mypack", takes);
    output.ship_unchanged = ship_unchanged;
    Container {
        modules: takes
            .iter()
            .map(|id| match *id {
                "wardrobe" => Module::clothing("wardrobe", "wardrobe"),
                other => Module::files(other),
            })
            .collect(),
        outputs: vec![output],
    }
}

/// The plan of a project holding the handling file and, with `cooked`, the source that cooks `COOKED`.
fn plan_of(kind: OutputKind, ship_unchanged: bool, cooked: bool, project: &Path) -> Plan {
    let mut files = Contribution::of("files");
    files.files = vec![document("data/handling.meta", HANDLING)];
    files.manifest = vec![ManifestEntry {
        key: "data_file".into(),
        values: vec!["HANDLING_FILE".into(), "data/handling.meta".into()],
    }];
    if cooked {
        files.files.push(source(project, COOKED));
        files.manifest.push(ManifestEntry {
            key: "data_file".into(),
            values: vec!["HANDLING_FILE".into(), COOKED.into()],
        });
    }
    let plan = plan_with(
        &container(kind, ship_unchanged, &["files"]),
        "out",
        project,
        &[files],
    )
    .expect("the output is declared");
    assert!(plan.is_buildable(), "{:?}", plan.problems);
    plan
}

#[test]
fn the_plan_says_in_a_sentence_which_sources_it_leaves_out_unless_the_build_ships_them() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("pack");
    for kind in [OutputKind::SingleplayerDlc, OutputKind::OivPackage] {
        let left_out = plan_of(kind.clone(), false, true, &project);
        let said = left_out.notes.join(" ");
        assert!(
            said.contains("1 source") && said.contains("still the game's own file"),
            "{kind:?}: {said}"
        );
        assert!(
            said.contains("Ship a source that is still the game's own file"),
            "{kind:?} does not say how to ship it: {said}"
        );
        let shipped = plan_of(kind.clone(), true, true, &project);
        assert!(
            shipped.notes.iter().all(|n| !n.contains("left out")),
            "{:?}",
            shipped.notes
        );
        let none = plan_of(kind, false, false, &project);
        assert!(
            none.notes.iter().all(|n| !n.contains("left out")),
            "{:?}",
            none.notes
        );
    }
}
