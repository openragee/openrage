//! Fix all safe holds to the project's own rules: a texture that a waiver sets aside, or a rule the project switched off, is kept as it
//! is by the Textures step, and the step says which rule kept it. The rest of what the step does is as it was.

mod common;

use std::path::PathBuf;

use common::{garment, ytd_of, JBIB};
use or_io::codec::texture::GrcTextureFormat;
use or_source::game_import::{decompile, Facts as GameFacts};
use or_source::sample;
use or_wardrobe::edit::{Revision, Watch};
use or_wardrobe::fix::{all_safe, Report, Step, StepReport};
use or_wardrobe::{Ped, Waiver, Wardrobe};

type Texture = (&'static str, GrcTextureFormat, u32, u32, u32);

const ODD: Texture = ("odd", GrcTextureFormat::DXT1, 100, 60, 1);

struct Pack {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

/// A pack of one jacket for each texture, each jacket pinned at a place of its own and naming a textures source made of its texture;
/// `tune` changes the pack's description before it is written.
fn a_pack(textures: &[Texture], tune: impl FnOnce(&mut Wardrobe)) -> Pack {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clothing");
    std::fs::create_dir_all(path.join("models")).unwrap();
    decompile(
        &sample::drawable_dictionary("jbib_000_u", 6, 0.0),
        "jbib_000_u.ydd",
        &path.join("models"),
        &GameFacts::default(),
    )
    .unwrap();
    std::fs::create_dir_all(path.join("textures")).unwrap();
    let mut w = Wardrobe::new("demo");
    for (n, texture) in textures.iter().enumerate() {
        decompile(
            &ytd_of(&[*texture]),
            &format!("{}.ytd", texture.0),
            &path.join("textures"),
            &GameFacts::default(),
        )
        .unwrap();
        w.garments.push(garment(
            Ped::Male,
            JBIB,
            Some(n as u32),
            "models/jbib_000_u.drawables.src",
            &[&format!("textures/{}.textures.src", texture.0)],
        ));
    }
    tune(&mut w);
    w.write(&path).unwrap();
    Pack { _dir: dir, path }
}

fn waive(w: &mut Wardrobe, code: &str, garment: Option<usize>, reason: &str) {
    let garment = garment.map(|n| w.garments[n].id.clone());
    w.waivers.push(Waiver {
        code: code.into(),
        garment,
        reason: reason.into(),
    });
}

fn fix(pack: &Pack) -> (Report, Option<Revision>) {
    all_safe(&pack.path, &Watch::default()).expect("the pipeline runs")
}

fn textures_of(report: &Report) -> &StepReport {
    report
        .steps
        .iter()
        .find(|s| s.step == Step::Textures)
        .unwrap()
}

#[test]
fn a_waived_rule_keeps_what_it_names_and_the_others_still_apply() {
    // The power of two is waived: the mips are added and the size is kept.
    let pack = a_pack(&[ODD], |w| {
        waive(
            w,
            "texture-not-power-of-two",
            None,
            "an atlas that stays 100 by 60",
        );
    });
    let (report, _) = fix(&pack);
    let said = textures_of(&report).changed.join("\n");
    assert!(said.contains("becomes 100 by 60"), "{said}");
    assert!(!said.contains("128 by 64"), "{said}");

    // The mips are waived: the size goes to a power of two and the single mip is kept.
    let pack = a_pack(&[ODD], |w| {
        waive(w, "texture-mips", None, "a flat decal");
    });
    let (report, _) = fix(&pack);
    let said = textures_of(&report).changed.join("\n");
    assert!(said.contains("becomes 128 by 64 DXT1 with 1 mip"), "{said}");
}
