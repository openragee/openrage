//! `Gta5` over a synthetic install built here, and once over a real one.
//!
//! The synthetic install is a scratch directory holding an unencrypted
//! `common.rpf`, so it needs no keys and runs on a clean checkout. The real
//! run needs `OPENRAGE_GAME_ROOT` and records its skip without it.

use std::path::{Path, PathBuf};

use or_io::container::rpf::RpfBuilder;
use or_io::decl::Open;
use or_io::gta5::*;
use or_title::{Gta5, InstallError};

fn filter(weight: f32) -> Option<Box<CrFrameFilterAny>> {
    Some(Box::new(CrFrameFilterAny::CrFrameFilterMultiWeight(
        CrFrameFilterMultiWeight {
            base: CrFrameFilter {
                r#type: Open::new(EFrameFilterType::MultiWeight),
                ..Default::default()
            },
            track_id_indices: vec![TrackIdIndex::new(0, 3, 0)],
            weights: vec![weight],
            ..Default::default()
        },
    )))
}

fn authored() -> CrFrameFilterDictionary {
    CrFrameFilterDictionary {
        codes: vec![0x100],
        entries: vec![filter(0.5)],
        ..Default::default()
    }
}

/// A fresh directory under the test target's scratch space.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("gta5_install")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

/// An install whose `common.rpf` holds `data/filters.yfd`.
fn synthetic_install(name: &str) -> PathBuf {
    let root = scratch(name).join("install");
    std::fs::create_dir_all(&root).expect("install root");
    RpfBuilder::default()
        .insert_with(
            "data/filters.yfd",
            authored()
                .to_bytes()
                .expect("the authored dictionary saves"),
            false,
        )
        .expect("add the file")
        .save(root.join("common.rpf"))
        .expect("save the archive");
    root
}

#[test]
fn a_synthetic_install_opens_a_declared_file_by_name_and_saves_to_a_mod_folder() {
    let root = synthetic_install("opens_and_saves");
    let gta = Gta5::at(&root).expect("the synthetic install opens");

    let mut dict: CrFrameFilterDictionary = gta.open("filters.yfd").expect("opened by name");
    assert_eq!(dict, authored());
    assert_eq!(
        dict.save().unwrap_err().to_string(),
        or_io::Error::NoPath.to_string(),
        "a file opened out of an archive has no path to save back to"
    );

    if let Some(CrFrameFilterAny::CrFrameFilterMultiWeight(w)) = dict.entries[0].as_deref_mut() {
        w.weights[0] = 0.25;
    }
    let out = root.parent().unwrap().join("mods").join("filters.yfd");
    gta.save_to_mod(&dict, &out)
        .expect("saved outside the install");

    let saved = CrFrameFilterDictionary::open(&out).expect("the mod file reopens");
    assert_eq!(saved, dict);
    assert_eq!(
        gta.open::<CrFrameFilterDictionary>("FILTERS.YFD")
            .expect("a name is matched without case"),
        authored(),
        "the install is unchanged"
    );
}

#[test]
fn save_to_mod_refuses_a_path_inside_the_install() {
    let root = synthetic_install("refuses_inside");
    let gta = Gta5::at(&root).expect("the synthetic install opens");
    let dict = authored();

    let outside = root.parent().unwrap().join("elsewhere");
    for path in [
        root.join("filters.yfd"),
        root.join("mods").join("filters.yfd"),
        outside
            .join("..")
            .join("install")
            .join("x")
            .join("filters.yfd"),
    ] {
        match gta.save_to_mod(&dict, &path) {
            Err(InstallError::InsideInstall { .. }) => {}
            other => panic!("{} was not refused: {other:?}", path.display()),
        }
        assert!(!path.exists(), "{} was written", path.display());
    }
    assert!(
        !root.join("mods").exists(),
        "a refused save made a directory"
    );
}
