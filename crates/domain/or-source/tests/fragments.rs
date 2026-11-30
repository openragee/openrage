//! A fragment (`.yft`) is a source of its own: its drawable is a glb that a compile puts back into
//! the fragment, and it is never read as a `.ydr` or a `.ydd`.

mod model_fixtures;

use std::fs;
use std::path::Path;

use model_fixtures::{drawable, geometry, meshes, same_positions, ydd, ydr, yft};
use or_interchange::extract::Extracted;
use or_interchange::import::Imported;
use or_io::decl::{File, Gen8, Gen9};
use or_io::gta5::{DrawableTarget, GtaFragType, SpdAABB};
use or_source::asset::Source;
use or_source::fragment;
use or_source::game_import::{import, kind_of, Facts, Input, Options, Verdict};
use or_source::models::{self, Extraction};
use or_test_support::{Corpus, TARGET_GEN8, TARGET_GEN9};

fn how(file: &str) -> Extraction<'_> {
    Extraction {
        from_game: true,
        virtual_path: Some(file),
        textures: false,
        skeleton: None,
    }
}

fn lamp() -> Vec<u8> {
    yft(drawable(
        "lamp",
        vec![geometry(6, false, 0.0), geometry(9, false, 3.0)],
        None,
    ))
}

fn compile(dir: &Path) -> Vec<u8> {
    fragment::compile(&Source::open(dir).unwrap())
        .unwrap_or_else(|problems| panic!("{}: {problems:#?}", dir.display()))
        .bytes
}

