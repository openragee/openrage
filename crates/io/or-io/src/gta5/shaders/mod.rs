//! GTA V's shaders: the `.fxc` effects, Enhanced's shader container and the
//! `.sps` presets a title ships, the material parameter database built from
//! them, and the manifests of the baked shader packs.

use serde::{Deserialize, Serialize};

#[cfg(feature = "fxc")]
pub mod fxc;
#[cfg(feature = "gta6")]
pub mod pipeline_cache;
pub mod render_state;
#[cfg(feature = "fxc")]
pub mod sga;
#[cfg(all(feature = "fxc", feature = "gta6"))]
pub mod sgd5;
#[cfg(all(feature = "fxc", feature = "gta6"))]
pub mod sgd5_pack;
pub mod shader_defs;
pub mod shader_names;
pub mod spirv_pack;
pub mod sps;
#[cfg(feature = "gta6")]
pub mod xdat;

/// The stage a shader program runs at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShaderStage {
    Vertex,
    Pixel,
    Geometry,
    Hull,
    Domain,
    Compute,
    Unknown,
}

impl ShaderStage {
    #[must_use]
    pub fn short_code(self) -> &'static str {
        match self {
            Self::Vertex => "VS",
            Self::Pixel => "PS",
            Self::Geometry => "GS",
            Self::Hull => "HS",
            Self::Domain => "DS",
            Self::Compute => "CS",
            Self::Unknown => "??",
        }
    }
}
