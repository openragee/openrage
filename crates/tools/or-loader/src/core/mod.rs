//! Cross-platform OpenRage Mod Standard (`openrage-mod/1`) core: manifest parsing, load-order
//! resolution, indexed VFS overlay, Scaleform `.gfx` codec, path rewriter, and structured reports.

pub mod gfx_codec;
pub mod manifest;
pub mod order;
pub mod path_rewrite;
pub mod report;
pub mod vfs;