fn box_bits(b: &SpdAABB) -> [u32; 8] {
    [
        b.min.x.to_bits(),
        b.min.y.to_bits(),
        b.min.z.to_bits(),
        b.min.w.to_bits(),
        b.max.x.to_bits(),
        b.max.y.to_bits(),
        b.max.z.to_bits(),
        b.max.w.to_bits(),
    ]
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
fn a_yft_has_a_kind_of_its_own_and_is_never_a_drawable_or_a_dictionary() {
    assert_eq!(fragment::KIND, "fragment");
    for extension in ["yft", "YFT"] {
        let row = kind_of(extension).expect("a .yft has a row in the kind table");
        assert_eq!(row.kind, fragment::KIND);
        assert_ne!(row.kind, models::DRAWABLE);
        assert_ne!(row.kind, models::DRAWABLES);
    }
    for extension in ["ydr", "ydd"] {
        assert_ne!(kind_of(extension).unwrap().kind, fragment::KIND);
    }
}

#[test]
fn a_yft_is_refused_by_the_drawable_readers_and_a_drawable_by_the_fragment_reader() {
    let (fragment_bytes, drawable_bytes, dictionary_bytes) = (
        lamp(),
        ydr(drawable("lamp", vec![geometry(6, false, 0.0)], None)),
        ydd(vec![(
            "lamp",
            drawable("lamp", vec![geometry(6, false, 0.0)], None),
        )]),
    );
    let scratch = tempfile::tempdir().unwrap();
    let here = scratch.path();
    let one =
        models::extract_drawable(&fragment_bytes, "lamp", here, &how("lamp.yft")).unwrap_err();
    let many =
        models::extract_drawables(&fragment_bytes, "lamp", here, &how("lamp.yft")).unwrap_err();
    for (refused, extension) in [(one, "ydr"), (many, "ydd")] {
        let why = &refused[0].message;
        assert!(
            why.contains(&format!("not a .{extension} this build reads"))
                && why.contains("RSC7 version"),
            "{why}"
        );
    }
    for (bytes, file) in [
        (&drawable_bytes, "lamp.ydr"),
        (&dictionary_bytes, "lamp.ydd"),
    ] {
        let refused = fragment::extract(bytes, "lamp", here, &how(file)).unwrap_err();
        let why = &refused[0].message;
        assert!(
            why.contains("not a .yft this build reads") && why.contains("RSC7 version"),
            "{file}: {why}"
        );
    }
    assert_eq!(names(here), Vec::<String>::new(), "a refusal left a folder");
}

#[test]
fn a_yft_with_no_source_form_is_kept_as_a_compiled_file_and_the_report_says_why() {
    let project = tempfile::tempdir().unwrap();
    let empty = yft(drawable("hull", Vec::new(), None));
    let report = import(
        project.path(),
        &[
            Input::Bytes {
                name: "hull.yft",
                bytes: &empty,
                facts: Facts::default(),
            },
            Input::Bytes {
                name: "junk.yft",
                bytes: b"not a fragment",
                facts: Facts::default(),
            },
        ],
        &Options::default(),
    );
    for file in &report.files {
        assert!(
            matches!(file.verdict, Verdict::Kept { copied_to: Some(_) }),
            "{file:#?}"
        );
    }
    assert!(
        report.files[0].reason.contains("no geometry"),
        "{report:#?}"
    );
    assert_eq!(
        names(&project.path().join("files")),
        ["hull.yft", "junk.yft"]
    );
    assert!(!project.path().join("sources").exists());
    assert!(
        report.notes.iter().any(|n| n.contains("2 .yft")),
        "the report names the kind it kept: {report:#?}"
    );
}

/// What a corpus run counts.
#[derive(Default)]
struct Tally {
    fragments: usize,
    no_drawable_geometry: usize,
    sources: usize,
    geometries: usize,
}

fn every_yft<T: Extracted + Imported + DrawableTarget>(target: &str) -> Option<Tally>
where
    GtaFragType<T>: File,
{
    let files = Corpus::new(env!("CARGO_MANIFEST_DIR"), "yft")
        .target(target)
        .find_or_skip(&format!("every {target} corpus .yft comes back"))?;
    let scratch = tempfile::tempdir().unwrap();
    let mut tally = Tally::default();
    for path in files {
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        let name = file.trim_end_matches(".yft");
        let bytes = fs::read(&path).unwrap();
        tally.fragments += 1;
        let dir = match fragment::extract(&bytes, name, scratch.path(), &how(&file)) {
            Ok(dir) => dir,
            Err(problems)
                if problems[0].message.contains("no geometry")
                    || problems[0].message.contains("no common drawable") =>
            {
                tally.no_drawable_geometry += 1;
                continue;
            }
            Err(problems) => panic!("{file}: extract: {problems:#?}"),
        };
        tally.sources += 1;
        let compiled = compile(&dir);
        assert_eq!(compiled, compile(&dir), "{file}: two compiles differ");

        let (before, after) = (
            GtaFragType::<T>::from_bytes(&bytes).unwrap(),
            GtaFragType::<T>::from_bytes(&compiled).unwrap(),
        );
        let (was, is) = (
            &before.common_drawable.as_ref().unwrap().base,
            &after.common_drawable.as_ref().unwrap().base,
        );
        let (was_meshes, is_meshes) = (meshes(was), meshes(is));
        assert!(
            same_positions(&was_meshes.positions, &is_meshes.positions),
            "{file}: a position moved"
        );
        assert_eq!(was_meshes.indices, is_meshes.indices, "{file}: indices");
        assert_eq!(
            was_meshes.skin, is_meshes.skin,
            "{file}: the skinning changed"
        );
        assert_eq!(
            box_bits(&was.lod_group.bounds_box),
            box_bits(&is.lod_group.bounds_box),
            "{file}: the drawable box moved"
        );
        // The physics, the other drawables and the cloth are the base's.
        assert_eq!(before.drawables().len(), after.drawables().len(), "{file}");
        assert_eq!(before.child_count(), after.child_count(), "{file}");
        assert_eq!(before.tune_name, after.tune_name, "{file}");
        assert_eq!(before.env_cloth.len(), after.env_cloth.len(), "{file}");
        tally.geometries += was_meshes.positions.len();
        fs::remove_dir_all(&dir).unwrap();
    }
    Some(tally)
}

#[test]
fn every_corpus_yft_extracts_and_compiles_back_to_the_same_drawable() {
    let gen8 = every_yft::<Gen8>(TARGET_GEN8);
    let gen9 = every_yft::<Gen9>(TARGET_GEN9);
    for (what, tally) in [("Legacy", gen8), ("Enhanced", gen9)] {
        if let Some(t) = tally {
            println!(
                "{what}: {} fragments, {} sources written, {} with nothing to edit in the common \
                 drawable; {} geometries came back the same",
                t.fragments, t.sources, t.no_drawable_geometry, t.geometries
            );
            assert!(t.sources > 0, "{what}: no fragment became a source");
        }
    }
}
