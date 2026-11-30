//! Importing a game file: its bytes become a source folder that a person can edit, beside the project
//! file, and nothing about the file it came from, or a source that is there already, is changed.

mod common;
mod model_fixtures;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use common::{legacy_dictionary, ramp, Spec};
use model_fixtures::{drawable, geometry, ydr};
use or_io::codec::texture::GrcTextureFormat;
use or_io::container::{RpfArchive, RpfBuilder, RpfEntry};
use or_source::asset::Source;
use or_source::game_import::{import, Facts, FileReport, Input, Options, Report, Verdict};
use or_source::models;
use serde_json::json;

fn ytd(texture: &'static str, salt: u32) -> Vec<u8> {
    legacy_dictionary(&[Spec::new(
        texture,
        GrcTextureFormat::DXT5,
        ramp(16, 16, salt),
    )])
}

fn game(virtual_path: &str) -> Facts {
    Facts {
        from_game: true,
        virtual_path: Some(virtual_path.to_string()),
        game_build: Some("3258".to_string()),
        ..Facts::default()
    }
}

fn loose() -> Facts {
    Facts::default()
}

/// A folder of files a person took out of the game: no archive path can be known.
fn the_games() -> Facts {
    Facts {
        from_game: true,
        ..Facts::default()
    }
}

fn given<'a>(name: &'a str, bytes: &'a [u8], facts: Facts) -> Input<'a> {
    Input::Bytes { name, bytes, facts }
}

fn run(root: &Path, inputs: &[Input<'_>]) -> Report {
    import(root, inputs, &Options::default())
}

fn only(report: &Report) -> &FileReport {
    assert_eq!(report.files.len(), 1, "{report:#?}");
    &report.files[0]
}

fn made(report: &Report) -> PathBuf {
    match &only(report).verdict {
        Verdict::Made { folder } => folder.clone(),
        other => panic!("expected a source to be made, got {other:?}: {report:#?}"),
    }
}

/// The names in `dir`, sorted; none when it is not there.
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

fn write(path: &Path, body: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

/// Sets a file's modification time to a month ago, so a write after it shows.
fn age(path: &Path) -> SystemTime {
    let then = SystemTime::now() - Duration::from_secs(30 * 86_400);
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(then)
        .unwrap();
    fs::metadata(path).unwrap().modified().unwrap()
}

#[test]
fn an_import_never_modifies_its_input_a_file_a_folder_or_the_archive_an_entry_came_out_of() {
    let work = tempfile::tempdir().unwrap();
    let project = work.path().join("project");
    let input = work.path().join("input");
    let bytes = ytd("bark", 1);
    let file = input.join("bark_set.ytd");
    let kept = input.join("notes").join("readme.txt");
    write(&file, &bytes);
    write(&kept, b"hello");
    let (file_time, kept_time) = (age(&file), age(&kept));
    let folder_time = fs::metadata(&input).unwrap().modified().unwrap();

    let report = run(
        &project,
        &[Input::Path {
            path: &input,
            facts: the_games(),
        }],
    );
    assert_eq!(report.files.len(), 2, "{report:#?}");
    assert_eq!(fs::read(&file).unwrap(), bytes);
    assert_eq!(fs::read(&kept).unwrap(), b"hello");
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), file_time);
    assert_eq!(fs::metadata(&kept).unwrap().modified().unwrap(), kept_time);
    assert_eq!(
        fs::metadata(&input).unwrap().modified().unwrap(),
        folder_time
    );
    assert_eq!(
        names(&input),
        ["bark_set.ytd", "notes"],
        "nothing is added beside it"
    );

    // An entry of an archive: its bytes are handed in, and the archive is left as it was.
    let archive_bytes = RpfBuilder::default()
        .insert_with("x/bark_other.ytd", ytd("moss", 2), true)
        .unwrap()
        .to_bytes()
        .unwrap();
    let rpf = work.path().join("synthetic.rpf");
    write(&rpf, &archive_bytes);
    let rpf_time = age(&rpf);
    let archive = RpfArchive::open(&rpf).unwrap();
    let index = archive
        .entries
        .iter()
        .position(|e| !matches!(e, RpfEntry::Directory(_)))
        .expect("the archive holds the file");
    let entry = archive.read_entry(index as u32).unwrap();

    let report = run(
        &project,
        &[given(
            "bark_other.ytd",
            &entry,
            game("synthetic.rpf/x/bark_other.ytd"),
        )],
    );
    made(&report);
    assert_eq!(fs::read(&rpf).unwrap(), archive_bytes);
    assert_eq!(fs::metadata(&rpf).unwrap().modified().unwrap(), rpf_time);
}

