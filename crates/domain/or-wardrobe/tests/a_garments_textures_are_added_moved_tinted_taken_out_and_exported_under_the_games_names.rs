//! The textures of a garment: one is added from a file, moved to another letter, tinted and taken out, each as an edit
//! Undo takes back, and a garment's files are written out under the names the game gives them, which a drop reads again.

mod common;

use std::path::Path;

use common::{garment, put_bytes, JBIB};
use or_project::Origin;
use or_wardrobe::edit::add_clothes;
use or_wardrobe::{export, inspect, layout, plan, variations, Depth, Ped, Wardrobe};

fn read(folder: &Path, rel: &str) -> Vec<u8> {
    std::fs::read(folder.join(rel)).unwrap()
}

/// A male jacket pinned at 12 with a model, an alternate, a cloth and two textures, the second tinted and flagged.
fn jacket(folder: &Path) -> (Wardrobe, String) {
    put_bytes(folder, "models/jbib.ydd", &common::ydd("model"));
    put_bytes(folder, "models/jbib_1.ydd", &common::ydd("alternate"));
    put_bytes(folder, "cloth/jbib.yld", b"cloth");
    put_bytes(folder, "textures/a.ytd", &common::ytd("texture a"));
    put_bytes(folder, "textures/b.ytd", &common::ytd("texture b"));
    let mut g = garment(
        Ped::Male,
        JBIB,
        Some(12),
        "models/jbib.ydd",
        &["textures/a.ytd", "textures/b.ytd"],
    );
    g.alternates = vec!["models/jbib_1.ydd".into()];
    g.cloth = Some("cloth/jbib.yld".into());
    g.variations[1].tint = Some("bla".into());
    g.variations[1].tex_id = Some(1);
    let id = g.id.clone();
    let mut w = Wardrobe::new("demo");
    w.garments.push(g);
    w.write(folder).unwrap();
    (w, id)
}

/// The file each shipped texture of the plan is copied from, by the name it ships under.
fn shipped(folder: &Path, w: &Wardrobe) -> Vec<(String, String)> {
    let facts = inspect(folder, w, Depth::Stat);
    let mut found: Vec<(String, String)> = plan(w, &facts, "pack", folder)
        .contribution
        .files
        .into_iter()
        .filter(|f| f.path.ends_with(".ytd"))
        .map(|f| match f.origin {
            Origin::Copy { from, .. } => (
                f.path.rsplit('/').next().unwrap().to_string(),
                from.file_name().unwrap().to_string_lossy().into_owned(),
            ),
            other => panic!("{other:?}"),
        })
        .collect();
    found.sort();
    found
}

#[test]
fn moving_a_texture_renames_the_letters_it_passes_and_its_tint_and_flags_go_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    let (mut w, id) = jacket(at);
    assert_eq!(
        shipped(at, &w),
        [
            (
                "mp_m_freemode_01_mp_m_demo^jbib_diff_012_a_uni.ytd".into(),
                "a.ytd".into()
            ),
            (
                "mp_m_freemode_01_mp_m_demo^jbib_diff_012_b_bla.ytd".into(),
                "b.ytd".into()
            ),
        ]
    );

    // A row drawn before the textures moved names the file it was drawn with; another file is refused.
    let refused = variations::move_to(&mut w, &id, 0, Some("textures/b.ytd"), 1)
        .unwrap_err()
        .to_string();
    assert!(refused.contains("not the texture"), "{refused}");
    assert!(variations::move_to(&mut w, &id, 0, Some("textures/a.ytd"), 2).is_err());

    variations::move_to(&mut w, &id, 0, Some("textures/a.ytd"), 1).unwrap();

    let g = &w.garments[0];
    assert_eq!(g.variations[0].texture.as_deref(), Some("textures/b.ytd"));
    assert_eq!(g.variations[0].tint.as_deref(), Some("bla"));
    assert_eq!(g.variations[0].tex_id, Some(1));
    assert_eq!(
        shipped(at, &w),
        [
            (
                "mp_m_freemode_01_mp_m_demo^jbib_diff_012_a_bla.ytd".into(),
                "b.ytd".into()
            ),
            (
                "mp_m_freemode_01_mp_m_demo^jbib_diff_012_b_uni.ytd".into(),
                "a.ytd".into()
            ),
        ],
        "b is lettered a now, with the tint it had"
    );
}

#[test]
fn the_files_of_a_garment_are_written_under_the_names_the_game_gives_them_and_a_drop_reads_them_again(
) {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    let (_, id) = jacket(at);
    let out = tempfile::tempdir().unwrap();

    let done = export::garments(at, std::slice::from_ref(&id), out.path()).unwrap();

    let stem = layout::stem(Ped::Male, "mp_m_demo", false);
    let model = format!("{stem}^jbib_012_u.ydd");
    let mut expected = vec![
        model.clone(),
        format!("{stem}^jbib_012_u_1.ydd"),
        format!("{stem}^jbib_012_u.yld"),
        format!("{stem}^jbib_diff_012_a_uni.ytd"),
        format!("{stem}^jbib_diff_012_b_bla.ytd"),
    ];
    expected.sort();
    let mut written = done.written.clone();
    written.sort();
    assert_eq!(written, expected);
    assert!(done.left_out.is_empty(), "{:?}", done.left_out);
    assert_eq!(read(out.path(), &model), common::ydd("model"));
    assert_eq!(
        read(out.path(), &format!("{stem}^jbib_diff_012_b_bla.ytd")),
        common::ytd("texture b")
    );

    // Again into the same folder: the same bytes are there already, which is no refusal. Other bytes are never overwritten.
    assert!(export::garments(at, std::slice::from_ref(&id), out.path())
        .unwrap()
        .left_out
        .is_empty());
    std::fs::write(out.path().join(&model), b"someone else's").unwrap();
    let again = export::garments(at, std::slice::from_ref(&id), out.path()).unwrap();
    assert_eq!(again.left_out.len(), 1);
    assert!(again.left_out[0].why.contains("not overwritten"));
    assert_eq!(read(out.path(), &model), b"someone else's");
    std::fs::write(out.path().join(&model), common::ydd("model")).unwrap();

    // The folder dropped on another pack makes the garment again: its place, its alternate, its cloth, its textures and its tint.
    let other = tempfile::tempdir().unwrap();
    Wardrobe::new("other").write(other.path()).unwrap();
    let added = add_clothes(other.path(), &[out.path().to_path_buf()]).unwrap();
    assert_eq!(added.garments.len(), 1, "{:?}", added.left_out);
    let w = Wardrobe::read(other.path()).unwrap();
    let again = &w.garments[0];
    assert_eq!(
        (
            again.ped,
            again.slot,
            again.alternates.len(),
            again.cloth.is_some()
        ),
        (Some(Ped::Male), Some(JBIB), 1, true)
    );
    assert_eq!(again.variations.len(), 2);
    assert_eq!(again.variations[1].tint.as_deref(), Some("bla"));
}
