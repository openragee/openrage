use super::*;

#[test]
fn a_level_runs_its_own_passes_and_those_below() {
    assert!(Options::at(Level::Lifted).passes.is_empty());

    let structured = Options::at(Level::Structured);
    assert!(structured.on(Pass::Values) && structured.on(Pass::RoleNames));
    // No source construct is rebuilt below `Source`.
    assert!(!structured.on(Pass::Fields) && !structured.on(Pass::Tuples));

    let baseline = Options::baseline();
    assert_eq!(baseline.level, Level::Structured);
    assert_eq!(
        baseline.passes.iter().collect::<Vec<_>>(),
        Pass::BASELINE.to_vec()
    );
    assert!(!baseline.on(Pass::Forward));
}
