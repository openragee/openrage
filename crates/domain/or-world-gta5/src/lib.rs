//! GTA V's world, for the Legacy and the Enhanced game: its model of what a `.ymap` places and a `.ytyp` declares, its index of an
//! install with the catalogue, the tables and the search over it, and the same world behind the world contract: its title, an
//! opened install over the mount, its index through the kept file every title shares, its map bodies and interiors with their
//! lights and occluders, and its models and textures by the name of their archetype.
//!
//! ⚠ **The model copies no tree**, [`scenario`] apart. `or_io::meta` reads a map and a type file into a value tree, and every
//! type of the model is a borrow over the `MetaInstance` the reader produced, so there is no second model that could disagree
//! with the file and nothing to lose on the way back out. The write path edits the tree itself and re-encodes it against the
//! layout the file arrived with.
//!
//! ⚠ **The model keys on no field's spelling**, which depends on whether a gitignored schema snapshot is staged: the same field
//! is `entities` on one machine and `0xCCAB9307` on another. [`field`] reads by the number both spellings stand for, and [`keys`]
//! holds those numbers as compile-time hashes of their own names.
//!
//! ⚠ A map is keyed by its row of the linked index behind the contract, and by its name in the world index and the forest.

pub mod archetypes;
pub mod authoring;
pub mod map;
pub mod streaming;

#[cfg(any(test, feature = "made-up"))]
pub mod test_fixtures;

#[cfg(test)]
pub(crate) use test_fixtures::tests_support;

pub use archetypes::{
    archetype_assets, catalogue, collision, contents, map_types, model_catalogue, tables, vehicles,
    world_collision,
};
pub(crate) use archetypes::{models, textures};
pub use authoring::{
    create, execute, generate, manifest_build, partition, plan, prefab, script_text, validate,
    write, xml,
};
pub(crate) use map::{beside, body, named};
pub use map::{
    content_flags, doors, extension, extents, field, grass, group, keys, lights, map_data, profile,
    scenario, sea, transform, wind,
};
pub use streaming::{find, layers, manifest, placement, state, world_forest, world_index};
pub(crate) use streaming::{index, install, source, title};

pub use beside::Beside;
pub use body::{Body, BOXED_UNDECLARED, BOXED_UNNAMED, WORDS};
pub use index::{linked, Holding, Linked, RULES};
pub use install::Gta5World;
pub use models::{Bound, DrawnBy, Material, Materials, NoModel, Opened, Outcome, BOX};
pub use named::{entity_of_address, model_search, Addressed, EDIT_LABELS};
pub use textures::{NoTexture, EMBEDDED};
pub use title::{Gta5Title, ENHANCED, LEGACY, LEVEL, MODE, MULTIPLAYER, STORY, TITLE};

pub use archetype_assets::{ArchetypeAssetIndex, ArchetypeAssets, Via};
pub use catalogue::{Catalogue, Kind, Located};
pub use contents::ModelContents;
pub use model_catalogue::ModelCatalogue;
pub use placement::{PlacementIndex, Watch};
pub use tables::InstallTables;
pub use vehicles::VehicleCatalogue;
pub use world_collision::WorldCollision;
pub use world_forest::WorldForest;
pub use world_index::{MountedWorld, WorldIndex, WorldSource};

pub use archetypes::ArchetypeIndex;
pub use content_flags::{ContentFlags, Divergence};
pub use extension::{Extension, ExtensionKind};
pub use extents::Extents;
pub use group::{GroupProblem, MapGroup};
pub use manifest::{Manifest, StatedDependencies};
pub use map_data::{
    BoxOccluder, CarGenerator, DistantLodLight, DistantLodLights, Entity, GrassBatch, LodLight,
    LodLights, MapData, TimeCycleModifier,
};
pub use map_types::{
    Archetype, ArchetypeKind, AssetType, Bounds, EntitySet, Interior, MapTypes, Portal, Room,
};
pub use plan::{Edit, Plan, PlanProblem};
pub use state::{Delta, Gate, StateGroup, StateGroups, WorldState};
pub use transform::Placement;
pub use validate::Problem;

/// Whether a value tree is one of the two world roots.
pub fn is_world_root(inst: &or_io::meta::MetaInstance) -> bool {
    field::is_type(inst, keys::types::C_MAP_DATA) || field::is_type(inst, keys::types::C_MAP_TYPES)
}

/// A map or archetype name, or the number it hashes to when the name is unrecoverable.
///
/// ⚠ Most map and archetype names in an install do not survive as strings, so
/// a tool that only took names could not address most of the world.
pub fn name_or_hash(text: &str) -> u32 {
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        if hex.len() == 8 {
            if let Ok(hash) = u32::from_str_radix(hex, 16) {
                return hash;
            }
        }
    }
    or_io::string_hash(text.as_bytes())
}