#[test]
fn a_data_meta_is_kept_under_files_at_its_own_folder_path_not_made_a_stream_source() {
    let work = tempfile::tempdir().unwrap();
    let (project, input) = (work.path().join("project"), work.path().join("incoming"));
    write(&project.join("mine.openrage-proj"), b"{}");
    write(&input.join("data/handling.meta"), b"<CHandlingDataMgr/>");

    let report = run(
        &project,
        &[Input::Path {
            path: &input,
            facts: loose(),
        }],
    );
    assert!(
        matches!(only(&report).verdict, Verdict::Kept { copied_to: Some(_) }),
        "{report:#?}"
    );
    assert_eq!(
        fs::read(project.join("files/data/handling.meta")).unwrap(),
        b"<CHandlingDataMgr/>"
    );
    assert!(!project.join("sources").exists(), "{report:#?}");
}

/// The bones a glb states for its skin, by the source folder the door made.
fn skin_of(folder: &Path) -> (usize, usize) {
    let scene = or_interchange::gltf::read::load(
        Path::new("model.glb"),
        &fs::read(folder.join("model.glb")).unwrap(),
    )
    .unwrap();
    (
        scene.objects[0].bones.len(),
        scene.primitives().filter(|p| !p.joints.is_empty()).count(),
    )
}

#[test]
fn a_ped_component_imported_with_its_reference_skeleton_has_its_skin_and_one_it_does_not_fit_still_comes_in(
) {
    use model_fixtures::reference;
    let root = tempfile::tempdir().unwrap();
    // The door skips a file it has made a source of already, so each import is of other bytes.
    let component = |lift: f32| ydr(drawable("jbib_000_u", vec![geometry(6, true, lift)], None));
    let made = |facts: Facts, name: &str, lift: f32| {
        let bytes = component(lift);
        let report = import(
            root.path(),
            &[Input::Bytes {
                name,
                bytes: &bytes,
                facts,
            }],
            &Options::default(),
        );
        let Verdict::Made { folder } = &report.files[0].verdict else {
            panic!("{:?}", report.files);
        };
        folder.clone()
    };

    // With nothing to bind to, a ped component's glb states no skin: its weights are the base's.
    let bare = made(loose(), "jbib_000_u.ydr", 0.0);
    assert_eq!(skin_of(&bare), (0, 0));

    // With the skeleton of the ped, the glb has the bones and the weights of every primitive.
    let skeleton = reference(8);
    let facts = Facts {
        skeleton: or_source::game_import::Skeleton::of(skeleton.clone()),
        ..loose()
    };
    let skinned = made(facts, "jbib_001_u.ydr", 3.0);
    assert_eq!(skin_of(&skinned), (8, 1));
    let source = Source::open(&skinned).unwrap();
    assert_eq!(
        source.manifest.origin.extra["reference_skeleton"],
        json!("embedded")
    );
    assert!(
        models::compile(&source).is_ok(),
        "the source still compiles"
    );

    // A skeleton the palette outgrows does not refuse the file: it comes in as it did, and the source says why.
    let too_small = Facts {
        skeleton: or_source::game_import::Skeleton::of(reference(2)),
        ..loose()
    };
    let unfit = made(too_small, "jbib_002_u.ydr", 6.0);
    assert_eq!(skin_of(&unfit), (0, 0));
    let said = Source::open(&unfit).unwrap().manifest.origin.extra["reference_skeleton"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(said.starts_with("not embedded: "), "{said}");
}
