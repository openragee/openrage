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
fn a_move_whose_envelope_guards_another_file_than_it_names_is_refused() {
    flushed::a_move_whose_envelope_guards_another_file_than_it_names_is_refused();
}

#[test]
fn an_object_added_to_the_projects_own_map_ships_in_a_build_for_a_fivem_server() {
    flushed::an_object_added_to_the_projects_own_map_ships_in_a_build_for_a_fivem_server();
}

#[test]
fn an_add_is_refused_outside_a_map_of_the_projects_own_and_a_guid_given_again_is_stated_once() {
    flushed::an_add_is_refused_outside_a_map_of_the_projects_own_and_a_guid_given_again_is_stated_once();
}

#[test]
fn an_object_taken_out_of_the_projects_own_map_is_put_back_by_the_inverse_and_written() {
    flushed::an_object_taken_out_of_the_projects_own_map_is_put_back_by_the_inverse_and_written();
}

#[test]
fn an_inverse_whose_record_the_projects_own_map_cannot_hold_is_refused_whole_and_the_deletions_own_puts_the_object_back(
) {
    flushed::an_inverse_whose_record_the_projects_own_map_cannot_hold_is_refused_whole_and_the_deletions_own_puts_the_object_back();
}

#[test]
fn a_delete_with_its_chain_and_its_inverse_leave_the_sources_as_imported() {
    flushed::a_delete_with_its_chain_and_its_inverse_leave_the_sources_as_imported();
}

#[test]
fn a_move_flushed_is_that_move_against_the_games_file_and_its_inverse_flushed_is_no_change() {
    assert!(
        !or_io::meta::has_default_library(),
        "this binary installs no snapshot"
    );
    flushed::a_move_flushed_is_that_move_and_its_inverse_flushed_is_no_change();
}
