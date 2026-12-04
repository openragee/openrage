//! What a host hands the renderer of a GTA VI model drawn by the game's own programs: its surfaces
//! with what fills each binding, the pose and the hair of a ped, and the passes that light a frame.

pub mod frame_light;
pub mod hair;
pub mod instances;
pub mod layers;
pub mod maps;
pub mod meshlets;
pub mod overrides;
pub mod paint;
pub mod ped;
pub mod ped_pose;
pub mod terrain;
pub mod trace;
