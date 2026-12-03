//! Names placed by counting the entries a nested archive's header states: added to a whole
//! archive's list once its scan ends, and ending the list of a nested archive opened from it.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use or_io::container::rpf::{rpf9_names_by_count_at, Rpf9BodyKind, Rpf9NamesByCount, Rpf9ScanFind};
use or_job::{Cancel, Progress};

use crate::state::rpf::Rpf9Session;
use crate::state::rpf9_scan::{Ended, Found, Row, MAX_ROWS};

type CountedNamesMap = BTreeMap<(PathBuf, u64), Rpf9ScanFind>;

/// The names each nested archive opened from its parent's list ends with, by archive and header.
#[derive(Clone, Default)]
pub(in crate::state::rpf) struct CountedNamesCache(Arc<Mutex<CountedNamesMap>>);

fn known(rpf9: &Rpf9Session) -> MutexGuard<'_, CountedNamesMap> {
    (rpf9.counted_names.0.lock()).unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn lock(found: &Mutex<Found>) -> MutexGuard<'_, Found> {
    found
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Keep the names `found`, the list of `archive`, holds for the archive nested at `offset`.
pub(in crate::state) fn remember(rpf9: &Rpf9Session, archive: &Path, found: &Found, offset: u64) {
    let own = Rpf9BodyKind::Names { archive: offset };
    let names = found.rows.iter().find_map(|row| match row {
        Row::Body(find) if find.kind == own => Some(**find),
        _ => None,
    });
    if let Some(names) = names {
        known(rpf9).insert((archive.to_path_buf(), offset), names);
    }
}

/// The scan of `path` from `start`, with the names placed by count added once a whole file's
/// scan ends; a nested archive whose names are known is scanned to them and ended there.
pub(in crate::state) fn counted_scan(
    rpf9: &Rpf9Session,
    path: &Path,
    start: u64,
    len: u64,
    found: &Mutex<Found>,
    cancel: &Cancel,
    progress: &Progress,
) -> Result<Ended, String> {
    let key = (path.to_path_buf(), start);
    let names = known(rpf9).get(&key).copied().filter(|_| start > 0);
    let Some(names) = names else {
        let ended = crate::state::rpf9_scan::scan(path, start, len, found, cancel, progress)?;
        if start == 0 && ended == Ended::Whole && !cancel.is_set() {
            if let Err(error) = place(path, found) {
                tracing::warn!(%error, path = %path.display(), "no names were placed by count");
            }
        }
        // Opened by its path, no list gave it names: they are placed by counting its entries.
        if start > 0 && matches!(ended, Ended::Failed(_)) && !cancel.is_set() {
            if let Some(names) = by_count(path, start) {
                return Ok(end_at(found, start, names, ended));
            }
        }
        return Ok(ended);
    };
    let to = names.offset.min(len);
    let ended = crate::state::rpf9_scan::scan(path, start, to, found, cancel, progress)?;
    Ok(end_at(found, start, names, ended))
}

/// The names of the archive nested at `start` of the file at `path`, placed by counting the
/// entries its header states; `None` where no count places them.
// ponytail: a second scan of the archive's entries with no stop, run only after a scan failed.
fn by_count(path: &Path, start: u64) -> Option<Rpf9ScanFind> {
    let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()));
    let placed =
        file.and_then(|file| rpf9_names_by_count_at(&file, start).map_err(|e| e.to_string()));
    placed.unwrap_or_else(|error| {
        tracing::warn!(%error, path = %path.display(), "no names were placed by count");
        None
    })
}

/// `ended`, the scan into `found` of the archive nested at `start`, ended at `names`, its names,
/// where it went past them.
fn end_at(found: &Mutex<Found>, start: u64, names: Rpf9ScanFind, ended: Ended) -> Ended {
    let mut found = lock(found);
    // The scan goes on past the names to a header or the file's end, where it fails.
    match ended {
        Ended::Failed(_) if found.reached >= names.offset => {}
        ended => return ended,
    }
    let before = |row: &Row| match row {
        Row::Body(find) => find.offset < names.offset,
        Row::Missing { from, .. } => *from < names.offset,
    };
    found.rows.retain(before);
    found.rows.push(Row::Body(Box::new(names)));
    found.bodies = bodies(&found.rows);
    let end = names.offset + names.span;
    found.ends.insert(start, end);
    found.reached = end;
    Ended::Whole
}

fn bodies(rows: &[Row]) -> usize {
    let body = |row: &&Row| match row {
        Row::Body(find) => !matches!(find.kind, Rpf9BodyKind::Archive(_)),
        Row::Missing { .. } => false,
    };
    rows.iter().filter(body).count()
}

/// Add to `found`, a whole scan of the file at `path`, the names placed by count.
fn place(path: &Path, found: &Mutex<Found>) -> Result<(), String> {
    let mut count = Rpf9NamesByCount::default();
    for row in &lock(found).rows {
        if let Row::Body(find) = row {
            count.push(find);
        }
    }
    let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let placed = count.place(&file).map_err(|e| e.to_string())?;
    let mut found = lock(found);
    for names in placed {
        let Rpf9BodyKind::Names { archive } = names.kind else {
            continue;
        };
        let at = found
            .rows
            .partition_point(|row| offset(row) <= names.offset);
        found.rows.insert(at, Row::Body(Box::new(names)));
        found.ends.insert(archive, names.offset + names.span);
        found.bodies += 1;
    }
    found.rows.truncate(MAX_ROWS);
    Ok(())
}

fn offset(row: &Row) -> u64 {
    match row {
        Row::Body(find) => find.offset,
        Row::Missing { from, .. } => *from,
    }
}
