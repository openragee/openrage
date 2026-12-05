//! `openrage-cli wardrobe dump` writes the clothes dump of a pack, `project set-build` states the words and the clothing
//! options of a build, and `wardrobe build` writes a resource, a pack or a package as those options say and reads it back.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use or_project::{Container, Module, Output, OutputKind, Project};
use or_wardrobe::{Garment, Ped, Slot, Variation, Wardrobe};

mod support;

fn run(group: &str, args: &[&str]) -> ExitCode {
    let mut all = vec![group.to_string()];
    all.extend(args.iter().map(|a| a.to_string()));
    support::scratch_config();
    or_cli::run(&all)
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a scratch path is UTF-8")
}

fn put(folder: &Path, rel: &str, bytes: &[u8]) {
    let to = folder.join(rel);
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::write(to, bytes).unwrap();
}

/// A project in `dir/pack` holding a clothing pack of a jacket with two textures and a hat, with one build.
fn project(dir: &Path) -> PathBuf {
    let folder = dir.join("pack");
    put(
        &folder,
        "models/jacket.ydd",
        &or_source::sample::drawables_of("jacket"),
    );
    put(
        &folder,
        "models/hat.ydd",
        &or_source::sample::drawables_of("hat"),
    );
    for name in ["a", "b", "hat"] {
        put(
            &folder,
            &format!("textures/{name}.ytd"),
            &or_source::sample::textures_of(name),
        );
    }
    let garment = |slot: &str, model: &str, textures: &[&str]| {
        let mut g = Garment::new();
        g.ped = Some(Ped::Male);
        g.slot = Some(slot.parse::<Slot>().unwrap());
        g.position = Some(0);
        g.model = Some(model.to_string());
        g.variations = textures
            .iter()
            .map(|t| Variation {
                texture: Some(t.to_string()),
                ..Variation::default()
            })
            .collect();
        g
    };
    let mut w = Wardrobe::new("demo");
    w.garments.push(garment(
        "jbib",
        "models/jacket.ydd",
        &["textures/a.ytd", "textures/b.ytd"],
    ));
    w.garments
        .push(garment("p_head", "models/hat.ydd", &["textures/hat.ytd"]));
    w.write(&folder).unwrap();
    let container = Container {
        modules: vec![Module::clothing("wardrobe", ".")],
        outputs: vec![Output::of(
            OutputKind::FivemResource,
            "fivem",
            "demo",
            &["wardrobe"],
        )],
    };
    let file = folder.join("demo.openrage-proj");
    Project::create(&file, &container, &[]).unwrap();
    file
}

#[test]
fn a_build_with_options_is_written_as_they_say_and_a_pack_is_built_and_read_back_through_its_archives(
) {
    let dir = tempfile::tempdir().unwrap();
    let file = project(dir.path());
    assert_eq!(
        run(
            "project",
            &[
                "set-build",
                text(&file),
                "fivem",
                "--author",
                "Ann",
                "--clothing",
                "subfolders=off,clothes-dump=both",
            ]
        ),
        ExitCode::SUCCESS
    );
    let out = dir.path().join("out");
    assert_eq!(
        run(
            "wardrobe",
            &[
                "build",
                text(&file),
                "--build",
                "fivem",
                "--out",
                text(&out)
            ]
        ),
        ExitCode::SUCCESS
    );
    let live = out.join("demo");
    assert!(live.join("data/clothes_dump.json").is_file());
    assert!(live.join("data/clothes_dump.lua").is_file());
    let manifest = std::fs::read_to_string(live.join("fxmanifest.lua")).unwrap();
    assert!(manifest.contains("author 'Ann'"), "{manifest}");
    assert!(
        live.join(
            "stream/demo/mp_m_freemode_01_mp_m_demo/mp_m_freemode_01_mp_m_demo^jbib_000_u.ydd"
        )
        .is_file(),
        "no folder for the slot"
    );

    // The same pack as a singleplayer DLC: one file in the folder, checked through its archives.
    assert_eq!(
        run(
            "project",
            &[
                "set-build",
                text(&file),
                "fivem",
                "--kind",
                "dlc",
                "--name",
                "demo_dlc"
            ]
        ),
        ExitCode::SUCCESS
    );
    let out = dir.path().join("out_dlc");
    assert_eq!(
        run(
            "wardrobe",
            &[
                "build",
                text(&file),
                "--build",
                "fivem",
                "--out",
                text(&out)
            ]
        ),
        ExitCode::SUCCESS
    );
    assert!(out.join("demo_dlc/dlc.rpf").is_file());
}
