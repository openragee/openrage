//! A server's own shop metadata: its ids kept exactly as written, resolved to the garments and
//! textures they state, listed where they do not, written back unchanged by a build, and read again
//! by a second import to the same ids.
//!
//! The pack is laid out by hand with dummy bytes (`common::demo`): the shop is read from names and
//! the metadata, and nothing here opens a model. The owner's own server pack is held to the same
//! in `a_server_pack_with_its_own_shop_metadata_is_imported_and_written_back`.

mod common;

use std::path::Path;

use common::demo::{self, F};
use common::project;
use or_project::Origin;
use or_wardrobe::import::{import, Options};
use or_wardrobe::{inspect, plan, plans, verify, Depth, Ped, Wardrobe};

const FEMALE_META: &str = "data/mp_f_freemode_01_mp_f_demo.meta";

/// Write the files of a plan into `dest`, as a build would, with no reader asked.
fn write_plan(plan: &or_project::Plan, dest: &Path) {
    for file in &plan.files {
        let to = dest.join(&file.path);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        match &file.origin {
            Origin::Copy { from, .. } | Origin::Retarget { from, .. } => {
                std::fs::copy(from, &to).unwrap();
            }
            Origin::Generated(bytes) => std::fs::write(&to, bytes).unwrap(),
            Origin::Document(text) => std::fs::write(&to, text).unwrap(),
            Origin::Cook { .. } => panic!("a clothing pack cooks no source: {}", file.path),
        }
    }
}

/// A server resource whose female shop file and manifest are there and whose female garments are not.
#[test]
fn entries_kept_for_a_ped_that_has_no_garment_are_still_written_registered_and_verified() {
    let dir = tempfile::tempdir().unwrap();
    demo::resource(dir.path());
    std::fs::remove_dir_all(dir.path().join(format!("stream/demo/{F}"))).unwrap();
    let first = import(dir.path(), &Options::default()).expect("the partial resource imports");
    assert!(first
        .wardrobe
        .garments
        .iter()
        .all(|g| g.ped != Some(Ped::Female)));
    let kept = |w: &Wardrobe| {
        w.shop
            .unplaced
            .iter()
            .filter(|s| s.ped == Ped::Female)
            .map(|s| s.entry.id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(kept(&first.wardrobe), ["demo_dup"]);

    // The plan writes the file of a ped whose only entries are the ones kept, and registers it.
    let planned = plan(
        &first.wardrobe,
        &inspect(dir.path(), &first.wardrobe, Depth::Stat),
        "wardrobe",
        dir.path(),
    );
    assert!(
        planned.documents.shops.contains_key(&Ped::Female),
        "no shop file is planned for the female ped"
    );
    assert!(
        !planned.documents.variations.contains_key(&Ped::Female),
        "a ped with no garment has no variation metadata"
    );
    let source = project(dir.path(), &first.wardrobe, "demo_pack");
    let built = plans(&source, "fivem").unwrap().remove(0);
    assert!(built.problems.is_empty(), "{:?}", built.problems);
    let out = tempfile::tempdir().unwrap();
    write_plan(&built, out.path());
    let female = std::fs::read_to_string(out.path().join(FEMALE_META))
        .expect("the female shop file is in the build");
    assert!(
        female.contains("<uniqueNameHash>demo_dup</uniqueNameHash>"),
        "{female}"
    );
    let manifest = std::fs::read_to_string(out.path().join("fxmanifest.lua")).unwrap();
    assert!(manifest.contains(&format!(
        "data_file 'SHOP_PED_APPAREL_META_FILE' '{FEMALE_META}'"
    )));

    // The verifier holds that file to the ids the plan wrote, as it holds the male one.
    let shop_check = |v: &verify::Verification| {
        v.checks
            .iter()
            .find(|c| c.name == format!("{} shop metadata", Ped::Female))
            .cloned()
            .expect("a check of the female shop metadata")
    };
    let clean = verify::verify(&first.wardrobe, &planned, out.path());
    assert!(shop_check(&clean).passed, "{}", shop_check(&clean).detail);
    let file = out.path().join(FEMALE_META);
    std::fs::write(&file, female.replace("demo_dup", "demo_dupe")).unwrap();
    let tampered = verify::verify(&first.wardrobe, &planned, out.path());
    assert!(!shop_check(&tampered).passed);

    // Importing the build keeps the same entry.
    std::fs::write(&file, &female).unwrap();
    let second = import(out.path(), &Options::default()).expect("the build imports");
    assert_eq!(kept(&second.wardrobe), ["demo_dup"]);
}
