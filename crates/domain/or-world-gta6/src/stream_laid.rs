//! The map bodies an edit holds in place of an archive's: the streamer's readers and a click read
//! one of these before they read the archive, so an edited map is drawn, and named, as its edit
//! stands it, with nothing written and the world not read again.
//!
//! ⚠ A laid map keeps the sections its archive holds for what its interiors place: an edit that
//! stands an interior elsewhere is not drawn by it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use or_io::gta6::map::stream::StreamMap;

/// A map as an edit holds it.
#[derive(Debug, Clone)]
pub struct LaidBody {
    pub map: StreamMap,
    /// The two sections of the body its archive holds, which its interiors are read from; `None` for a map made up by hand.
    pub sections: Option<Arc<(Vec<u8>, Vec<u8>)>>,
}

/// The maps laid over a world, by name.
#[derive(Clone, Default)]
pub struct Laid(Arc<Mutex<HashMap<u32, Arc<LaidBody>>>>);

impl Laid {
    /// The body laid for the map named `name`.
    pub fn get(&self, name: u32) -> Option<Arc<LaidBody>> {
        let held = self.0.lock().unwrap_or_else(|p| p.into_inner());
        held.get(&name).cloned()
    }

    /// Whether `other` is this very set of maps: the one of the same world.
    pub fn is(&self, other: &Laid) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Hold `body` for the map named `name`, or nothing for `None`.
    pub(super) fn put(&self, name: u32, body: Option<LaidBody>) {
        let mut held = self.0.lock().unwrap_or_else(|p| p.into_inner());
        match body {
            Some(body) => held.insert(name, Arc::new(body)),
            None => held.remove(&name),
        };
    }
}
