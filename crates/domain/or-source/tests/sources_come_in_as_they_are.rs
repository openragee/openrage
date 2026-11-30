//! A source folder given to an import is taken as it is: an `asset.json`, a `.textures.src`, or a folder that holds sources
//! among its game files, and one step says how many came in. Nothing the import reads is changed.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{extract, legacy_dictionary, ramp, Spec};
use or_io::codec::texture::GrcTextureFormat;
use or_source::asset::Source;
use or_source::game_import::{import, Facts, Input, Options, Report, Verdict};

fn ytd(texture: &'static str, salt: u32) -> Vec<u8> {
    legacy_dictionary(&[Spec::new(
        texture,
        GrcTextureFormat::DXT5,
        ramp(16, 16, salt),
    )])
}

fn run(root: &Path, inputs: &[Input<'_>]) -> Report {
    import(root, inputs, &Options::default())
}

fn path(path: &Path) -> Input<'_> {
    Input::Path {
        path,
        facts: Facts::default(),
    }
}

fn counts(report: &Report) -> [usize; 4] {
    let mut counts = [0; 4];
    for file in &report.files {
        counts[match file.verdict {
            Verdict::Made { .. } => 0,
            Verdict::AlreadyASource { .. } => 1,
            Verdict::Kept { .. } => 2,
            Verdict::Refused => 3,
        }] += 1;
    }
    counts
}

fn made(report: &Report) -> Vec<PathBuf> {
    (report.files.iter())
        .filter_map(|f| match &f.verdict {
            Verdict::Made { folder } => Some(folder.clone()),
            _ => None,
        })
        .collect()
}

fn id_of(folder: &Path) -> String {
    Source::open(folder).unwrap().manifest.id
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn the_same_source_twice_is_already_a_source_and_a_source_of_the_project_is_one_too() {
    let elsewhere = tempfile::tempdir().unwrap();
    let source = extract(elsewhere.path(), "road", &ytd("road", 3));
    let project = tempfile::tempdir().unwrap();
    let first = run(project.path(), &[path(&source)]);
    let folder = made(&first).remove(0);

    let again = run(project.path(), &[path(&source), path(&folder)]);

    assert_eq!(counts(&again), [0, 2, 0, 0], "{again:#?}");
    assert!(again.created.is_empty(), "nothing was written");
    assert_eq!(
        names(&project.path().join("sources")),
        ["road.textures.src"]
    );
}

#[test]
fn a_copy_that_was_edited_comes_in_beside_the_original_with_an_id_of_its_own() {
    let elsewhere = tempfile::tempdir().unwrap();
    let source = extract(elsewhere.path(), "road", &ytd("road", 3));
    let project = tempfile::tempdir().unwrap();
    let first = made(&run(project.path(), &[path(&source)])).remove(0);
    // Someone changed the copy they hold, and the id went with it.
    fs::write(source.join("notes.txt"), b"my edit").unwrap();

    let report = run(project.path(), &[path(&source)]);

    assert_eq!(counts(&report), [1, 0, 0, 0], "{report:#?}");
    let second = made(&report).remove(0);
    assert_eq!(second, project.path().join("sources/road_2.textures.src"));
    assert_ne!(
        id_of(&second),
        id_of(&first),
        "two sources never share an id"
    );
    assert!(
        report.files[0].reason.contains("id of its own"),
        "{}",
        report.files[0].reason
    );
    assert_eq!(
        Source::open(&second).unwrap().manifest.name,
        "road",
        "the name inside is the source's own, and the folder takes the number"
    );
}
