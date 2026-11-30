use super::*;
use crate::dxbc_testing::red_pixel_shader;

#[test]
fn a_folder_of_dxbc_goes_through_the_translator_the_legalizer_and_naga() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("red.fxc"), red_pixel_shader()).unwrap();
    std::fs::write(tmp.path().join("again.bin"), red_pixel_shader()).unwrap();
    let tally = translate_check(tmp.path(), Target::Auto).unwrap();
    assert_eq!(tally.containers, 2);
    assert_eq!(tally.translated, 2);
    assert!(tally.refused.is_empty(), "{:?}", tally.refused);
    assert_eq!(tally.check.modules(), 2);
    let msl: usize = tally.check.stages.values().map(|s| s.msl).sum();
    assert_eq!(msl, 2, "{}", tally.report());
}
