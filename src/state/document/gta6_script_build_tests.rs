use super::*;

#[test]
fn a_project_is_built_of_what_reads_and_a_stop_or_no_program_builds_none() {
    let (building, progress) = (Building::default(), Progress::default());
    let names = Names::default();
    let built = Built {
        unread: false,
        names: &names,
    };
    let none = project_of(&[], built, &building, &progress);
    assert!(none.is_err_and(|e| e.contains("GTA VI program")));

    // A body that is no program gives the project nothing, and is still read once and once a reading.
    let bodies = vec![vec![0u8; 64]];
    let project = project_of(&bodies, built, &building, &progress).expect("a project of nothing");
    let reads = 1 + index::READINGS;
    assert_eq!((building.read(), building.all()), (reads, reads));
    assert!(!building.built());
    assert!(index::save(&project).is_ok());

    let stopping = Progress::default();
    stopping.stop();
    let stopped_at = project_of(&bodies, built, &Building::default(), &stopping);
    assert_eq!(stopped_at.err(), Some(stopped()));
}
