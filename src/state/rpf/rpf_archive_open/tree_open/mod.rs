//! A file of a GTA VI archive's tree opened by its table row: a clear row's bytes read through its
//! chunk table on the load worker, under the kind a scan of its start names.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use or_io::container::rpf::{
    open_at, read_rpf9_body, Gta6Mount, GtaViKeys, Rpf9BodyKind, Rpf9Content, Rpf9Place,
    Rpf9ScanError, Rpf9ScanFind, Rpf9ZlibRun, RPF9_SLOT,
};
use or_io::gta6::other_bodies::OtherBody;

use crate::state::document::{DocumentId, HexDocument, MetaDocument, RpfNodeId};
use crate::state::rpf::Rpf9Session;
use crate::state::{document_io, AppState, DocPayload, RpfEntryBinding};

/// Where the worker finds the keys the archive's tables open with.
pub(in crate::state) type Keys = Arc<dyn Fn() -> Result<Arc<GtaViKeys>, String> + Send + Sync>;

/// The most a row opened from the tree inflates to, as for a body opened from a scan's list.
const LIMIT: u64 = 1 << 30;

/// A clear row of the archive whose header is at `base`, read by its table when its path opens,
/// or the body a save into the row left in the tree, which opens in place of what the file holds.
#[derive(Clone)]
struct Row {
    base: u64,
    entry: u32,
    keys: Keys,
    edited: Option<Arc<Vec<u8>>>,
}

type NamedMap = BTreeMap<PathBuf, (PathBuf, RpfEntryBinding)>;

#[derive(Clone, Default)]
pub(in crate::state::rpf) struct TreeOpenCache {
    rows: Arc<Mutex<BTreeMap<PathBuf, Row>>>,
    named: Arc<Mutex<NamedMap>>,
    copies: Arc<Mutex<BTreeMap<PathBuf, PathBuf>>>,
}

fn rows(rpf9: &Rpf9Session) -> MutexGuard<'_, BTreeMap<PathBuf, Row>> {
    rpf9.tree_open
        .rows
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Leave the read the load worker opens `path`, the body of `place`, with: the body `edited` a save into the row left, a ciphered row's decipher, or a clear row's table; a headerless resource's row, whose body starts past the slot at `row_start`, reads as a scan does.
pub(in crate::state) fn leave(
    rpf9: &Rpf9Session,
    path: &Path,
    place: &Rpf9Place,
    row_start: u64,
    keys: impl Fn() -> Result<Arc<GtaViKeys>, String> + Send + Sync + 'static,
    edited: Option<Arc<Vec<u8>>>,
) {
    let row = Row {
        base: place.base,
        entry: place.entry,
        keys: Arc::new(keys),
        edited,
    };
    if row.edited.is_some() {
        crate::state::rpf9_scan::forget_ciphered(rpf9, path);
        rows(rpf9).insert(path.to_path_buf(), row);
    } else if place.ciphered {
        rows(rpf9).remove(path);
        crate::state::rpf9_scan::remember_ciphered(rpf9, path, place.base, place.entry);
    } else if place.offset == row_start {
        crate::state::rpf9_scan::forget_ciphered(rpf9, path);
        rows(rpf9).insert(path.to_path_buf(), row);
    } else {
        // A row whose edit is gone reads what the file holds again.
        crate::state::rpf9_scan::forget_ciphered(rpf9, path);
        rows(rpf9).remove(path);
    }
}

fn named(rpf9: &Rpf9Session) -> MutexGuard<'_, NamedMap> {
    rpf9.tree_open
        .named
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Name the body `path` of the tree row `node` of `parent` as a GTA V entry's document is named: the archive's path joined with the row's path in the tree, its hash name where it has no name.
pub(in crate::state) fn name(state: &AppState, path: &Path, parent: DocumentId, node: RpfNodeId) {
    let Some(doc) = state.document(parent) else {
        return;
    };
    let DocPayload::Rpf(rpf) = &doc.payload else {
        return;
    };
    let Some(inner) = rpf.session.path_of(node) else {
        return;
    };
    let shown = crate::state::tabs::entry_display_path(doc.path.clone(), &inner);
    let row = RpfEntryBinding {
        parent_doc_id: parent,
        entry_id: node,
    };
    named(&state.gta6.rpf9).insert(path.to_path_buf(), (shown, row));
}

/// The path the body at `path` shows once the tree opened it; `None` for any other path.
pub(in crate::state) fn shown(rpf9: &Rpf9Session, path: &Path) -> Option<PathBuf> {
    named(rpf9).get(path).map(|(shown, _)| shown.clone())
}

