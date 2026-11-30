//! A ped's files may replace the game's own instead of adding a collection: a collection of a DLC, or the ped's base
//! drawables. The build writes the files under the game's names and none of the metadata that states them, and it
//! says which collection it replaces and that nobody has seen the game load the result.

mod common;

use std::path::Path;

use common::{garment, put_bytes, ydd, ytd, JBIB, LOWR};
use or_wardrobe::{inspect, plan, Depth, Ped, Planned, Replace, Wardrobe};

/// The male ped replaces the heist DLC's jackets and the female ped the base game's trousers.
fn pack(folder: &Path) -> Wardrobe {
    put_bytes(folder, "textures/t.ytd", &ytd("t"));
    put_bytes(folder, "models/jacket.ydd", &ydd("jacket"));
    put_bytes(folder, "models/legs.ydd", &ydd("legs"));
    let mut w = Wardrobe::new("demo");
    w.rules.replace.insert(
        Ped::Male,
        Replace {
            dlc: Some("mp_m_heist".into()),
        },
    );
    w.rules.replace.insert(Ped::Female, Replace::default());
    let mut jacket = garment(
        Ped::Male,
        JBIB,
        Some(5),
        "models/jacket.ydd",
        &["textures/t.ytd"],
    );
    jacket.label = Some("jacket".into());
    let mut legs = garment(
        Ped::Female,
        LOWR,
        Some(3),
        "models/legs.ydd",
        &["textures/t.ytd"],
    );
    legs.label = Some("legs".into());
    w.garments = vec![jacket, legs];
    w.write(folder).unwrap();
    w
}

fn planned(folder: &Path, w: &Wardrobe) -> Planned {
    plan(w, &inspect(folder, w, Depth::Open), "pack", folder)
}

fn paths(p: &Planned) -> Vec<String> {
    p.contribution
        .files
        .iter()
        .map(|f| f.path.clone())
        .collect()
}

#[test]
fn the_files_carry_the_names_of_the_collection_they_replace_or_of_the_ped_alone() {
    let dir = tempfile::tempdir().unwrap();
    let w = pack(dir.path());
    let files = paths(&planned(dir.path(), &w));
    assert!(
        files.contains(&"stream/demo/mp_m_freemode_01_mp_m_heist/jbib/mp_m_freemode_01_mp_m_heist^jbib_005_u.ydd".to_string()),
        "{files:?}"
    );
    assert!(files.contains(&"stream/demo/mp_m_freemode_01_mp_m_heist/jbib/mp_m_freemode_01_mp_m_heist^jbib_diff_005_a_uni.ytd".to_string()));
    assert!(
        files.contains(
            &"stream/demo/mp_f_freemode_01/lowr/mp_f_freemode_01^lowr_003_u.ydd".to_string()
        ),
        "the base game's drawables carry no collection: {files:?}"
    );
}

#[test]
fn a_replacement_writes_no_metadata_and_claims_no_collection() {
    let dir = tempfile::tempdir().unwrap();
    let w = pack(dir.path());
    let p = planned(dir.path(), &w);
    let files = paths(&p);
    assert!(
        files
            .iter()
            .all(|f| !f.ends_with(".ymt") && !f.ends_with(".meta")),
        "the game's own metadata states these drawables: {files:?}"
    );
    assert!(
        p.contribution.claims.is_empty(),
        "{:?}",
        p.contribution.claims
    );
    assert!(p.contribution.manifest.is_empty());
    assert!(p.documents.variations.is_empty() && p.documents.shops.is_empty());
    assert!(
        p.contribution.problems.is_empty(),
        "{:?}",
        p.contribution.problems
    );
}
