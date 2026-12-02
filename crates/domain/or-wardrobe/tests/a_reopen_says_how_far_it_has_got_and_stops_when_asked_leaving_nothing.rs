//! Reopening a built pack or a grzyClothTool project tells how many files it has read and which one it is on, and a stop asked
//! for before it is done leaves nothing behind: no project folder, and the pack it read is not touched.
//!
//! ⚠ Reads files; it says nothing about the game loading the pack.

mod common;

use std::path::{Path, PathBuf};

use common::{garment, put_bytes, ydd, ytd, JBIB};
use or_project::{build_all, Container, Module, Output, OutputKind, Project};
use or_wardrobe::edit::{Error as EditError, Watch};
use or_wardrobe::reopen::{reopen_watched, Error, Options};
use or_wardrobe::{plans, Ped, Wardrobe};

/// The folder a build of a pack of one jacket wrote as a singleplayer DLC.
fn a_built_dlc(dir: &Path) -> PathBuf {
    put_bytes(dir, "models/jacket.ydd", &ydd("jacket"));
    put_bytes(dir, "textures/a.ytd", &ytd("a"));
    let mut w = Wardrobe::new("demo");
    w.garments.push(garment(
        Ped::Male,
        JBIB,
        Some(0),
        "models/jacket.ydd",
        &["textures/a.ytd"],
    ));
    w.write(dir).unwrap();
    let container = Container {
        modules: vec![Module::clothing("wardrobe", ".")],
        outputs: vec![Output::of(
            OutputKind::SingleplayerDlc,
            "out",
            "demo",
            &["wardrobe"],
        )],
    };
    let path = dir.join("pack.openrage-proj");
    Project::create(&path, &container, &[]).unwrap();
    let plans = plans(&Project::load(&path).unwrap(), "out").unwrap();
    let out = dir.join("build");
    let or_project::BatchBuilt {
        built,
        error: stopped,
    } = build_all(&plans, &out, &or_project::BuildOptions::default());
    assert!(stopped.is_none(), "{stopped:?}");
    built[0].folder.clone()
}

fn stopped() -> Watch {
    let watch = Watch::default();
    watch.cancel.set();
    watch
}

#[test]
fn a_reopen_counts_the_files_it_reads_and_a_stop_asked_for_makes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let built = a_built_dlc(dir.path());
    let into = dir.path().join("reopened");

    let watch = Watch::default();
    let made = reopen_watched(&built, &into, &Options::default(), &watch).expect("it reopens");
    assert_eq!(made.garments, 1);
    let seen = watch.progress.snapshot();
    assert!(
        seen.attempted > 0 && !seen.item.is_empty(),
        "the files it read were counted and the last one named: {seen:?}"
    );

    let asked = dir.path().join("asked");
    let refused = reopen_watched(&built, &asked, &Options::default(), &stopped());
    assert!(
        matches!(refused, Err(Error::Edit(EditError::Stopped))),
        "{refused:?}"
    );
    assert!(!asked.exists(), "a stop leaves no project folder");
}
