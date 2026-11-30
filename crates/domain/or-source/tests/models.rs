//! A drawable or a drawable dictionary extracted to a source folder and compiled back, on drawables the suite builds.

mod model_fixtures;

use std::path::{Path, PathBuf};

use model_fixtures::{drawable, geometry, meshes, read_ydr, reference, same_positions, ydd, ydr};
use or_interchange::gltf::{self, Container};
use or_source::asset::Source;
use or_source::models::{self, Compiled, Extraction};
use or_source::Problem;
use serde_json::{json, Value};

fn how() -> Extraction<'static> {
    Extraction {
        from_game: false,
        virtual_path: None,
        textures: false,
        skeleton: None,
    }
}

fn extract_ydr(parent: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    models::extract_drawable(bytes, name, parent, &how())
        .unwrap_or_else(|problems| panic!("extract: {problems:#?}"))
}

fn compile(dir: &Path) -> Compiled {
    models::compile(&Source::open(dir).unwrap())
        .unwrap_or_else(|problems| panic!("compile: {problems:#?}"))
}

fn said(problems: &[Problem]) -> String {
    problems
        .iter()
        .map(Problem::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Two geometries, so a pairing that confuses them shows.
fn two_geometries() -> Vec<u8> {
    ydr(drawable(
        "subject",
        vec![geometry(6, false, 0.0), geometry(9, false, 40.0)],
        None,
    ))
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    out.sort();
    out
}

fn set_json(path: &Path, edit: impl FnOnce(&mut Value)) {
    let mut value: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    edit(&mut value);
    std::fs::write(path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
}

#[test]
fn a_source_compiles_back_to_the_same_meshes() {
    let scratch = tempfile::tempdir().unwrap();
    let bytes = two_geometries();
    let folder = extract_ydr(scratch.path(), "subject", &bytes);
    let compiled = compile(&folder);

    assert_eq!(compiled.file_name, "subject.ydr");
    let (before, after) = (
        meshes(&read_ydr(&bytes).base),
        meshes(&read_ydr(&compiled.bytes).base),
    );
    assert!(same_positions(&before.positions, &after.positions));
    assert_eq!(before.indices, after.indices);
    assert_eq!(before.skin, after.skin);
    assert!(
        compiled.report.iter().any(|l| l.contains("2 geometries")),
        "{:?}",
        compiled.report
    );
}

#[test]
fn a_reference_skeleton_the_palette_outgrows_is_refused_naming_the_bone() {
    let scratch = tempfile::tempdir().unwrap();
    let bytes = ydr(drawable("jbib", vec![geometry(6, true, 0.0)], None));
    // The palette names bone 5.
    let skeleton = reference(5);
    let problems = models::extract_drawable(
        &bytes,
        "jbib",
        scratch.path(),
        &Extraction {
            skeleton: Some(&skeleton),
            ..how()
        },
    )
    .unwrap_err();
    let why = said(&problems);
    assert!(why.contains("bone 5") && why.contains("5 bones"), "{why}");
}

#[test]
fn a_file_that_is_not_a_drawable_is_refused_as_data() {
    let scratch = tempfile::tempdir().unwrap();
    let why = said(
        &models::extract_drawable(b"not a resource", "x", scratch.path(), &how()).unwrap_err(),
    );
    assert!(why.contains("not a .ydr"), "{why}");
    let why = said(&models::extract_drawables(b"RSC7", "x", scratch.path(), &how()).unwrap_err());
    assert!(why.contains("not a .ydd"), "{why}");
    // A .ydd is no .ydr: the version a file states is read against the format it is offered as.
    let dictionary = ydd(vec![(
        "alpha",
        drawable("alpha", vec![geometry(6, false, 0.0)], None),
    )]);
    assert!(models::extract_drawable(&dictionary, "x", scratch.path(), &how()).is_err());
    assert_eq!(
        files_in(scratch.path()),
        Vec::<String>::new(),
        "a refusal left a folder"
    );
}

/// The glb of `folder` with its skin's bones listed in the order `reorder` makes of them.
fn relist_the_bones(folder: &Path, reorder: impl Fn(&mut Vec<or_interchange::Bone>)) {
    let path = folder.join("model.glb");
    let mut scene =
        gltf::read::load(Path::new("model.glb"), &std::fs::read(&path).unwrap()).unwrap();
    let before: Vec<String> = scene.objects[0]
        .bones
        .iter()
        .map(|b| b.name.clone())
        .collect();
    reorder(&mut scene.objects[0].bones);
    let after: Vec<String> = scene.objects[0]
        .bones
        .iter()
        .map(|b| b.name.clone())
        .collect();
    for primitive in scene.objects[0]
        .meshes
        .iter_mut()
        .flat_map(|m| m.primitives.iter_mut())
    {
        for joints in &mut primitive.joints {
            for joint in joints.iter_mut() {
                let name = &before[usize::from(*joint)];
                *joint = after.iter().position(|n| n == name).unwrap_or(0) as u16;
            }
        }
    }
    // A bone's parent is an index too.
    for bone in &mut scene.objects[0].bones {
        bone.parent = None;
    }
    std::fs::write(&path, gltf::write(&scene, "jbib", Container::Glb).primary).unwrap();
}

#[test]
fn a_glb_that_lists_the_bones_in_another_order_is_bound_by_the_bones_names() {
    let scratch = tempfile::tempdir().unwrap();
    let bytes = ydr(drawable("jbib", vec![geometry(6, true, 0.0)], None));
    let skeleton = reference(8);
    let folder = models::extract_drawable(
        &bytes,
        "jbib",
        scratch.path(),
        &Extraction {
            skeleton: Some(&skeleton),
            ..how()
        },
    )
    .unwrap();
    set_json(&folder.join("drawable.json"), |v| {
        v["import"]["keep_skinning"] = json!(false);
    });
    // The drawable states the bones it binds to, by name, in the order its palette indexes them.
    let rules: Value =
        serde_json::from_str(&std::fs::read_to_string(folder.join("drawable.json")).unwrap())
            .unwrap();
    assert_eq!(rules["skeleton"].as_array().unwrap().len(), 8);
    assert_eq!(rules["skeleton"][5], "ref5");

    // A tool that writes the bones back in the opposite order, as one that sorts them might.
    relist_the_bones(&folder, |bones| bones.reverse());
    let (before, after) = (
        meshes(&read_ydr(&bytes).base),
        meshes(&read_ydr(&compile(&folder).bytes).base),
    );
    assert_eq!(
        before.skin, after.skin,
        "the weights followed the position and not the name"
    );
}

#[test]
fn a_skin_imported_into_a_source_extracted_without_the_skeleton_is_refused_and_not_bound_by_position(
) {
    let bytes = ydr(drawable("jbib", vec![geometry(6, true, 0.0)], None));
    let skeleton = reference(8);
    let beside_parent = tempfile::tempdir().unwrap();
    let beside = models::extract_drawable(
        &bytes,
        "jbib",
        beside_parent.path(),
        &Extraction {
            skeleton: Some(&skeleton),
            ..how()
        },
    )
    .unwrap();
    let bare_parent = tempfile::tempdir().unwrap();
    let bare = extract_ydr(bare_parent.path(), "jbib", &bytes);

    // A tool's file: the same skin with its bones listed the other way round, so a joint's
    // position is no longer the bone it names.
    let tool = tempfile::tempdir().unwrap();
    std::fs::copy(beside.join("model.glb"), tool.path().join("model.glb")).unwrap();
    relist_the_bones(tool.path(), |bones| bones.reverse());
    let file = tool.path().join("model.glb");

    let before = meshes(&read_ydr(&bytes).base);
    models::import(&Source::open(&beside).unwrap(), None, &file)
        .unwrap_or_else(|p| panic!("beside the skeleton: {p:#?}"));
    assert_eq!(
        meshes(&read_ydr(&compile(&beside).bytes).base).skin,
        before.skin,
        "beside the skeleton the names put every weight back on its bone"
    );

    let kept = std::fs::read(bare.join("model.glb")).unwrap();
    let why = said(&models::import(&Source::open(&bare).unwrap(), None, &file).unwrap_err());
    assert!(
        why.contains("drawable.json lists no bone names")
            && why.contains("reference_skeleton")
            && why.contains("keep_skinning"),
        "{why}"
    );
    assert_eq!(
        std::fs::read(bare.join("model.glb")).unwrap(),
        kept,
        "a refused import left the model changed"
    );
    assert_eq!(
        meshes(&read_ydr(&compile(&bare).bytes).base).skin,
        before.skin
    );
}

#[test]
fn a_protected_asset_is_refused_with_a_message_that_says_what_it_is() {
    let scratch = tempfile::tempdir().unwrap();
    // Not an RSC7 resource: the file opens with FXAP, and what follows is its author's.
    let mut protected = b"FXAP".to_vec();
    protected.extend(std::iter::repeat_n(0x5Au8, 200));

    let why =
        said(&models::extract_drawables(&protected, "x", scratch.path(), &how()).unwrap_err());
    assert!(
        why.contains("protected asset") && why.contains("FXAP") && why.contains(".ydd"),
        "{why}"
    );
    let why = said(&models::extract_drawable(&protected, "x", scratch.path(), &how()).unwrap_err());
    assert!(
        why.contains("protected asset") && why.contains(".ydr"),
        "{why}"
    );
    let why = models::reference_skeleton("yft", &protected)
        .unwrap_err()
        .message;
    assert!(
        why.contains("protected asset") && why.contains(".yft"),
        "{why}"
    );
    assert_eq!(files_in(scratch.path()), Vec::<String>::new());

    // The same bytes without the marker fail as the unreadable file they are.
    let mut plain = protected;
    plain[..4].copy_from_slice(b"JUNK");
    let why = said(&models::extract_drawables(&plain, "x", scratch.path(), &how()).unwrap_err());
    assert!(!why.contains("protected"), "{why}");
}
