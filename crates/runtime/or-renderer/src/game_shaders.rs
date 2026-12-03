//! The game's own shaders as `naga` modules, built into pipelines: linking the stages of a pass, and the layout a vertex stage's inputs and a pixel stage's outputs ask for.

pub mod core;
pub mod geometry;
pub mod lighting;
pub mod post;
pub mod trace;

pub(crate) use core::kept_dx12;
pub use core::{
    bindings, constants, engine, frame, link, mips, pack, pipeline, quad, samplers, screen,
    stand_in, states, targets,
};
#[cfg(test)]
pub(crate) use core::{synthetic, test_pack};
pub use geometry::{drawable, effect_pass, fed, gta5, mesh, meshlets, model, sprite, store, trail};
pub use lighting::{
    ambient, capsule_lights, coronas, deferred, distant_lights, dome, fog_volumes, light_volumes,
    point_lights, shadow, sky, spot_lights, water,
};
pub use post::{antialias, bloom, depth_fog, meter, resolve, tone};
