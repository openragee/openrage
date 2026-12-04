//! Every write asks the jobs reading what it would replace: a conversion's and a glTF
//! export's write are refused naming the job, an overlay save goes ahead while a job reads
//! the shipped archive it writes beside, and a save inside the install the Uses read mounts
//! is never held back, the index being read again.
//!
//! ⚠ A job reads until the per-frame tick takes what it ended with, so nothing here ticks
//! the jobs before it writes, and a fast job still holds its files.

use std::path::PathBuf;

use crate::state::jobs::JobKind;
use crate::state::tests::support::archives::errors;
use crate::state::tests::support::convert::written_by_the_job;
use crate::state::tests::support::jobs::{all_there, building, ended, made, named, BUILD};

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
