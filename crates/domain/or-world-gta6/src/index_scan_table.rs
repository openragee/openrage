//! One archive read for the index through its tables of contents: every map, every map-types
//! body and every dictionary read where its table places it, a run of bodies a worker, and every
//! model taken from its entry's name with no byte of it read.
//!
//! ⚠ What no table lists is not found. An archive whose tables do not all open, or whose maps do
//! not read where they place them, is read by [`super::scan::scan_archive`], every byte of it.

use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use or_io::container::rpf::gta6_kinds::kind_code;
use or_io::container::rpf::{Gta6Entry, Gta6Mount, GtaViKeys, Rpf9BodyReader, RPF9_SLOT};
use or_job::Cancel;

use super::scan::Shard;

/// The class byte of a nested archive's row.
const ARCHIVE: u8 = 0x00;
/// The type codes of the rows the index takes: a drawable and a fragment by their names, the two
/// dictionaries, a map and a map-types body by their bytes.
const DRAWABLE: u32 = 0x02;
const FRAGMENT: u32 = 0x03;
const READ: [u32; 4] = [0x04, 0x05, 0x49, 0x4A];
const MAP: u32 = 0x49;
/// The bytes a body is read to.
const BODY_LIMIT: u64 = 512 << 20;
/// The rows one worker goes through before it takes the next run.
const RUN: usize = 512;

/// A row the index takes: where its body starts, its type code and the hash of its name.
struct Leaf {
    offset: u64,
    kind: u32,
    word: u64,
}

/// What the tables of an archive list for the index.
#[derive(Default)]
struct Listed {
    leaves: Vec<Leaf>,
    /// Each nested archive's header, and where its entry ends where its row says.
    archives: Vec<u64>,
    ends: Vec<(u64, u64)>,
}

impl Listed {
    fn append(&mut self, mut more: Listed) {
        self.leaves.append(&mut more.leaves);
        self.archives.append(&mut more.archives);
        self.ends.append(&mut more.ends);
    }
}

fn other(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}

/// The row `entry` of `mount`, a headerless resource of the type code `code`, where the index takes it: its body follows the slot its row starts at.
fn leaf(mount: &Gta6Mount, entry: &Gta6Entry, code: u32) -> Option<Leaf> {
    let kind = kind_code(code);
    let wanted = kind == DRAWABLE || kind == FRAGMENT || READ.contains(&kind);
    let start = mount.absolute_start(entry).filter(|_| wanted)?;
    Some(Leaf {
        offset: start + RPF9_SLOT,
        kind,
        word: entry.name64,
    })
}

/// List the rows of the archive `mount` and of every archive nested in it.
fn list(
    file: &mut File,
    mount: &Gta6Mount,
    keys: &GtaViKeys,
    stop: &Cancel,
    out: &mut Listed,
) -> io::Result<()> {
    let extras = mount.archive.entry_extras();
    for (entry, extra) in mount.archive.entries.iter().zip(extras) {
        if stop.is_set() {
            return Ok(());
        }
        match (entry.class, extra.nested) {
            (Some(ARCHIVE), _) => nested(file, mount, entry, keys, stop, out)?,
            (None, Some(row)) => out.leaves.extend(leaf(mount, entry, row.resource_type)),
            _ => {}
        }
    }
    Ok(())
}

/// List the archive the row `entry` of `mount` holds.
fn nested(
    file: &mut File,
    mount: &Gta6Mount,
    entry: &Gta6Entry,
    keys: &GtaViKeys,
    stop: &Cancel,
    out: &mut Listed,
) -> io::Result<()> {
    let inner = mount.open_nested(file, entry, keys).map_err(other)?;
    out.archives.push(inner.base);
    if let Some(stored) = entry.stored {
        out.ends.push((inner.base, inner.base + stored));
    }
    list(file, &inner, keys, stop, out)
}

/// Run `work` on as many threads as the machine has, and give what each returned.
fn on_every_thread<T: Send>(work: impl Fn() -> io::Result<T> + Sync) -> io::Result<Vec<T>> {
    let workers = std::thread::available_parallelism().map_or(4, usize::from);
    std::thread::scope(|scope| {
        let running: Vec<_> = (0..workers).map(|_| scope.spawn(&work)).collect();
        let mut out = Vec::with_capacity(workers);
        for worker in running {
            out.push(worker.join().map_err(|_| other("a reader panicked"))??);
        }
        Ok(out)
    })
}

