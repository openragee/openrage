//! GTA V's title and its edit store through the conformance kit, over an install built by hand and opened with no key, and a
//! project made in a scratch folder with one maps content.

#[path = "../../or-world-gta5/tests/forest_fixture/mod.rs"]
mod forest_fixture;
#[path = "../../or-world-gta5/tests/hand_built/mod.rs"]
mod hand_built;
#[path = "../../or-world-gta5/tests/world_fixture/mod.rs"]
mod world_fixture;

mod edit_fixture;

or_world::conformance_kit!(edit_fixture::fixture());
