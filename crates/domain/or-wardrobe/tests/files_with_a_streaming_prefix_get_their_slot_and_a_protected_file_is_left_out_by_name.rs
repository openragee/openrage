//! A name behind the `dlc^` streaming prefix states its garment as a bare name does, and a file that opens with
//! `FXAP` (a protected asset, no RSC7 resource) is left out by its name with the reason, in a drop and in an import.

mod common;

use common::ydd;
use std::path::{Path, PathBuf};

use or_wardrobe::edit::add_clothes;
use or_wardrobe::Wardrobe;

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

#[test]
fn a_protected_file_in_a_drop_is_named_in_the_left_out_list_with_its_reason() {
    let dir = tempfile::tempdir().unwrap();
    let module = module(dir.path());
    let drop = dir.path().join("downloads").join("my pack");
    put(&drop, &format!("{C}^jbib_001_u.ydd"), &ydd("jacket one"));
    put(&drop, &format!("{C}^jbib_002_u.ydd"), b"FXAP\0\0\0\0sealed");
    put(
        &drop,
        &format!("{C}^jbib_diff_002_a_uni.ytd"),
        b"tex of the sealed one",
    );

    let added = add_clothes(&module, std::slice::from_ref(&drop)).unwrap();

    assert_eq!(added.garments.len(), 1, "the sealed model makes no garment");
    let sealed = added
        .left_out
        .iter()
        .find(|l| l.path.ends_with("jbib_002_u.ydd"))
        .unwrap_or_else(|| panic!("the file is named: {:?}", added.left_out));
    assert!(
        sealed.why.contains("FXAP") && sealed.why.contains("protected"),
        "{sealed:?}"
    );
    assert!(
        added
            .left_out
            .iter()
            .any(|l| l.path.ends_with("jbib_diff_002_a_uni.ytd")),
        "its texture has no model to go with: {:?}",
        added.left_out
    );
    assert!(
        !module
            .join("models")
            .join(format!("{C}^jbib_002_u.ydd"))
            .exists(),
        "the sealed file is not copied"
    );
}
