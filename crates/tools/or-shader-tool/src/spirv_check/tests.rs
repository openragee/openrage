use super::*;
use crate::spirv_testing::fragment_with_a_demote;

#[test]
fn a_translators_module_reaches_msl_only_through_the_legalizer() {
    let verdict = check(&fragment_with_a_demote(true));
    assert_eq!(verdict.reached, Reached::MslWritten, "{:?}", verdict.cause);
    assert_eq!(verdict.lowerings.demotes_to_kill, 1);
}

#[test]
fn bytes_that_are_not_a_module_stop_at_the_reader_with_a_cause() {
    let verdict = check(&[0, 1, 2, 3]);
    assert_eq!(verdict.reached, Reached::Refused);
    assert!(verdict.cause.is_some());
}
