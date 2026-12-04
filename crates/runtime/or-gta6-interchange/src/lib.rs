//! GTA VI's drawables and animations as the interchange scene carries them: out to a glTF, and a glTF's meshes and animations back in.
//!
//! ⚠ A skinned export joins each vertex to its skeleton through `or_anim::gta6::skin`, the join the
//! viewport poses a mesh with, which is why this is no module of `or-interchange`.

pub mod anim;
pub mod bulk;
pub mod character;
pub mod export;
pub mod import;
pub mod model;
pub mod textures;
