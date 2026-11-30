//! What stops a build of peds, what a waiver with a reason lets through, what the verifier says of a
//! tampered build, which module owns a ped's name, and how a folder of ped files becomes a module.

mod common;

use common::{ped_module, staged_files, write};
use or_addonped::model::AddonPeds;
use or_project::{Container, Module, Output};

#[test]
fn two_contents_that_name_one_ped_are_refused_and_so_is_one_that_leaves_it_to_the_other() {
    let Some(files) = staged_files() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    ped_module(dir.path(), "my_ped", &files);
    // A second module in another folder with a ped of the same name, spelled in capitals in its model.
    let second = dir.path().join("modules").join("more");
    write(
        &second.join("my_ped.yft"),
        &std::fs::read(&files.model).unwrap(),
    );
    write(
        &second.join("my_ped.ytd"),
        &std::fs::read(&files.textures).unwrap(),
    );
    write(
        &second.join("peds.meta"),
        common::peds_meta(&["MY_PED"]).as_bytes(),
    );
    let mut model = AddonPeds::new();
    model.meta = Some("peds.meta".into());
    let mut ped = or_addonped::Ped::new("MY_PED");
    ped.files = ["my_ped.yft", "my_ped.ytd"]
        .map(|path| or_addonped::PedFile {
            path: path.into(),
            at: None,
        })
        .to_vec();
    model.peds.push(ped);
    model.write(&second).unwrap();

    let both = Container {
        modules: vec![
            Module::addon_ped("peds", "modules/peds"),
            Module::addon_ped("more", "modules/more"),
        ],
        outputs: vec![
            Output::fivem_resource("everything", "ped_pack", &["peds", "more"]),
            Output::fivem_resource("only_the_first", "first_only", &["peds"]),
        ],
    };
    let contributions = or_addonped::contributions(&both, dir.path());
    let together = or_project::plan_with(&both, "everything", dir.path(), &contributions).unwrap();
    assert!(
        together
            .problems
            .iter()
            .any(|p| p.contains("ped model") && p.to_lowercase().contains("my_ped")),
        "one name for the game, whatever case it is spelled in: {:?}",
        together.problems
    );
    let alone = or_project::plan_with(&both, "only_the_first", dir.path(), &contributions).unwrap();
    assert!(
        alone.problems.iter().any(|p| p.contains("ped model")),
        "a clash is a problem of every build, including one that leaves the other module out: {:?}",
        alone.problems
    );
}

#[test]
fn an_empty_module_is_started_with_a_model_that_holds_no_ped_and_keeps_one_that_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let module = Module::addon_ped("peds", "modules/peds");
    or_addonped::adopt::start_module(dir.path(), &module).unwrap();
    let model = AddonPeds::read(&dir.path().join("modules/peds")).unwrap();
    assert!(model.peds.is_empty() && model.meta.is_none());

    let mut changed = model.clone();
    changed.meta = Some("peds.meta".into());
    changed.write(&dir.path().join("modules/peds")).unwrap();
    or_addonped::adopt::start_module(dir.path(), &module).unwrap();
    assert_eq!(
        AddonPeds::read(&dir.path().join("modules/peds"))
            .unwrap()
            .meta
            .as_deref(),
        Some("peds.meta"),
        "starting a module that has a model leaves it"
    );
}
