//! The editor and the command line plan, adopt and start a project's content with one list of kinds,
//! and a project that holds more than one kind goes through the one plan.

use or_content::{kinds, plans_from, recognisers};
use or_project::{Container, Module, ModuleKind, Output};

#[test]
fn the_list_of_kinds_and_the_list_of_recognisers_name_the_same_kinds_in_the_same_order() {
    let by_kind: Vec<ModuleKind> = kinds().iter().map(|k| k.kind()).collect();
    let by_recogniser: Vec<ModuleKind> = recognisers().iter().map(|r| r.kind()).collect();
    assert_eq!(
        by_kind,
        [
            ModuleKind::Clothing,
            ModuleKind::AddonPed,
            ModuleKind::Weapons,
            ModuleKind::Particles,
            ModuleKind::Maps
        ]
    );
    assert_eq!(by_recogniser, by_kind);
}

fn container() -> Container {
    Container {
        modules: vec![
            Module::clothing("c", "modules/c"),
            Module::addon_ped("p", "modules/p"),
        ],
        outputs: vec![Output::fivem_resource("fivem", "both", &["c", "p"])],
    }
}

#[test]
fn a_module_the_build_has_no_kind_for_is_refused_by_name_and_not_dropped() {
    let mut container = container();
    container.modules.push(Module {
        id: "w".into(),
        kind: ModuleKind::Unknown("widgets".into()),
        extra: Default::default(),
    });
    container.outputs[0].take.push("w".into());
    let dir = tempfile::tempdir().unwrap();
    let plans = plans_from(&container, "fivem", dir.path(), &[], &[]).unwrap();
    assert!(
        plans[0]
            .problems
            .iter()
            .any(|p| p.contains("content `w` is of type `widgets`")),
        "{:?}",
        plans[0].problems
    );
}
