//! GTA V's title and its edit store through the conformance kit, over an install built by hand and opened with no key, and a
//! project made in a scratch folder with one maps content.

use or_world_gta5::test_fixtures::{hand_built, world_fixture};

mod edit_fixture;

or_world::conformance_kit!(edit_fixture::fixture());