/// Everything the tables of the archive at `path` list for the index, in the order of the file.
fn listed(path: &Path, keys: &GtaViKeys, cancel: &Cancel) -> io::Result<Listed> {
    let mut file = File::open(path)?;
    let top = Gta6Mount::open_root(&mut file, keys).map_err(other)?;
    let archives: Vec<&Gta6Entry> = (top.archive.entries.iter())
        .filter(|entry| entry.class == Some(ARCHIVE))
        .collect();
    // The rows of the archive's own table, with no archive of it opened.
    let mut all = Listed::default();
    let extras = top.archive.entry_extras();
    for (entry, extra) in top.archive.entries.iter().zip(extras) {
        if let (None, Some(row)) = (entry.class, extra.nested) {
            all.leaves.extend(leaf(&top, entry, row.resource_type));
        }
    }
    let next = AtomicUsize::new(0);
    let parts = on_every_thread(|| {
        let mut file = File::open(path)?;
        let mut out = Listed::default();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(entry) = archives.get(at).filter(|_| !cancel.is_set()) else {
                return Ok(out);
            };
            nested(&mut file, &top, entry, keys, cancel, &mut out)?;
        }
    })?;
    for part in parts {
        all.append(part);
    }
    all.leaves.sort_unstable_by_key(|leaf| leaf.offset);
    Ok(all)
}

/// Everything the archive at `path` gives the index, read through its tables under `keys`;
/// `None` once `cancel` is set.
///
/// # Errors
/// Where a table does not open, or the tables list maps and none reads.
pub(super) fn scan_by_table(
    path: &Path,
    keys: &GtaViKeys,
    cancel: &Cancel,
    reached: &(dyn Fn(u64) + Sync),
) -> io::Result<Option<Shard>> {
    let started = std::time::Instant::now();
    let len = std::fs::metadata(path)?.len();
    let listed = listed(path, keys, cancel)?;
    let listed_seconds = started.elapsed().as_secs_f32();
    let runs: Vec<&[Leaf]> = listed.leaves.chunks(RUN).collect();
    let step = len / runs.len().max(1) as u64;
    let next = AtomicUsize::new(0);
    let parts = on_every_thread(|| {
        let mut reader = Rpf9BodyReader::new(File::open(path)?).map_err(other)?;
        let mut out = Vec::new();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(run) = runs.get(at).filter(|_| !cancel.is_set()) else {
                return Ok(out);
            };
            let mut shard = Shard::default();
            for leaf in *run {
                match leaf.kind {
                    // ⚠ A model's row is named by the word its body states, which the test over an install holds for every drawable and fragment of its level: its bytes, most of an archive, are never read.
                    DRAWABLE | FRAGMENT => shard.models.push((leaf.word, leaf.offset)),
                    _ => match reader.read(leaf.offset, BODY_LIMIT) {
                        Ok((find, bytes)) => shard.take(&find, &bytes),
                        Err(_) => shard.unread += 1,
                    },
                }
            }
            out.push((at, shard));
            reached(step);
        }
    })?;
    if cancel.is_set() {
        return Ok(None);
    }
    let mut ranged: Vec<(usize, Shard)> = parts.into_iter().flatten().collect();
    ranged.sort_unstable_by_key(|(at, _)| *at);
    let mut whole = Shard::default();
    for (_, shard) in ranged {
        whole.append(shard);
    }
    let maps = listed.leaves.iter().any(|leaf| leaf.kind == MAP);
    if maps && whole.maps.is_empty() {
        return Err(other(
            "the tables list maps and none read where they place it",
        ));
    }
    let seconds = started.elapsed().as_secs_f32();
    tracing::info!(path = %path.display(), rows = listed.leaves.len(), listed_seconds, seconds, "an archive was read by its tables");
    whole.archives = listed.archives;
    whole.ends = listed.ends;
    Ok(Some(whole))
}

#[cfg(test)]
#[path = "index_scan_table_tests.rs"]
mod tests;
