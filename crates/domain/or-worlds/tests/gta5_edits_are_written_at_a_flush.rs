//! What GTA V's edit store writes at a flush, with no metadata schema snapshot installed: exactly the edit, against the game's file.

#[path = "../../or-world-gta5/tests/forest_fixture/mod.rs"]
mod forest_fixture;
#[path = "../../or-world-gta5/tests/hand_built/mod.rs"]
mod hand_built;
#[path = "../../or-world-gta5/tests/world_fixture/mod.rs"]
mod world_fixture;

mod edit_fixture;
mod flushed;

#[test]
fn a_move_flushed_is_that_move_against_the_games_file_and_its_inverse_flushed_is_no_change() {
    assert!(
        !or_io::meta::has_default_library(),
        "this binary installs no snapshot"
    );
    flushed::a_move_flushed_is_that_move_and_its_inverse_flushed_is_no_change();
}
