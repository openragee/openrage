//! Creating a source: an empty one that validates and compiles, to be filled, and one made of pictures that holds the pictures
//! and no DDS. Neither chooses a platform: the layout a source compiles through is one constant, and a build moves the file.

mod common;

use std::fs;

use or_source::asset::Source;
use or_source::create;
use or_source::textures;

fn names(dir: &std::path::Path) -> Vec<String> {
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
fn a_name_that_is_taken_gets_a_number_and_a_name_no_host_can_create_is_refused() {
    let project = tempfile::tempdir().unwrap();
    create::new_source(project.path(), textures::KIND, "shirts").unwrap();

    let second = create::new_source(project.path(), textures::KIND, "shirts").unwrap();

    assert_eq!(
        second.path,
        project.path().join("sources/shirts_2.textures.src")
    );
    assert_eq!(
        Source::open(&second.path).unwrap().manifest.name,
        "shirts_2",
        "two sources of one name would cook into one file"
    );
    for bad in ["", "a/b", "CON", "x.", "a:b"] {
        let refused = create::new_source(project.path(), textures::KIND, bad)
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("cannot be the name") || refused.contains("device name"),
            "{bad:?}: {refused}"
        );
    }
    assert_eq!(
        names(&project.path().join("sources")),
        ["shirts.textures.src", "shirts_2.textures.src"],
        "a refusal leaves nothing behind"
    );
}

#[test]
fn a_kind_with_no_empty_form_is_refused_by_name_and_the_table_lists_what_can_be_started() {
    let project = tempfile::tempdir().unwrap();

    let refused = create::new_source(project.path(), "drawables", "x")
        .unwrap_err()
        .message;

    assert!(refused.contains("drawables"), "{refused}");
    let listed: Vec<&str> = create::KINDS.iter().map(|k| k.kind).collect();
    assert_eq!(listed, [textures::KIND]);
    assert!(
        (create::KINDS.iter()).all(|k| !k.label.is_empty()),
        "every row says what it makes"
    );
    assert!(
        create::WHY_NOT_THE_REST.contains("base"),
        "and the rest say why not"
    );
    assert!(!project.path().join("sources").exists());
}
