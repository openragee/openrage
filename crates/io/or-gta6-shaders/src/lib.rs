//! GTA VI's shader programs to naga IR: the DXIL front end, the native-code front end and its
//! binder, and the passes of a frame translated for a renderer.

pub mod dxil;
pub mod frame_pass;
pub mod program;
pub mod rdna;
pub mod rdna_bind;
pub mod rdna_cache;
pub mod rdna_corpus;
pub mod shading_pass;
