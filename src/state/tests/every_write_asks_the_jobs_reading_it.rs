//! Every write asks the jobs reading what it would replace: a conversion's and a glTF
//! export's write are refused naming the job, an overlay save goes ahead while a job reads
//! the shipped archive it writes beside, and a save inside the install the Uses read mounts
//! is never held back, the index being read again.
//!
//! ⚠ A job reads until the per-frame tick takes what it ended with, so nothing here ticks
//! the jobs before it writes, and a fast job still holds its files.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use or_interchange::Scene;
use or_io::Generation;

use super::converting_from_the_app::written_by_the_job;
use super::nested_archives_survive_a_save::errors;
use super::no_save_replaces_a_file_a_job_reads::{ended, named, running};
use crate::state::convert::{Converted, ConvertedFile};
use crate::state::gltf::{Asked, Export, ExportChoice};
use crate::state::jobs::JobKind;
use crate::state::AppState;

pub(in crate::state) const BUILD: &str = "DLC pack mypack";

/// A DLC pack `mypack` being built in `state` from a folder of `scratch`: the folder inside it that the build reads.
pub(in crate::state) fn pack_built_from(state: &mut AppState, scratch: &Path) -> PathBuf {
    let source = scratch.join("mypack_src");
    let props = source.join("x64").join("levels").join("gta5").join("props");
    std::fs::create_dir_all(&props).expect("the folders");
    std::fs::write(props.join("props.ityp"), b"archetypes").expect("a file of the pack");
    state.ask_dlc_pack(source);
    if let Some(asked) = state.bg.dlc_pack.asked.as_mut() {
        asked.spec.name = "mypack".into();
        asked.recheck();
    }
    state.create_dlc_pack(scratch.join("built"));
    assert!(
        running(state, JobKind::DlcPack),
        "the build did not start: {:?}",
        errors(state)
    );
    props
}

/// A DLC pack `mypack` being built from a folder: the state, and the folder inside it that the build reads.
pub(in crate::state) fn building(scratch: &Path) -> (AppState, PathBuf) {
    let mut state = AppState::new();
    let props = pack_built_from(&mut state, scratch);
    (state, props)
}

/// What a conversion made of files called `names`, as its worker hands it over.
pub(in crate::state) fn made(names: &[&str]) -> Converted {
    let file = |name: &&str| ConvertedFile {
        name: name.to_string(),
        outcome: Ok(or_cli::Retargeted {
            from: Generation::Gen8,
            to: Generation::Gen9,
            bytes: b"converted".to_vec(),
            report: Default::default(),
        }),
    };
    Converted {
        files: names.iter().map(file).collect(),
        without_database: true,
        of_document: false,
    }
}

/// A glTF export of `scene`, worked out and waiting on where it goes.
pub(in crate::state) fn exported(scene: Scene) -> Asked {
    Asked::Export(Export {
        name: "prop.ydr".into(),
        bytes: Arc::new(Vec::new()),
        choice: ExportChoice {
            entry: None,
            every_lod: false,
            textures: true,
            glb: true,
        },
        drawables: Vec::new(),
        made: Some(Ok(scene)),
        gta6: None,
    })
}

/// Whether `files` are all there, as `files` lists them.
pub(in crate::state) fn all_there(files: &[PathBuf]) -> bool {
    files.iter().all(|file| file.is_file())
}

/// ⚠ Each way is tried on the files as they stood, so one that wrote would mark
/// the ways after it: `wrote` is judged against `files`, which every way leaves.
#[test]
fn a_conversion_written_into_a_folder_a_pack_is_built_from_is_refused_naming_the_build() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (mut state, props) = building(scratch.path());
    let elsewhere = scratch.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).expect("a folder outside the pack");

    let mut failed = Vec::new();
    let ways: [(&str, &[&str], PathBuf); 2] = [
        ("one file", &["prop.ydr"], props.join("prop.ydr")),
        ("several files", &["a.ydr", "b.ydr"], props.clone()),
    ];
    for (what, names, dest) in &ways {
        let names: &[&str] = names;
        let files: Vec<PathBuf> = match names {
            [_] => vec![dest.clone()],
            _ => names.iter().map(|name| dest.join(name)).collect(),
        };
        state.bg.convert.done = Some(made(names));
        state.write_conversion(dest.clone(), None);
        written_by_the_job(&mut state);
        if files.iter().any(|file| file.exists()) {
            failed.push(format!("{what}: written into the pack's folder"));
        } else if !named(&state, BUILD) {
            failed.push(format!(
                "{what}: the refusal names no build: {:?}",
                errors(&state)
            ));
        } else if state.bg.convert.done.is_none() {
            failed.push(format!("{what}: the refusal dropped the question"));
        }
        state.toasts.clear();
    }
    assert!(failed.is_empty(), "while the pack was built: {failed:?}");

    // Nothing the build reads is replaced here, so it goes ahead.
    let beside = elsewhere.join("prop.ydr");
    state.bg.convert.done = Some(made(&["prop.ydr"]));
    state.write_conversion(beside.clone(), None);
    written_by_the_job(&mut state);
    assert!(
        all_there(&[beside]),
        "a conversion written outside the pack's folder: {:?}",
        errors(&state)
    );

    ended(&mut state, JobKind::DlcPack);
    state.bg.convert.done = Some(made(&["prop.ydr"]));
    let dest = props.join("prop.ydr");
    state.write_conversion(dest.clone(), None);
    written_by_the_job(&mut state);
    assert!(
        all_there(&[dest]),
        "the conversion once the pack was built: {:?}",
        errors(&state)
    );
}
