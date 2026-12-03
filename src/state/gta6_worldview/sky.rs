//! The tables of the day of a GTA VI install, read once on a worker and held: the world takes the
//! distances its levels fade over from their visual settings.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use or_world_gta6::day::{read_day, DayTables};

/// The archive of an install the tables of the day are in.
const ARCHIVE: &str = "common.rpf";

type Read = Arc<OnceLock<Arc<DayTables>>>;

// ponytail: read again each session, about a second; kept beside the world index if it shows.
static HELD: Mutex<Vec<(PathBuf, Read)>> = Mutex::new(Vec::new());

/// The day's tables of the install at `root`, read once on a worker and held: `None` until they are read, and where the install states none.
pub fn tables(root: &Path) -> Option<Arc<DayTables>> {
    let archive = root.join(ARCHIVE);
    let mut held = HELD.lock().unwrap_or_else(|p| p.into_inner());
    let slot = match held.iter().find(|(path, _)| *path == archive) {
        Some((_, slot)) => Arc::clone(slot),
        None => {
            let slot = Read::default();
            held.push((archive.clone(), Arc::clone(&slot)));
            let filled = Arc::clone(&slot);
            std::thread::spawn(move || {
                let read = || {
                    read_day(&archive, &|| false).unwrap_or_else(|error| {
                        tracing::warn!(archive = %archive.display(), %error, "GTA VI's tables of the day are not read");
                        DayTables::default()
                    })
                };
                let tables = super::pool::or_on_panic("the day", read, DayTables::default());
                tracing::info!(
                    cycles = tables.timecycle.cycles.len(),
                    samples = tables.table.samples.len(),
                    "GTA VI's tables of the day were read"
                );
                let _ = filled.set(Arc::new(tables));
            });
            slot
        }
    };
    let tables = slot.get()?;
    (!tables.is_empty()).then(|| Arc::clone(tables))
}
