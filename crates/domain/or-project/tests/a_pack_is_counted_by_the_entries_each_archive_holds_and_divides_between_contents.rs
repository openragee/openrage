//! An archive of the game holds at most 65,535 entries: the plan of a singleplayer DLC counts what
//! each archive of the pack would hold, refuses a pack over that, and a build that divides cuts it
//! between contents.

use std::path::Path;

use or_project::{
    plan_with, plans_with, Container, Contribution, Module, Origin, Output, OutputKind, Plan,
    PlannedFile,
};

const FOLDER: &str = "/projects/pack";
const MOST: u64 = 65_535;

/// A content that puts `count` files into the archive `archive` of the pack.
fn content(id: &str, archive: &str, count: usize) -> Contribution {
    let mut contribution = Contribution::of(id);
    contribution.files = (0..count)
        .map(|n| PlannedFile {
            path: format!("{archive}/{id}_{n}.ydd"),
            origin: Origin::Generated(Vec::new()),
        })
        .collect();
    contribution
}

fn project(split: bool) -> Container {
    let mut output = Output::of(
        OutputKind::SingleplayerDlc,
        "dlc",
        "pack",
        &["first", "second"],
    );
    output.split = split;
    Container {
        modules: vec![Module::files("first"), Module::files("second")],
        outputs: vec![output],
    }
}

fn entries(plan: &Plan) -> u64 {
    plan.budgets
        .iter()
        .find(|b| b.name == "archive_entries")
        .map_or(0, |b| b.used)
}

#[test]
fn seventy_thousand_entries_in_one_archive_are_refused_with_the_sentence_that_says_why() {
    let made = [
        content("first", "x64/models/cdimages/a.rpf/stem", 35_000),
        content("second", "x64/models/cdimages/a.rpf/stem", 35_000),
    ];
    let plan = plan_with(&project(false), "dlc", Path::new(FOLDER), &made).unwrap();
    assert!(!plan.is_buildable());
    assert!(
        plan.problems
            .iter()
            .any(|p| p.contains("archive_entries") || (p.contains("70002") && p.contains("65535"))),
        "{:?}",
        plan.problems
    );
}

#[test]
fn seventy_thousand_entries_divide_into_two_packs_at_the_boundary_between_contents() {
    let made = [
        content("first", "x64/models/cdimages/a.rpf/stem", 35_000),
        content("second", "x64/models/cdimages/a.rpf/stem", 35_000),
    ];
    let plans = plans_with(&project(true), "dlc", Path::new(FOLDER), &made).unwrap();
    assert_eq!(plans.len(), 2, "one pack per content");
    assert_eq!(plans[0].resource, "pack_1");
    assert_eq!(plans[1].resource, "pack_2");
    for plan in &plans {
        assert!(plan.is_buildable(), "{:?}", plan.problems);
        assert!(entries(plan) <= MOST, "{}", entries(plan));
    }
}
