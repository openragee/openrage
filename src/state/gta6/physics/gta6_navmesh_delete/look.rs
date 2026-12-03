//! Which of a GTA VI cell's neighbours the table of its archive holds a navigation row of, looked
//! for on a worker, ciphered rows and nested archives among them: no special link names a cell that
//! has no body, so a deletion takes a cell the table holds no row of as having no link into the
//! edited one. A byte scan sees no ciphered body, so with no key every neighbour may hold one.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use or_io::container::rpf::{navigation_cells, Gta6Mount, GtaViKeys};
use or_io::gta6::headerless::NavMesh;

#[cfg(test)]
use super::super::PhysicsSession;
use crate::state::rpf9_scan::rpf9_table;
use crate::state::AppState;

/// What the looks through one archive's table found: per cell, whether it may hold a body of it.
#[derive(Debug, Default)]
struct Looks {
    running: bool,
    found: BTreeMap<u32, bool>,
    /// Whether a look was made with no key, so what it found is dropped once a key is held.
    keyless: bool,
}

impl Looks {
    /// Drop what a look made with no key found, once `keyed` says a key is held now.
    fn refresh(&mut self, keyed: bool) {
        if self.keyless && keyed && !self.running {
            self.found.clear();
            self.keyless = false;
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct LooksCache(Arc<Mutex<BTreeMap<PathBuf, Looks>>>);

impl LooksCache {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<PathBuf, Looks>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The cells of `near` whose body is not open, but those `found` says the archive holds no body of.
fn closed_of(near: &[(u32, Option<Arc<NavMesh>>)], found: &BTreeMap<u32, bool>) -> Vec<String> {
    (near.iter())
        .filter(|(c, body)| body.is_none() && found.get(c) != Some(&false))
        .map(|(c, _)| c.to_string())
        .collect()
}

/// The cells the table of the archive at `archive` holds a navigation row of; `None` where it does
/// not open or a row's cell does not read.
// Only navigation rows are counted: on the build every sized class-0x0B row of a file holding one
// is metadata, never a navigation body (`openrage-cli`'s install-gated navmesh edit test holds it).
fn table_cells(archive: &Path, keys: Result<Arc<GtaViKeys>, String>) -> Option<BTreeSet<u32>> {
    let keys = keys.ok()?;
    let mut file = File::open(archive).ok()?;
    let mount = Gta6Mount::open_root(&mut file, &keys).ok()?;
    navigation_cells(&mut file, &mount, &keys).ok()
}

/// Whether the table of the archive at `archive`, opened with `keys`, may hold a body of each of
/// `wanted`: every one where [`table_cells`] has none.
fn bodies_of(
    archive: &Path,
    keys: Result<Arc<GtaViKeys>, String>,
    wanted: &[u32],
) -> BTreeMap<u32, bool> {
    let held = table_cells(archive, keys);
    (wanted.iter())
        .map(|c| (*c, held.as_ref().is_none_or(|h| h.contains(c))))
        .collect()
}

/// Look through the table of `archive` on a worker for a navigation row of each of `wanted`.
fn look_through(
    rpf9: crate::state::rpf::Rpf9Session,
    cache: LooksCache,
    archive: PathBuf,
    wanted: Vec<u32>,
) {
    std::thread::spawn(move || {
        let keys = rpf9_table::keys(&rpf9);
        let keyless = keys.is_err();
        let found = bodies_of(&archive, keys, &wanted);
        let mut held = cache.lock();
        let look = held.entry(archive).or_default();
        look.running = false;
        look.keyless |= keyless;
        look.found.extend(found);
    });
}

impl AppState {
    /// The cells of `near` whose body is not open and that the table of the archive the body at
    /// `path` came from may hold a body of; `Err` with the cells a look through that table, started
    /// here where none runs, has still to find.
    pub(super) fn unopened(
        &self,
        path: &Path,
        near: &[(u32, Option<Arc<NavMesh>>)],
    ) -> Result<Vec<String>, String> {
        let archive = path.parent().unwrap_or(path);
        let cache = &self.gta6.physics.navmesh_delete.looks;
        let mut held = cache.lock();
        let look = held.entry(archive.to_path_buf()).or_default();
        if look.keyless {
            look.refresh(rpf9_table::keys(&self.gta6.rpf9).is_ok());
        }
        let unknown: Vec<u32> = (near.iter())
            .filter(|(c, body)| body.is_none() && !look.found.contains_key(c))
            .map(|(c, _)| *c)
            .collect();
        if unknown.is_empty() {
            return Ok(closed_of(near, &look.found));
        }
        if !look.running {
            look.running = true;
            look_through(
                self.gta6.rpf9.clone(),
                cache.clone(),
                archive.to_path_buf(),
                unknown.clone(),
            );
        }
        let cells: Vec<String> = unknown.iter().map(u32::to_string).collect();
        Err(cells.join(", "))
    }
}

/// Take the table of `archive` as holding no navigation row of `cells`, as a look through it finds.
#[cfg(test)]
pub(super) fn given_none_of(physics: &PhysicsSession, archive: &Path, cells: &[u32]) {
    let mut held = physics.navmesh_delete.looks.lock();
    let look = held.entry(archive.to_path_buf()).or_default();
    look.found.extend(cells.iter().map(|c| (*c, false)));
}

/// Wait for the look through the table of `archive` to end.
#[cfg(test)]
pub(super) fn settled(physics: &PhysicsSession, archive: &Path) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while physics
        .navmesh_delete
        .looks
        .lock()
        .get(archive)
        .is_some_and(|l| l.running)
    {
        assert!(std::time::Instant::now() < deadline, "the look never ended");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