/// The tree row the body at `path` was opened from, while the tree holding it is open.
pub(in crate::state) fn row_of(state: &AppState, path: &Path) -> Option<RpfEntryBinding> {
    let row = named(&state.gta6.rpf9).get(path).map(|(_, row)| *row)?;
    state.document(row.parent_doc_id).is_some().then_some(row)
}

/// Show every body the tree `tree` opened under the copy `to` it became, in place of the archive `from`.
// The body's own path stays its key: every read, origin and held edit of the body is keyed by it.
pub(in crate::state) fn follow_copy(rpf9: &Rpf9Session, tree: DocumentId, from: &Path, to: &Path) {
    let mut copies = copies(rpf9);
    for (body, (shown, row)) in named(rpf9).iter_mut() {
        if row.parent_doc_id != tree {
            continue;
        }
        if let Ok(inner) = shown.strip_prefix(from) {
            *shown = to.join(inner);
            copies.insert(body.clone(), to.to_path_buf());
        }
    }
}

fn copies(rpf9: &Rpf9Session) -> MutexGuard<'_, BTreeMap<PathBuf, PathBuf>> {
    rpf9.tree_open
        .copies
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The archive file the body at `path` shows under after its tree was saved as a copy.
pub(in crate::state) fn copy_of(rpf9: &Rpf9Session, path: &Path) -> Option<PathBuf> {
    copies(rpf9).get(path).cloned()
}

/// What a row's read gives the views.
// One is made per open, on the load worker, and taken apart at once.
#[allow(clippy::large_enum_variant)]
pub(in crate::state) enum TableRead {
    /// The body a scan of the row's start names, with the bytes the row states.
    Body(Rpf9ScanFind, Vec<u8>),
    /// Bytes whose start no scan names a body of, opened by their head.
    Plain(DocPayload),
}

/// The read of the row the tree left for `path`, whose body is at `offset` of the file at `archive`; `None` for a path no row was left for.
pub(in crate::state) fn read(
    rpf9: &Rpf9Session,
    path: &Path,
    archive: &Path,
    offset: u64,
) -> Option<Result<TableRead, String>> {
    let row = rows(rpf9).get(path).cloned()?;
    if let Some(edited) = &row.edited {
        return Some(read_edited(rpf9, path, archive, offset, edited));
    }
    Some(read_row(rpf9, path, archive, offset, row))
}

/// The body `edited` a save left in the row whose body is at `offset` of `archive`: a headerless
/// resource's loose form read as a loose file is, any other body under the kind the file's start names.
fn read_edited(
    rpf9: &Rpf9Session,
    path: &Path,
    archive: &Path,
    offset: u64,
    edited: &[u8],
) -> Result<TableRead, String> {
    let file = File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    match read_rpf9_body(&file, offset, LIMIT) {
        Ok((find, _)) if is_resource(&find) => {
            let (find, bytes) = read_rpf9_body(std::io::Cursor::new(edited), 0, LIMIT)
                .map_err(|e| e.to_string())?;
            Ok(TableRead::Body(find, bytes))
        }
        Ok((mut find, _)) => {
            let stored = find.stored_len.unwrap_or_default();
            stated(&mut find, stored, edited);
            Ok(TableRead::Body(find, edited.to_vec()))
        }
        Err(_) => Ok(TableRead::Plain(by_head(rpf9, path, edited.to_vec()))),
    }
}

fn read_row(
    rpf9: &Rpf9Session,
    path: &Path,
    archive: &Path,
    offset: u64,
    row: Row,
) -> Result<TableRead, String> {
    let keys = (row.keys)()?;
    let mut file = File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let mount = Gta6Mount {
        base: row.base,
        archive: open_at(&mut file, row.base, &keys).map_err(|e| e.to_string())?,
    };
    let entry = (mount.archive.entries.iter())
        .find(|e| e.index == row.entry)
        .ok_or_else(|| tr!("entry {entry} is not in this table", entry = row.entry))?;
    let scanned = read_rpf9_body(&file, offset, LIMIT);
    // A row that states no sizes, and a resource, whose block map ends it, read as a scan does.
    let resource = scanned.as_ref().is_ok_and(|(find, _)| is_resource(find));
    let Some((stored, real)) = (entry.stored.zip(entry.real)).filter(|_| !resource) else {
        let read = scanned.map(|(find, bytes)| TableRead::Body(find, bytes));
        return read.map_err(|e| e.to_string());
    };
    if real > LIMIT {
        return Err(Rpf9ScanError::InflateLimit {
            offset,
            limit: LIMIT,
        }
        .to_string());
    }
    // ⚠ A scan's read ends at a chunk stored raw with no error; the table states every chunk.
    let bytes = mount
        .read_entry(&mut file, entry)
        .map_err(|e| e.to_string())?;
    Ok(match scanned {
        Ok((mut find, _)) => {
            stated(&mut find, stored, &bytes);
            TableRead::Body(find, bytes)
        }
        Err(_) => TableRead::Plain(by_head(rpf9, path, bytes)),
    })
}

