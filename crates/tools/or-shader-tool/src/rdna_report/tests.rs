use super::*;

fn run(container: &str, name: &str, backend: &str, created: usize) -> Run {
    Run {
        container: container.to_owned(),
        adapter: Adapter {
            name: name.to_owned(),
            backend: backend.to_owned(),
            ..Default::default()
        },
        created,
        ..Default::default()
    }
}

fn report(runs: Vec<Run>) -> Report {
    Report {
        version: VERSION,
        containers: BTreeMap::new(),
        runs,
    }
}

#[test]
fn a_merge_keeps_one_run_of_an_adapter_and_every_other() {
    let merged = merge(vec![
        report(vec![run("c", "A", "Vulkan", 1), run("c", "A", "Dx12", 2)]),
        report(vec![run("c", "A", "Vulkan", 9), run("c", "B", "Vulkan", 3)]),
    ])
    .unwrap();
    let created: Vec<usize> = merged.runs.iter().map(|r| r.created).collect();
    assert_eq!(created, [9, 2, 3], "the later run of one adapter wins");
    // A check run a range of units at a time adds up, and the same range read twice does not.
    let part = |from, to, unit: &str| {
        let mut part = run("c", "A", "Vulkan", 0);
        part.units = vec![(from, to)];
        part.count(unit, &Outcome::Created, 1.0);
        part.count(unit, &Outcome::Rejected("no".into()), 0.0);
        report(vec![part])
    };
    let whole = merge(vec![part(0, 4, "1"), part(4, 8, "5")]).unwrap();
    assert_eq!(whole.runs.len(), 1);
    assert_eq!(whole.runs[0].units, [(0, 4), (4, 8)]);
    assert_eq!(
        (whole.runs[0].created, &whole.runs[0].rejected["no"][..]),
        (2, &["1".to_owned(), "5".to_owned()][..])
    );
    let twice = merge(vec![part(4, 8, "5"), part(4, 8, "5")]).unwrap();
    assert_eq!(twice, part(4, 8, "5"));
    let old = Report {
        version: VERSION + 1,
        ..Default::default()
    };
    assert_eq!(merge(vec![old]), Err(MergeError::Version(VERSION + 1)));
}

#[test]
fn a_report_reads_back_and_its_table_names_each_run() {
    let mut first = run("abcdef", "A", "Vulkan", 4);
    first.count("v1+p2", &Outcome::Rejected("stage 3 mismatch".into()), 0.0);
    let written = report(vec![first, run("abcdef", "B", "Dx12", 5)]);
    let read: Report = serde_json::from_str(&serde_json::to_string(&written).unwrap()).unwrap();
    assert_eq!(read, written);
    let table = table(&read);
    assert!(table.contains("stage N mismatch"), "{table}");
    assert!(table.contains("A (Vulkan): v1+p2"), "{table}");
    assert!(table
        .lines()
        .any(|l| l.contains("B ") && l.contains("Dx12")));
}
