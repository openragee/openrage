//! A headless build over staged files: a pack of real drawables and textures planned into the
//! structure the staged packs have, built, read back, and the same twice.
//!
//! ⚠ The structure below is written out, not computed from the layout functions: it is what the
//! staged resource has (`stream/<pack>/<ped>_<collection>/<slot>/<ped>_<collection>^<slot>_<number>_<skin>.ydd`
//! and the rest), so the planner is held to the packs that exist and not to itself.

mod common;

use common::{garment, project, put, snapshot, staged, FEET, JBIB, LOWR, P_HEAD};
use or_project::build;
use or_wardrobe::{plans, verify::verify, Depth, Expression, Garment, Ped, Skin, Wardrobe};

/// The pack, its files laid out in `dir`, and the staged files it was made of.
fn laid_out(dir: &std::path::Path) -> Option<Wardrobe> {
    let ydds = staged("ydd", 5, "a_pack_of_staged_files_builds_and_reads_back")?;
    let ytds = staged("ytd", 6, "a_pack_of_staged_files_builds_and_reads_back")?;
    for (i, f) in ydds.iter().enumerate() {
        put(dir, &format!("models/m{i}.ydd"), f);
    }
    for (i, f) in ytds.iter().enumerate() {
        put(dir, &format!("textures/t{i}.ytd"), f);
    }
    let mut w = Wardrobe::new("police");
    let mut late = garment(
        Ped::Male,
        JBIB,
        Some(3),
        "models/m0.ydd",
        &["textures/t0.ytd", "textures/t1.ytd"],
    );
    late.label = Some("late".into());
    let mut early = garment(Ped::Male, JBIB, None, "models/m1.ydd", &["textures/t2.ytd"]);
    early.alternates = vec!["models/m3.ydd".into()];
    let mut trousers = garment(
        Ped::Male,
        LOWR,
        None,
        "models/m2.ydd",
        &["textures/t3.ytd", "textures/t4.ytd", "textures/t5.ytd"],
    );
    trousers.skin = Skin::Race;
    let hat = garment(
        Ped::Male,
        P_HEAD,
        None,
        "models/m3.ydd",
        &["textures/t0.ytd", "textures/t1.ytd"],
    );
    let mut shoes = garment(
        Ped::Female,
        FEET,
        Some(1),
        "models/m4.ydd",
        &["textures/t2.ytd"],
    );
    shoes.expressions.push(Expression {
        index: 4,
        tracks: vec![33],
        ids: vec![28462],
        types: vec![2],
        components: vec![1],
    });
    let mut held = Garment::new();
    held.ped = Some(Ped::Male);
    held.slot = Some(JBIB);
    held.position = Some(1);
    held.variations = vec![Default::default(), Default::default()];
    w.garments = vec![late, early, trousers, hat, shoes, held];
    Some(w)
}

#[test]
fn the_pack_builds_reads_back_and_builds_the_same_twice() {
    let dir = tempfile::tempdir().unwrap();
    let Some(w) = laid_out(dir.path()) else {
        return;
    };
    let project = project(dir.path(), &w, "police_pack");
    let plan = plans(&project, "fivem").unwrap().remove(0);
    let out = or_project::build_root(&project.path);

    let built = build(&plan, &out, &or_project::BuildOptions::default()).expect("the pack builds");
    // Every file reloaded through a reader: the drawables, the textures and the metadata.
    let reloaded: Vec<&str> = built
        .verification
        .reloaded
        .iter()
        .map(|r| r.path.as_str())
        .collect();
    assert!(
        reloaded.iter().any(|p| p.ends_with(".ydd"))
            && reloaded.iter().any(|p| p.ends_with(".ytd"))
    );
    assert!(
        reloaded.iter().filter(|p| p.ends_with(".ymt")).count() == 3,
        "{reloaded:?}"
    );

    let planned = or_wardrobe::planned(
        &project.folder(),
        project.container.module("wardrobe").unwrap(),
        Depth::Digest,
    )
    .unwrap();
    let found = verify(&w, &planned, &built.folder);
    assert!(found.is_clean(), "{:?}", found.problems());
    assert_eq!(
        found.checks.len(),
        6,
        "two variation files, two shop files, one creature file, and what the garments do"
    );

    let first = snapshot(&built.folder);
    let again = build(
        &plans(&project, "fivem").unwrap().remove(0),
        &out,
        &or_project::BuildOptions::default(),
    )
    .expect("it builds again");
    assert_eq!(
        snapshot(&again.folder),
        first,
        "two builds of one pack are byte-identical"
    );
}
