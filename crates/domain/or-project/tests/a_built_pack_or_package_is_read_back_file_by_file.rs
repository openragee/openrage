//! A `dlc.rpf` or an `.oiv` a build wrote hands back every file in it, one at a time, by the path the plan named it by,
//! with the archives inside the pack opened and the files of a package that are not the pack's told apart from the pack's.

use or_project::built::unpack;

#[test]
fn something_that_is_no_built_pack_is_refused_with_a_sentence() {
    let dir = tempfile::tempdir().unwrap();
    let nothing = unpack(dir.path(), &mut |_, _, _| Ok(())).unwrap_err();
    assert!(
        nothing.contains("dlc.rpf") && nothing.contains(".oiv"),
        "{nothing}"
    );
    let junk = dir.path().join("junk.rpf");
    std::fs::write(&junk, b"not an archive").unwrap();
    assert!(unpack(&junk, &mut |_, _, _| Ok(())).is_err());
}
