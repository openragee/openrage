//! Dropping files on the Wardrobe adds the garments their names state, makes each model and texture a source
//! in the module's folder without replacing any, and Undo takes back what the drop did and nothing else.
//!
//! The models and textures are small valid files, since the door decompiles them; a cloth has no source form
//! and is the one file kept as it is.

use std::path::{Path, PathBuf};

use common::{ydd, ytd};
use or_wardrobe::edit::{add_clothes, undo};
use or_wardrobe::Wardrobe;

mod common;

const C: &str = "mp_m_freemode_01_mp_m_x";

fn module(dir: &Path) -> PathBuf {
    let module = dir.join("clothing");
    std::fs::create_dir_all(&module).unwrap();
    Wardrobe::new("x").write(&module).unwrap();
    module
}

fn put(root: &Path, rel: &str, bytes: &[u8]) -> PathBuf {
    let at = root.join(rel);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(&at, bytes).unwrap();
    at
}

/// The files of the pack, less its private folder (`.openrage`), which keeps the versions and what a Redo waits for.
fn files(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.file_name() == ".openrage" {
                continue;
            }
            if e.path().is_dir() {
                walk(base, &e.path(), out);
            } else {
                out.push(
                    e.path()
                        .strip_prefix(base)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn undo_takes_back_the_garments_and_the_files_the_drop_made_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let module = module(dir.path());
    // A garment and a file the module already has.
    let first = put(dir.path(), &format!("a/{C}^jbib_000_u.ydd"), &ydd("first"));
    let first_texture = put(
        dir.path(),
        &format!("a/{C}^jbib_diff_000_a_uni.ytd"),
        &ytd("first texture"),
    );
    let earlier = add_clothes(&module, &[first, first_texture]).unwrap();
    assert_eq!(earlier.garments.len(), 1);
    let before = files(&module);
    let json_before = Wardrobe::read(&module).unwrap().to_json();

    // A second drop: one model whose name is taken by other bytes, and a texture whose name and bytes are the same.
    let second = put(
        dir.path(),
        &format!("b/{C}^jbib_000_u.ydd"),
        &ydd("a different jacket"),
    );
    let same = put(
        dir.path(),
        &format!("b/{C}^jbib_diff_000_a_uni.ytd"),
        &ytd("first texture"),
    );
    let added = add_clothes(&module, &[second, same]).unwrap();

    assert_eq!(added.garments.len(), 1);
    let jackets: Vec<_> = Wardrobe::read(&module)
        .unwrap()
        .garments
        .iter()
        .map(|g| g.model.clone().unwrap())
        .collect();
    assert_eq!(
        jackets,
        [
            format!("models/{C}^jbib_000_u.drawables.src"),
            format!("models/{C}^jbib_000_u-2.drawables.src")
        ],
        "other bytes under a taken name are a source under a free one, and a source never replaces another"
    );
    assert_eq!(Wardrobe::read(&module).unwrap().garments.len(), 2);

    undo(&module, &added).unwrap();

    assert_eq!(
        files(&module),
        before,
        "only the files this drop copied are gone"
    );
    assert_eq!(Wardrobe::read(&module).unwrap().to_json(), json_before);
}
