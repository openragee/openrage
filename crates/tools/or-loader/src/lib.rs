//! OpenRage Mod Loader (`or-loader`): cross-platform `openrage-mod/1` core library plus the
//! Windows runtime proxy/injector serving `data/`, `stream/`, and `files/` without modifying
//! game archives.

#![cfg_attr(windows, allow(static_mut_refs))]

pub mod core;

#[cfg(windows)]
mod win;
