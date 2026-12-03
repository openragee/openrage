//! Archetypes, type files (`.ytyp`), catalogues, models, textures, vehicles and collision bounds.

mod resolve;

pub mod archetype_assets;
pub mod catalogue;
pub mod collision;
pub mod contents;
pub mod map_types;
pub mod model_catalogue;
pub(crate) mod models;
pub mod tables;
pub(crate) mod textures;
pub mod vehicles;
pub mod world_collision;

pub use resolve::ArchetypeIndex;
