//! GTA V's edit store with a metadata schema snapshot installed, as the app installs one: the kit's edit rules hold and a flush
//! writes exactly the edit.
//!
//! ⚠ A binary of its own: a snapshot is installed once a process, so no test beside these may want none.

#[path = "../../or-world-gta5/tests/forest_fixture/mod.rs"]
mod forest_fixture;
#[path = "../../or-world-gta5/tests/hand_built/mod.rs"]
mod hand_built;
#[path = "../../or-world-gta5/tests/world_fixture/mod.rs"]
mod world_fixture;

mod edit_fixture;
mod flushed;

use or_world::kit::{self, Rule};

/// Install the staged snapshot; false, with the skip recorded, where none is staged.
fn installed(what: &str) -> bool {
    let Some(snapshot) = or_test_support::schema_snapshot() else {
        or_test_support::skip_schema(what);
        return false;
    };
    or_io::meta::install_snapshot(&snapshot).expect("the snapshot installs");
    assert!(or_io::meta::has_default_library());
    true
}

#[test]
fn the_edit_rules_of_the_kit_hold_with_a_schema_snapshot_installed() {
    if !installed("the_edit_rules_of_the_kit_hold_with_a_schema_snapshot_installed") {
        return;
    }
    for rule in [
        Rule::ApplyShows,
        Rule::StaleGuard,
        Rule::Inverse,
        Rule::SessionBody,
        Rule::Caps,
        Rule::OwnMap,
    ] {
        let scratch = tempfile::tempdir().expect("a scratch folder");
        kit::hold(&edit_fixture::fixture(), rule, scratch.path());
    }
}

#[test]
fn a_move_flushed_with_a_schema_snapshot_installed_is_that_move_against_the_games_file() {
    if !installed(
        "a_move_flushed_with_a_schema_snapshot_installed_is_that_move_against_the_games_file",
    ) {
        return;
    }
    flushed::a_move_flushed_is_that_move_and_its_inverse_flushed_is_no_change();
}

#[test]
fn a_delete_with_its_chain_and_its_inverse_with_a_schema_snapshot_installed_leave_the_sources_as_imported(
) {
    if !installed(
        "a_delete_with_its_chain_and_its_inverse_with_a_schema_snapshot_installed_leave_the_sources_as_imported",
    ) {
        return;
    }
    flushed::a_delete_with_its_chain_and_its_inverse_leave_the_sources_as_imported();
}

#[test]
fn an_inverse_whose_record_the_projects_own_map_cannot_hold_is_refused_whole_with_a_schema_snapshot_installed(
) {
    if !installed(
        "an_inverse_whose_record_the_projects_own_map_cannot_hold_is_refused_whole_with_a_schema_snapshot_installed",
    ) {
        return;
    }
    flushed::an_inverse_whose_record_the_projects_own_map_cannot_hold_is_refused_whole_and_the_deletions_own_puts_the_object_back();
}

#[test]
fn an_object_taken_out_of_the_projects_own_map_with_a_schema_snapshot_installed_is_put_back_by_the_inverse_and_written(
) {
    if !installed(
        "an_object_taken_out_of_the_projects_own_map_with_a_schema_snapshot_installed_is_put_back_by_the_inverse_and_written",
    ) {
        return;
    }
    flushed::an_object_taken_out_of_the_projects_own_map_is_put_back_by_the_inverse_and_written();
}

#[test]
fn an_object_added_to_the_projects_own_map_with_a_schema_snapshot_installed_ships_in_a_build_for_a_fivem_server(
) {
    if !installed(
        "an_object_added_to_the_projects_own_map_with_a_schema_snapshot_installed_ships_in_a_build_for_a_fivem_server",
    ) {
        return;
    }
    flushed::an_object_added_to_the_projects_own_map_ships_in_a_build_for_a_fivem_server();
}
