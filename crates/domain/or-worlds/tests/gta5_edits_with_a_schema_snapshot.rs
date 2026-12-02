//! GTA V's edit store with a metadata schema snapshot installed, as the app installs one: the kit's edit rules hold and a flush
//! writes exactly the edit.
//!
//! ⚠ A binary of its own: a snapshot is installed once a process, so no test beside these may want none.

use or_world_gta5::test_fixtures::{hand_built, world_fixture};

mod edit_fixture;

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
