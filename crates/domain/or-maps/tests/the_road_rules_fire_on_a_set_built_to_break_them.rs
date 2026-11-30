//! Each rule of a set of path regions fires on a set built to break it and on no other rule's set, a clean set is clean, and a rule
//! that was not decided is said.
//!
//! ⚠ The regions are built by hand, so the clean checkout runs this.

#[path = "common/roads.rs"]
mod roads;

use std::collections::BTreeSet;
use std::path::Path;

use or_maps::roads::read;
use or_maps::roads::rules::{check, most_links, Ground, Report, Severity, RULES, UNDECIDED};
use roads::{extract, node, region, Node};
use serde_json::Value;

/// Two nodes linked both ways: a set no rule fires on.
fn pair() -> Vec<Node> {
    vec![
        node([0, 0, 0], &[(7, 1, 0x11)]),
        node([100, 0, 0], &[(7, 0, 0x21)]),
    ]
}

fn seven(folder: &Path, nodes: &[Node]) {
    extract(folder, "nodes7", &region(7, nodes.len(), nodes, &[]));
}

fn edit_document(folder: &Path, name: &str, edit: impl FnOnce(&mut Value)) {
    let document = folder.join(name).join("paths.json");
    let mut stated: Value = serde_json::from_slice(&std::fs::read(&document).unwrap()).unwrap();
    edit(&mut stated);
    std::fs::write(&document, serde_json::to_string_pretty(&stated).unwrap()).unwrap();
}

/// The ground at height zero everywhere, with five units of slack.
fn flat(_: i16, _: i16) -> Option<i16> {
    Some(0)
}

fn report(folder: &Path, with_ground: bool) -> Report {
    let set = read(folder).unwrap();
    let ground = Ground {
        height: &flat,
        slack: 5,
    };
    check(&set, with_ground.then_some(&ground))
}

/// A set built to break one rule: what to build in the folder, and whether the rules are given the ground.
type Broken = (&'static str, fn(&Path), bool);

/// ⚠ A rule with no set here, that is not one of [`UNDECIDED`], fails `each_rule_fires_on_a_set_built_to_break_it_and_on_no_other`.
const BROKEN: &[Broken] = &[
    (
        "region-unreadable",
        |folder| {
            seven(folder, &pair());
            extract(folder, "nodes8", &region(8, 2, &shifted(8), &[]));
            std::fs::write(
                folder.join("nodes8.paths.src/paths.json"),
                "{ \"nodes\": 3 }",
            )
            .unwrap();
        },
        false,
    ),
    (
        "region-twice",
        |folder| {
            seven(folder, &pair());
            extract(folder, "nodes7_again", &region(7, 2, &pair(), &[]));
        },
        false,
    ),
    (
        "links-uncountable",
        |folder| {
            seven(folder, &pair());
            // A count a region cannot state, so the document is typed.
            edit_document(folder, "nodes7.paths.src", |doc| {
                let links = doc["nodes"][0]["links"].as_array_mut().unwrap();
                let link = links[0].clone();
                links.resize(most_links() + 1, link);
            });
        },
        false,
    ),
    (
        "link-node-missing",
        |folder| {
            let mut nodes = pair();
            nodes[0].links.push((8, 5, 0x12));
            seven(folder, &nodes);
            extract(folder, "nodes8", &region(8, 2, &shifted(8), &[]));
        },
        false,
    ),
    (
        "link-region-absent",
        |folder| {
            let mut nodes = pair();
            nodes[0].links.push((9, 0, 0x12));
            seven(folder, &nodes);
        },
        false,
    ),
    (
        "link-one-way",
        |folder| {
            // A ring: every node is reached and no link is returned.
            seven(
                folder,
                &[
                    node([0, 0, 0], &[(7, 1, 1)]),
                    node([100, 0, 0], &[(7, 2, 2)]),
                    node([200, 0, 0], &[(7, 0, 3)]),
                ],
            );
        },
        false,
    ),
    (
        "link-road-to-footpath",
        |folder| {
            // The pair, its second node the one pedestrian node of the region.
            extract(folder, "nodes7", &region(7, 1, &pair(), &[]));
        },
        false,
    ),
    (
        "node-unreached",
        |folder| {
            let mut nodes = pair();
            nodes.push(node([200, 0, 0], &[]));
            seven(folder, &nodes);
        },
        false,
    ),
    (
        "nodes-coincide",
        |folder| {
            let mut nodes = pair();
            nodes[1].coors = nodes[0].coors;
            seven(folder, &nodes);
        },
        false,
    ),
    (
        "node-in-air",
        |folder| {
            let mut nodes = pair();
            nodes[1].coors[2] = 6;
            seven(folder, &nodes);
        },
        true,
    ),
    (
        "node-buried",
        |folder| {
            let mut nodes = pair();
            nodes[1].coors[2] = -6;
            seven(folder, &nodes);
        },
        true,
    ),
];

/// The clean pair as the nodes of `region`, away from region 7's.
fn shifted(region: u16) -> Vec<Node> {
    vec![
        node([1000, 0, 0], &[(region, 1, 0x11)]),
        node([1100, 0, 0], &[(region, 0, 0x21)]),
    ]
}

fn codes(report: &Report) -> BTreeSet<&'static str> {
    report.findings.iter().map(|f| f.code).collect()
}

#[test]
fn each_rule_fires_on_a_set_built_to_break_it_and_on_no_other() {
    let mut covered = BTreeSet::new();
    for (code, build, with_ground) in BROKEN {
        let scratch = tempfile::tempdir().unwrap();
        build(scratch.path());
        let found = report(scratch.path(), *with_ground);
        assert_eq!(
            codes(&found),
            BTreeSet::from([*code]),
            "the set built to break {code}: {:#?}",
            found.findings
        );
        let rule = RULES.iter().find(|r| r.code == *code).expect("a rule");
        assert!(
            found.findings.iter().all(|f| f.severity == rule.severity),
            "{code}"
        );
        assert_eq!(found.blocks(), rule.severity == Severity::Error, "{code}");
        covered.insert(*code);
    }
    let undecided: BTreeSet<&str> = UNDECIDED.iter().map(|(code, _)| *code).collect();
    let rules: BTreeSet<&str> = RULES.iter().map(|r| r.code).collect();
    assert_eq!(rules.len(), RULES.len(), "a code names one rule");
    assert!(covered.is_disjoint(&undecided));
    assert_eq!(
        covered.union(&undecided).copied().collect::<BTreeSet<_>>(),
        rules,
        "every rule has a set built to break it, or is one this build cannot decide"
    );
}

#[test]
fn each_rule_is_listed_with_the_severity_its_brief_gives_it() {
    use Severity::{Error, Info, Warning};
    let stated: Vec<(&str, Severity)> = RULES.iter().map(|r| (r.code, r.severity)).collect();
    // A link into a region the set does not hold is a note, and a link past the nodes of a region it holds a warning.
    assert_eq!(
        stated,
        [
            ("region-unreadable", Error),
            ("region-twice", Error),
            ("links-uncountable", Error),
            ("link-node-missing", Warning),
            ("link-region-absent", Info),
            ("link-one-way", Warning),
            ("link-without-lane", Warning),
            ("link-road-to-footpath", Warning),
            ("node-unreached", Warning),
            ("nodes-coincide", Warning),
            ("node-in-air", Warning),
            ("node-buried", Warning),
        ]
    );
}
