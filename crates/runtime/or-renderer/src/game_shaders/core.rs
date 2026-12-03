//! Shared infrastructure for the game's shader passes: packs, reflection, pipeline building, render states, constant buffers, targets, and helpers.

pub mod bindings;
pub mod constants;
pub mod engine;
pub mod frame;
pub(crate) mod kept_dx12;
pub mod link;
pub mod mips;
pub mod pack;
pub mod pipeline;
pub mod quad;
pub mod samplers;
pub mod screen;
pub mod stand_in;
pub mod states;
pub mod targets;

#[cfg(test)]
pub(crate) mod synthetic;
#[cfg(test)]
pub(crate) mod test_pack;
