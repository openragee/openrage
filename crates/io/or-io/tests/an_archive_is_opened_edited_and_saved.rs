//! An archive on disk is opened, edited as a builder and saved, which is how the editor and the CLI
//! change one: `RpfArchive::open`, `edit`, `insert`, `remove`, `rename` and `save`.

use or_io::container::rpf::{BodyForm, RpfArchive, RpfBuilder, RpfVersion};
use std::path::Path;

fn text() -> Vec<u8> {
    b"the same words again ".repeat(200)
}

fn blob() -> Vec<u8> {
    (0..3000u32).map(|i| (i * 7) as u8).collect()
}

/// The files every archive here starts with: one compressible, one that is not, and one loose.
fn starting_files(builder: &mut RpfBuilder) {
    builder
        .insert_with("data/a.txt", text(), true)
        .unwrap()
        .insert_with("data/b.bin", blob(), false)
        .unwrap()
        .insert_with("c.dat", b"loose".to_vec(), true)
        .unwrap();
}

fn written(version: RpfVersion, path: &Path) {
    let mut builder = RpfBuilder::new(version);
    starting_files(&mut builder);
    builder.save(path).unwrap();
}

#[test]
fn an_rpf7_is_opened_edited_and_saved_to_another_path() {
    let dir = tempfile::tempdir().unwrap();
    let (from, to) = (dir.path().join("from.rpf"), dir.path().join("to.rpf"));
    written(RpfVersion::Rpf7, &from);
    let before = std::fs::read(&from).unwrap();

    let mut edit = RpfArchive::open(&from).unwrap().edit().unwrap();
    edit.insert("Data/New.txt", b"new".to_vec()).unwrap();
    assert_eq!(edit.remove("c.dat"), 1);
    assert_eq!(edit.rename("data/b.bin", "data/renamed.bin").unwrap(), 1);
    edit.save(&to).unwrap();

    assert_eq!(
        std::fs::read(&from).unwrap(),
        before,
        "the source is as it was"
    );
    let saved = RpfArchive::open(&to).unwrap();
    assert_eq!(saved.file_count(), 3);
    assert_eq!(saved.read("data/a.txt").unwrap(), text());
    assert_eq!(saved.read("data/renamed.bin").unwrap(), blob());
    assert_eq!(saved.read("data/new.txt").unwrap(), b"new");
    assert!(saved.find("c.dat").is_none());
    assert!(saved.find("data/b.bin").is_none());
}

#[test]
fn a_save_replaces_the_file_the_archive_was_opened_from() {
    for version in [RpfVersion::Rpf7, RpfVersion::Rpf8, RpfVersion::Rpf2] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pack.rpf");
        written(version, &path);

        // ⚠ Taken before the save: an opened archive reads its file when asked, and the file is replaced.
        let stored = |archive: &RpfArchive| {
            ["data/a.txt", "data/b.bin"].map(|name| {
                let index = archive.find(name).unwrap();
                archive.read_form(index, BodyForm::AsStored).unwrap()
            })
        };
        let opened = RpfArchive::open(&path).unwrap();
        let stored_before = stored(&opened);
        let mut edit = opened.edit().unwrap();
        edit.insert("data/new.txt", b"new".to_vec()).unwrap();
        assert_eq!(edit.remove("c.dat"), 1);
        edit.save(&path).unwrap();

        let saved = RpfArchive::open(&path).unwrap();
        assert_eq!(saved.version, version);
        assert_eq!(saved.file_count(), 3, "{version}");
        assert_eq!(saved.read("data/a.txt").unwrap(), text(), "{version}");
        assert_eq!(saved.read("data/b.bin").unwrap(), blob(), "{version}");
        assert_eq!(saved.read("data/new.txt").unwrap(), b"new", "{version}");
        assert!(saved.find("c.dat").is_none(), "{version}");
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            1,
            "{version}: the temporary file is gone"
        );

        // Every version but RPF7 carries a body as it is stored, deflated and all.
        if version != RpfVersion::Rpf7 {
            assert_eq!(stored_before, stored(&saved), "{version}");
        }
    }
}