/// Whether `find` is a headerless resource, whose read is its two sections.
fn is_resource(find: &Rpf9ScanFind) -> bool {
    matches!(
        find.kind,
        Rpf9BodyKind::Zlib(Rpf9ZlibRun {
            resource: Some(_),
            ..
        })
    )
}

/// `find` as its row states it: the stored length, and the inflated length of the whole body `bytes`.
fn stated(find: &mut Rpf9ScanFind, stored: u64, bytes: &[u8]) {
    let len = bytes.len() as u64;
    if let Rpf9BodyKind::Zlib(run) = &mut find.kind {
        run.inflated = len;
        // A movie states the whole run's length, which a read cut short of it does not reach.
        if run.content == Rpf9Content::Other {
            if let Some(body @ OtherBody::Gfx) = OtherBody::of(bytes, len) {
                run.content = Rpf9Content::Identified(body);
            }
        }
    }
    find.stored_len = Some(stored);
    find.inflated_len = Some(len);
    find.span = find.span.max(stored.next_multiple_of(RPF9_SLOT));
}

/// `bytes` opened by their head: metadata, text, else its bytes under the reason none reads them.
fn by_head(rpf9: &Rpf9Session, path: &Path, bytes: Vec<u8>) -> DocPayload {
    if bytes.starts_with(b"PSIN") || bytes.starts_with(b"RBF0") {
        return DocPayload::Meta(MetaDocument::from_bytes_with(
            bytes,
            Default::default(),
            rpf9.clone(),
        ));
    }
    if document_io::is_text(&bytes) {
        return crate::state::rpf9_scan::gta6_data_xml::payload(path, bytes);
    }
    let banner = document_io::no_reader(path);
    DocPayload::Hex(HexDocument { bytes, banner })
}

pub(crate) mod bind;

#[cfg(test)]
mod names_tests;

#[cfg(test)]
mod tests {
    use or_io::container::rpf::gta6_chunk_table::entry_chunks;

    use super::*;
    use crate::state::rpf9_scan::{body_path, read_body, scan_origin, View};

