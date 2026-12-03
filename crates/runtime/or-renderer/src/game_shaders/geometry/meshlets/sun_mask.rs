//! The mask of the directional light as the traced rays write it: a channel that holds, for
//! each pixel, the root of the share of that light that reaches what the pixel shows, and a
//! word a tile that asks for a pixel's share to be rebuilt from the pixels about it. The frame
//! is lit through the mask the game's own program resolves ([`super::frame_shadow`]), which
//! this one is copied into where the rays write it.

use crate::game_shaders::targets::render_target;

/// The format of the mask's one channel.
const ROOTS: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
/// The format of a tile's word.
const WORDS: wgpu::TextureFormat = wgpu::TextureFormat::R32Uint;
/// The pixels a side of a tile.
pub(super) const TILE: u32 = 16;

/// The traced rays' mask of a frame.
pub(super) struct SunMask {
    /// The root of the share of the light a pixel takes, from nought to one.
    pub(super) roots: wgpu::TextureView,
    /// A word a tile, which no pass reads.
    pub(super) tiles: wgpu::TextureView,
}

impl SunMask {
    /// The mask of a frame of `size`, which the traced rays fill by a copy.
    pub(super) fn new(device: &wgpu::Device, size: (u32, u32)) -> Self {
        let filled = wgpu::TextureUsages::COPY_DST;
        let tiled = (size.0.div_ceil(TILE), size.1.div_ceil(TILE));
        Self {
            roots: render_target(device, "meshlet-mask", size, ROOTS, filled),
            tiles: render_target(device, "meshlet-mask-tiles", tiled, WORDS, filled),
        }
    }
}
