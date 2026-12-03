//! Bringing files, folders, resources and packages into a Wardrobe pack, and gathering facts about them.

mod ingest;

pub mod adopt;
pub mod cache;
pub mod facts;
pub mod follow;
pub mod gctproject;
pub(crate) mod images;
pub mod import;
pub mod measure;
pub mod pack_package;
pub mod package;
pub mod reopen;
pub mod resolve;
pub(crate) mod source_facts;

pub(crate) use ingest::{content_digest, decompiled, model, texture, Scratch};