    /// One row of each shape of the build opens through the tree's door at the size its table
    /// states: a clear row whose table stores a chunk raw, a clear headerless resource's row, and a
    /// ciphered row. Install-gated: it needs the key snapshot and the build, and skips without them.
    #[test]
    fn a_row_of_each_shape_of_the_build_opens_at_the_size_its_table_states() {
        use crate::state::rpf9_scan::{decipher_entry, rpf9_table};

        const BUILD_ENV: &str = "OPENRAGE_GTA6_BUILD";
        /// A row larger than this is passed over: a big body would inflate for seconds.
        const CAP: u64 = 1 << 20;
        const MAX_DEPTH: usize = 3;
        const MAX_TRIES: usize = 400;

        let gta6 = crate::state::gta6::session::Gta6Session::default();
        let root = std::env::var_os(BUILD_ENV)
            .map(PathBuf::from)
            .filter(|p| p.is_dir());
        let keys = root
            .as_ref()
            .and_then(|_| rpf9_table::keys(&gta6.rpf9).ok());
        let (Some(root), Some(keys)) = (root, keys) else {
            or_test_support::skip_install(
                "gta6 tree row open",
                format_args!("set OPENRAGE_GTA6_KEYS and {BUILD_ENV}"),
            );
            return;
        };
        let mut disks: Vec<PathBuf> = (std::fs::read_dir(&root).into_iter().flatten().flatten())
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("rpf"))
            .collect();
        disks.sort();
        // Still to open: a chunked clear row, a headerless clear row, a ciphered row.
        let mut left = [true; 3];
        let mut tries = 0usize;
        'disks: for disk in disks {
            let Ok(mut file) = File::open(&disk) else {
                continue;
            };
            // Each archive's header offset, mounted only when its turn comes.
            let mut stack = vec![(0u64, 0usize)];
            while let Some((base, depth)) = stack.pop() {
                let Ok(archive) = open_at(&mut file, base, &keys) else {
                    continue;
                };
                let mount = Gta6Mount { base, archive };
                for (at, entry) in mount.archive.entries.iter().enumerate() {
                    if !left.contains(&true) || tries >= MAX_TRIES {
                        break 'disks;
                    }
                    let Some(start) = mount.absolute_start(entry) else {
                        continue;
                    };
                    if mount
                        .entry_begins_archive(&mut file, entry)
                        .unwrap_or(false)
                    {
                        if depth + 1 < MAX_DEPTH {
                            stack.push((start, depth + 1));
                        }
                        continue;
                    }
                    let nested = mount.archive.entry_extra(at).and_then(|x| x.nested);
                    let slot = entry.stored.is_none() && nested.is_some();
                    let size = entry.real.or(nested.map(|n| n.stored_size()));
                    if !size.is_some_and(|s| s > 0 && s <= CAP) {
                        continue;
                    }
                    let ciphered = entry.cipher.is_some();
                    let chunked = !ciphered
                        && entry.stored.is_some()
                        && entry_chunks(&mount.archive, entry.index as usize).is_ok_and(|t| {
                            t.is_some_and(|t| t.len() > 1 && t.iter().any(|c| !c.zlib))
                        });
                    let content = entry.cipher.as_ref().is_some_and(|c| c.cipher_type == 17);
                    let shape = match (ciphered, slot, chunked) {
                        (true, _, _) if content => 2,
                        (false, true, _) => 1,
                        (false, false, true) => 0,
                        _ => continue,
                    };
                    if !left[shape] {
                        continue;
                    }
                    tries += 1;
                    let offset = start + if slot { RPF9_SLOT } else { 0 };
                    let place = Rpf9Place {
                        file: disk.clone(),
                        base: mount.base,
                        offset,
                        entry: entry.index,
                        ciphered,
                    };
                    let path = body_path(&disk, offset, View::Bytes);
                    match shape {
                        0 => {
                            let real = entry.real.expect("a chunked row states its size");
                            let rpf9 = gta6.rpf9.clone();
                            leave(
                                &gta6.rpf9,
                                &path,
                                &place,
                                start,
                                move || rpf9_table::keys(&rpf9),
                                None,
                            );
                            let len = match read(&gta6.rpf9, &path, &disk, offset) {
                                Some(Ok(TableRead::Body(f, _))) if is_resource(&f) => continue,
                                Some(Ok(TableRead::Body(_, bytes))) => Some(bytes.len()),
                                Some(Ok(TableRead::Plain(payload))) => match payload {
                                    DocPayload::Hex(hex) => Some(hex.bytes.len()),
                                    _ => None,
                                },
                                Some(Err(e)) => {
                                    panic!("{}: row {} reads: {e}", disk.display(), entry.index)
                                }
                                None => panic!("the tree left a clear row's read"),
                            };
                            if let Some(len) = len {
                                let at = entry.index;
                                assert_eq!(len as u64, real, "the whole body of row {at}");
                            }
                        }
                        1 => {
                            let rpf9 = gta6.rpf9.clone();
                            leave(
                                &gta6.rpf9,
                                &path,
                                &place,
                                start,
                                move || rpf9_table::keys(&rpf9),
                                None,
                            );
                            assert!(read(&gta6.rpf9, &path, &disk, offset).is_none());
                            if read_body(&gta6, &path, &disk, offset).is_err() {
                                continue;
                            }
                            let stated = nested.map_or(0, |n| n.stored_size());
                            if let Some((find, _)) = scan_origin(&gta6.rpf9, &path) {
                                assert!(
                                    find.stored_len.is_none_or(|s| s + RPF9_SLOT <= stated),
                                    "row {}'s body lies inside the extent its row states",
                                    entry.index
                                );
                            }
                        }
                        _ => {
                            let Ok(bytes) =
                                decipher_entry(&gta6.rpf9, &disk, mount.base, entry.index)
                            else {
                                continue;
                            };
                            if let Some(real) = entry.real {
                                assert_eq!(bytes.len() as u64, real, "row {}", entry.index);
                            }
                        }
                    }
                    // The read works, so the open does.
                    let rpf9 = gta6.rpf9.clone();
                    leave(
                        &gta6.rpf9,
                        &path,
                        &place,
                        start,
                        move || rpf9_table::keys(&rpf9),
                        None,
                    );
                    if let Err(e) = read_body(&gta6, &path, &disk, offset) {
                        panic!("{}: row {} opens: {e}", disk.display(), entry.index);
                    }
                    left[shape] = false;
                }
            }
        }
        if left.contains(&true) {
            or_test_support::skip_install(
                "gta6 tree row open",
                format_args!("no row of the shapes still open {left:?} within {MAX_TRIES} tries"),
            );
        }
    }
}
