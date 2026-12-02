//! Synthetic fixtures and declarations shared by test suites across the workspace.

#[cfg(feature = "meta")]
pub mod gta6_string_fixture;
pub mod rpf9_fixture;
pub mod synthetic;
#[cfg(all(feature = "gta5", feature = "authoring"))]
#[path = "../../examples/the_target/sample.rs"]
pub mod the_target_sample;
