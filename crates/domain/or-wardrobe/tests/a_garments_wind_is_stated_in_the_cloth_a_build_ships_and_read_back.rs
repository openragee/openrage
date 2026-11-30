//! The wind scale of a garment's cloth is an edit of the pack with Undo, the build states it in every cloth of the
//! linked `.yld` and ships that file in place of the one linked, the linked file is never touched, and the verifier
//! reads the shipped cloth back and says when it does not hold the scale.
//!
//! The cloth here is authored with `or-io` and needs no game file.

mod common;

use std::path::Path;

use common::{ydd, ytd};
use or_io::decl::File;
use or_io::gta5::cloth_dict::*;
use or_io::gta5::shared::{PgDictionary, Vec3V};
use or_project::Origin;
use or_wardrobe::edit::{self, add_clothes, Edit};
use or_wardrobe::{inspect, plan, verify, wind, Depth, Wardrobe};

const M: &str = "mp_m_freemode_01_mp_m_x";

/// A cloth dictionary of one cloth whose controller states `scale` as its wind.
fn a_yld(scale: f32) -> Vec<u8> {
    let level = PhVerletCloth {
        cloth_data: PhClothData {
            vertex_positions: vec![Vec3V::default(); 3],
            ..Default::default()
        },
        edge_data: vec![PhEdgeData {
            vert_indices: [0, 1],
            edge_length2: 1.0,
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut controller = CharacterClothController {
        bone_index_map: vec![7, 8],
        bone_id_map: vec![0x1234, 0x5678],
        wind_scale: scale,
        ..Default::default()
    };
    controller.base.name[..5].copy_from_slice(b"skirt");
    controller.base.cloth_0 = Some(Box::new(level));
    let cloth = CharacterCloth {
        cloth_controller: Some(Box::new(controller)),
        ..Default::default()
    };
    PgDictionary {
        codes: vec![0x1234_5678],
        entries: vec![Some(Box::new(cloth))],
        ..Default::default()
    }
    .to_bytes()
    .expect("a cloth dictionary saves")
}

fn put(dir: &Path, rel: &str, bytes: &[u8]) -> std::path::PathBuf {
    let to = dir.join(rel);
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::write(&to, bytes).unwrap();
    to
}

/// A pack of one jacket in `dir/clothing` with the cloth `a_yld(1.0)` linked, and its id.
fn a_jacket_with_cloth(dir: &Path) -> (std::path::PathBuf, String) {
    let module = dir.join("clothing");
    edit::create(&module, "demo").unwrap();
    let drop = dir.join("drop");
    put(&drop, &format!("{M}^jbib_000_u.ydd"), &ydd("jacket"));
    put(&drop, &format!("{M}^jbib_diff_000_a_uni.ytd"), &ytd("tex"));
    let added = add_clothes(&module, std::slice::from_ref(&drop)).expect("the drop");
    let yld = put(&dir.join("elsewhere"), "jacket.yld", &a_yld(1.0));
    edit::link_cloth(&module, &added.garments[0], &yld).expect("the cloth is linked");
    (module, added.garments[0].clone())
}

#[test]
fn the_verifier_reads_the_shipped_cloth_back_and_names_a_build_that_does_not_hold_the_scale() {
    let dir = tempfile::tempdir().unwrap();
    let (module, id) = a_jacket_with_cloth(dir.path());
    edit::update(&module, |w| edit::apply(w, &id, Edit::Wind(Some(3.0)))).unwrap();
    let w = Wardrobe::read(&module).unwrap();
    let planned = plan(&w, &inspect(&module, &w, Depth::Stat), "wardrobe", &module);

    // The files of a build, as the plan says it writes them: the generated ones are the bytes, the copies are the files.
    let built = dir.path().join("built");
    for file in &planned.contribution.files {
        let bytes = match &file.origin {
            Origin::Generated(bytes) => bytes.clone(),
            Origin::Document(text) => text.clone().into_bytes(),
            Origin::Copy { from, .. } => std::fs::read(from).unwrap(),
            // The models and textures are sources the build cooks; the cloth check reads neither.
            Origin::Cook { .. } | Origin::Retarget { .. } => continue,
        };
        put(&built, &file.path, &bytes);
    }
    let cloth = planned
        .contribution
        .files
        .iter()
        .find(|f| f.path.ends_with(".yld"))
        .unwrap()
        .path
        .clone();

    let found = verify::verify(&w, &planned, &built);
    let check = found
        .checks
        .iter()
        .find(|c| c.name == "cloth")
        .expect("the cloth is checked");
    assert!(check.passed, "{}", check.detail);
    assert!(
        check
            .detail
            .contains("1 of them state in the build the wind scale their pack says"),
        "{}",
        check.detail
    );

    // A build that shipped the cloth as it was linked does not state the scale.
    put(&built, &cloth, &a_yld(1.0));
    let found = verify::verify(&w, &planned, &built);
    let problems = found.problems();
    assert!(
        problems.iter().any(|p| p.starts_with("cloth: ")
            && p.contains("states the wind scale [1.0]")
            && p.contains("the pack says 3")),
        "{problems:?}"
    );
}

#[test]
fn the_wind_of_every_shipped_cloth_is_read_and_stated_again() {
    use or_test_support::{Corpus, TARGET_GEN8};
    let Some(files) = Corpus::new(env!("CARGO_MANIFEST_DIR"), "yld")
        .target(TARGET_GEN8)
        .find_or_skip("the_wind_of_every_shipped_cloth_is_read_and_stated_again")
    else {
        return;
    };
    let (mut least, mut most, mut read) = (f32::MAX, f32::MIN, 0usize);
    for file in &files {
        let bytes = std::fs::read(file).unwrap();
        let winds = wind::stated(&bytes).unwrap_or_else(|why| panic!("{}: {why}", file.display()));
        for scale in &winds {
            least = least.min(*scale);
            most = most.max(*scale);
        }
        read += winds.len();
        // Stating the scale a cloth has leaves a cloth that reads back with the same scale.
        if let Some(first) = winds.first() {
            let again = wind::with_scale(&bytes, *first)
                .unwrap_or_else(|why| panic!("{}: {why}", file.display()));
            assert_eq!(wind::stated(&again).unwrap(), vec![*first; winds.len()]);
        }
    }
    eprintln!(
        "{} cloth files, {read} controllers, wind scale from {least} to {most}",
        files.len()
    );
    assert!(read > 0, "no controller was read");
    assert!(
        most <= wind::SHIPPED_MOST && least >= 0.0,
        "the shipped cloths state wind scales from {least} to {most}"
    );
    assert!(
        wind::LARGEST > most,
        "a person may state more than any shipped cloth does"
    );
}
