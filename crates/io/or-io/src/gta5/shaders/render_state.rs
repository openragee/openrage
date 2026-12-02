//! The render states a pass of an effect sets: the engine's own numbers for each state, and the state block each belongs to.

use serde::{Deserialize, Serialize};

/// One render state a pass sets: the state's number and its value, both the engine's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RenderState {
    pub state: u32,
    /// An integer, or the bits of a float for the two depth biases.
    pub value: u32,
}

pub const ZENABLE: u32 = 0;
pub const FILLMODE: u32 = 1;
pub const ZWRITEENABLE: u32 = 2;
pub const ALPHATESTENABLE: u32 = 3;
pub const SRCBLEND: u32 = 4;
pub const DESTBLEND: u32 = 5;
pub const CULLMODE: u32 = 6;
pub const ZFUNC: u32 = 7;
pub const ALPHAREF: u32 = 8;
pub const ALPHAFUNC: u32 = 9;
pub const ALPHABLENDENABLE: u32 = 10;
pub const STENCILENABLE: u32 = 11;
pub const STENCILFAIL: u32 = 12;
pub const STENCILZFAIL: u32 = 13;
pub const STENCILPASS: u32 = 14;
pub const STENCILFUNC: u32 = 15;
pub const STENCILREF: u32 = 16;
pub const STENCILMASK: u32 = 17;
pub const STENCILWRITEMASK: u32 = 18;
pub const COLORWRITEENABLE: u32 = 19;
pub const COLORWRITEENABLE1: u32 = 20;
pub const COLORWRITEENABLE2: u32 = 21;
pub const COLORWRITEENABLE3: u32 = 22;
pub const BLENDOP: u32 = 23;
pub const BLENDOPALPHA: u32 = 24;
pub const SEPARATEALPHABLENDENABLE: u32 = 25;
pub const SRCBLENDALPHA: u32 = 26;
pub const DESTBLENDALPHA: u32 = 27;
pub const HIGHPRECISIONBLENDENABLE: u32 = 28;
pub const SLOPESCALEDEPTHBIAS: u32 = 29;
pub const DEPTHBIAS: u32 = 30;
pub const BLENDFACTOR: u32 = 31;
pub const ALPHATOMASK: u32 = 32;
pub const ALPHATOMASKOFFSETS: u32 = 33;
pub const HALFPIXELOFFSET: u32 = 34;
pub const TWOSIDEDSTENCIL: u32 = 35;
pub const BACKSTENCILFAIL: u32 = 36;
pub const BACKSTENCILZFAIL: u32 = 37;
pub const BACKSTENCILPASS: u32 = 38;
pub const BACKSTENCILFUNC: u32 = 39;

/// The three blocks a pass's states are made into: a pass that sets any state of a block sets the whole block, its other fields at the engine's defaults, and a pass that sets none of one leaves that block to whoever draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StateBlock {
    Rasterizer,
    DepthStencil,
    Blend,
}

impl StateBlock {
    pub const ALL: [StateBlock; 3] = [Self::Rasterizer, Self::DepthStencil, Self::Blend];

    pub fn label(self) -> &'static str {
        match self {
            Self::Rasterizer => "rasterizer",
            Self::DepthStencil => "depth and stencil",
            Self::Blend => "blend",
        }
    }
}

/// The block the state numbered `state` belongs to; `None` for one that sets nothing on this platform, or that is no state.
pub fn block_of(state: u32) -> Option<StateBlock> {
    Some(match state {
        FILLMODE | CULLMODE | SLOPESCALEDEPTHBIAS | DEPTHBIAS => StateBlock::Rasterizer,
        ZENABLE | ZWRITEENABLE | ZFUNC => StateBlock::DepthStencil,
        STENCILENABLE..=STENCILWRITEMASK => StateBlock::DepthStencil,
        TWOSIDEDSTENCIL..=BACKSTENCILFUNC => StateBlock::DepthStencil,
        SRCBLEND | DESTBLEND | ALPHABLENDENABLE => StateBlock::Blend,
        COLORWRITEENABLE..=SEPARATEALPHABLENDENABLE => StateBlock::Blend,
        SRCBLENDALPHA | DESTBLENDALPHA | ALPHATOMASK => StateBlock::Blend,
        _ => return None,
    })
}

/// Whether `states` set any state of `block`.
pub fn sets_block(states: &[RenderState], block: StateBlock) -> bool {
    states.iter().any(|s| block_of(s.state) == Some(block))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_state_number_is_of_one_block_or_of_none() {
        let of = |block| (0..64).filter(|s| block_of(*s) == Some(block)).count();
        let none = (0..64).filter(|s| block_of(*s).is_none()).count();
        assert_eq!(of(StateBlock::Rasterizer), 4);
        // Depth: enable, write and function; stencil: the eight of the front face and the five of the back
        assert_eq!(of(StateBlock::DepthStencil), 3 + 8 + 5);
        // The three first, the four write masks, the two operations, the separate alpha's three, and alpha to mask
        assert_eq!(of(StateBlock::Blend), 3 + 4 + 2 + 3 + 1);
        assert_eq!(none, 64 - 4 - 16 - 13);
        for state in [
            ALPHATESTENABLE,
            ALPHAREF,
            ALPHAFUNC,
            HIGHPRECISIONBLENDENABLE,
            BLENDFACTOR,
            ALPHATOMASKOFFSETS,
            HALFPIXELOFFSET,
        ] {
            assert_eq!(block_of(state), None, "state {state}");
        }
        let states = [RenderState {
            state: CULLMODE,
            value: 1,
        }];
        assert!(sets_block(&states, StateBlock::Rasterizer));
        assert!(!sets_block(&states, StateBlock::Blend));
    }
}
