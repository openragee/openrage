//! Importing the resource a build made gives a pack that plans the same resource again: the same
//! files at the same names, and metadata that is the same bytes.

mod common;

use common::{put, staged};
use or_wardrobe::import::{import, Options};
use or_wardrobe::Wardrobe;

const WHAT: &str = "an_import_is_the_inverse_of_a_build";

#[test]
fn an_import_never_replaces_a_wardrobe_and_a_folder_with_no_pack_has_nothing_to_import() {
    let dir = tempfile::tempdir().unwrap();
    assert!(import(dir.path(), &Options::default()).is_err());
    let Some(ydds) = staged("ydd", 1, WHAT) else {
        return;
    };
    put(
        dir.path(),
        "mp_f_freemode_01_mp_f_x^hair_000_u.ydd",
        &ydds[0],
    );
    let imported = import(dir.path(), &Options::default()).unwrap();
    or_wardrobe::import::write(dir.path(), &imported).expect("the first write");
    assert!(matches!(
        or_wardrobe::import::write(dir.path(), &imported),
        Err(or_wardrobe::import::Error::Exists(_))
    ));
    assert_eq!(Wardrobe::read(dir.path()).unwrap(), imported.wardrobe);
}

#[test]
fn a_file_of_a_pack_that_nothing_here_builds_is_left_out_with_the_reason_and_not_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let c = "mp_m_freemode_01_mp_m_x";
    let write = |rel: &str, bytes: &[u8]| {
        let at = dir.path().join(rel);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, bytes).unwrap();
    };
    write(&format!("stream/{c}^jbib_000_u.ydd"), b"model");
    write(&format!("stream/{c}^jbib_diff_000_a_uni.ytd"), b"texture");
    // A fragment, metadata that is neither variation metadata nor creature metadata, and a cloth with no model at its place.
    write("stream/frag/body.YFT", b"fragment");
    write("stream/other.ymt", b"not metadata");
    write(&format!("stream/{c}^lowr_000_u.yld"), b"cloth");
    // What a resource holds besides its streamed files is no file of a pack.
    write("fxmanifest.lua", b"fx_version 'cerulean'");
    write("data/readme.txt", b"hello");
    // The cloth of the garment is not left out: it travels with the model it is named after.
    write(&format!("stream/{c}^jbib_000_u.yld"), b"cloth");

    let imported = import(dir.path(), &Options::default()).expect("one garment imports");
    assert_eq!(
        (imported.report.models, imported.report.textures),
        (1, 1),
        "the cloth is not taken for a model"
    );
    assert_eq!(imported.report.cloth, 1);
    let left: std::collections::BTreeMap<&str, &str> = imported
        .report
        .left_out
        .iter()
        .map(|l| (l.path.as_str(), l.why.as_str()))
        .collect();
    assert_eq!(
        left.keys().copied().collect::<Vec<_>>(),
        [
            "stream/frag/body.YFT",
            format!("stream/{c}^lowr_000_u.yld").as_str(),
            "stream/other.ymt"
        ],
        "{left:?}"
    );
    assert!(left[format!("stream/{c}^lowr_000_u.yld").as_str()].contains("no model"));
    assert!(left["stream/frag/body.YFT"].contains(".yft"));
    assert!(left["stream/other.ymt"].contains("neither"));
}
