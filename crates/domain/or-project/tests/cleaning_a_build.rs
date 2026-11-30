//! Clean removes what a build left and nothing else: not the project, not a folder OpenRage did not build.

use std::path::Path;

use or_project::{clean, BuildError};

fn write(path: &Path, body: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

#[test]
fn clean_refuses_a_folder_openrage_did_not_build() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("build");
    write(&root.join("pack/their-file.lua"), b"theirs");

    let refused = clean(&root, "pack").expect_err("no marker says OpenRage built it");

    assert!(matches!(refused, BuildError::Refused(_)), "{refused:?}");
    assert!(
        root.join("pack/their-file.lua").is_file(),
        "the folder was touched"
    );
}
