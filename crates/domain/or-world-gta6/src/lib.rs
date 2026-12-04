//! GTA VI's pure world modules and `or_world::contract::WorldIndexer` implementation: the index of
//! an install with its kept file, mount binding, scan and states, the maps streamed in around a
//! camera with what of them draws, their interiors and occluders, a model's material record, and
//! the day's atmosphere, ephemeris, exposure, clouds, weather and wind.
//!
//! Full `WorldTitle` / `WorldInstall` contract registration awaits R71b; until then, GTA VI opens
//! through `src/state/world_session/gta6.rs` in the app.

pub mod ambient;
pub mod day;
pub mod edit;
pub mod find;
pub mod index;
pub mod interior;
pub mod interior_rooms;
pub mod material;
pub mod occluders;
pub mod stream;
pub mod streaming_rules;
