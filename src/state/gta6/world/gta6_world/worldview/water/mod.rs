//! The water of the GTA VI world as the overhead map shades it: the level's quads and the ground
//! under them, each read once on a worker and held.
//!
//! ⚠ The quads are the sea, the lakes and the rivers as level rectangles and the triangles a cut
//! leaves of them; the ground is the height map, not the surface, which is each quad's height.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use or_io::container::rpf::read_rpf9_body;
use or_io::gta6::water::WaterData;

mod ground;

pub(super) use ground::{ground, GroundCache};

/// The archive of an install the water document is in, and the document's path in it.
const ARCHIVE: &str = "levels.rpf";
const ENTRY: &str = "levels/americas/water";
/// The bytes the water document is read to.
const BODY_LIMIT: u64 = 16 << 20;

type Read = Arc<OnceLock<Option<Arc<WaterData>>>>;
type WaterSlots = Vec<(PathBuf, Read)>;

#[derive(Clone, Default)]
pub(super) struct WaterCache(Arc<Mutex<WaterSlots>>);

/// The water document at `offset` of the GTA VI archive at `archive`.
pub fn read(archive: &Path, offset: u64) -> Result<WaterData, String> {
    let file = File::open(archive).map_err(|e| e.to_string())?;
    let (_, body) = read_rpf9_body(&file, offset, BODY_LIMIT).map_err(|e| e.to_string())?;
    WaterData::open(&body).map_err(|e| e.to_string())
}

/// The water of the install at `root`, read once on a worker and held: `None` until it is read, and where the install's table gives no such document or it does not read.
pub(super) fn water(cache: &WaterCache, root: &Path) -> Option<Arc<WaterData>> {
    let archive = root.join(ARCHIVE);
    let mut held = cache.0.lock().unwrap_or_else(|p| p.into_inner());
    let slot = match held.iter().find(|(path, _)| *path == archive) {
        Some((_, slot)) => Arc::clone(slot),
        None => {
            let slot = Read::default();
            held.push((archive.clone(), Arc::clone(&slot)));
            let filled = Arc::clone(&slot);
            // ⚠ Where the key snapshot lies is found here, on the caller's thread, as the index finds it.
            let keys = super::index::keys();
            std::thread::spawn(move || {
                let water = || {
                    let found = keys.as_ref().and_then(|keys| {
                        or_title::gta6_mount::table::entry_offset(&archive, ENTRY, keys)
                    });
                    match found.map(|offset| read(&archive, offset)) {
                        Some(Ok(water)) => Some(Arc::new(water)),
                        Some(Err(why)) => {
                            tracing::warn!(archive = %archive.display(), %why, "GTA VI's water is not read");
                            None
                        }
                        None => {
                            tracing::info!(archive = %archive.display(), "no key snapshot deciphers the archive's table, or it names no water document");
                            None
                        }
                    }
                };
                let _ = filled.set(super::pool::or_on_panic("the water", water, None));
            });
            slot
        }
    };
    slot.get()?.clone()
}

impl super::Viewer {
    /// Whether a part of the install's water that was asked for is still being read: its quads or the ground under them.
    pub fn water_reading(&self) -> bool {
        self.root.as_deref().is_some_and(|root| {
            ground::reading(&self.water.0, &root.join(ARCHIVE))
                || ground::ground_reading(&self.ground, root)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_that_is_not_there_is_an_error_and_not_a_panic() {
        assert!(read(Path::new("no such archive of water"), 0).is_err());
    }
}
