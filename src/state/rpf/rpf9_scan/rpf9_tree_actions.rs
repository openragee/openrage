//! What a GTA VI archive's row gives the tree's verbs that its name does not: the hash its table
//! names it by, and the preview tab its body opens in through the read its open asks for.

use std::path::Path;
use std::sync::Arc;

use or_io::container::rpf::{Rpf9Kind, Rpf9Place};

use super::{body_path, rpf9_table, View};
use crate::state::document::{DocumentId, RpfNodeId};
use crate::state::files_view::name_hash;
use crate::state::rpf_archive_open::tree_open;
use crate::state::rpf_session::RpfEditSession;
use crate::state::{
    AppState, ArchiveSource, DocPayload, DocumentKind, RpfNodeBacking, RpfSessionNode,
};

/// What Copy hash gives for `node`: a GTA VI row's path hash in the `0x` form the filter finds it by, else its name's hash.
pub(crate) fn copied_hash(session: &RpfEditSession, node: &RpfSessionNode) -> String {
    match gta6_hash(session, node) {
        Some(hash) => format!("0x{hash:016x}"),
        None => format!("0x{:08X}", name_hash(&node.name)),
    }
}

/// The path hash a GTA VI archive's table names `node` by; `None` for a row of any other archive.
fn gta6_hash(session: &RpfEditSession, node: &RpfSessionNode) -> Option<u64> {
    let (archive_id, entry_index) = match &node.backing {
        RpfNodeBacking::ArchiveFile {
            archive_id,
            entry_index,
            ..
        } => (*archive_id, *entry_index),
        RpfNodeBacking::Archive {
            source:
                ArchiveSource::Nested {
                    parent_archive_id,
                    parent_entry_index,
                    ..
                },
            ..
        } => (*parent_archive_id, *parent_entry_index),
        _ => return None,
    };
    let archive = &session.archive(archive_id)?.archive;
    Some(archive.rpf9_row(entry_index)?.name64)
}

/// The body a save into a row left there.
type Edited = Option<Arc<Vec<u8>>>;

/// Where the GTA VI file row `node`'s open reads its body: its place, its row's start, its kind,
/// and the body a save into the row left there.
fn gta6_body(
    state: &AppState,
    doc: DocumentId,
    node: RpfNodeId,
) -> Option<(Rpf9Place, u64, Option<Rpf9Kind>, Edited)> {
    let DocPayload::Rpf(rpf) = &state.document(doc)?.payload else {
        return None;
    };
    let RpfNodeBacking::ArchiveFile {
        archive_id,
        entry_index,
        override_bytes,
    } = &rpf.session.node(node)?.backing
    else {
        return None;
    };
    let archive = &rpf.session.archive(*archive_id)?.archive;
    let place = archive.rpf9_place(*entry_index)?;
    let row_start = place.base + archive.binary_entry(*entry_index)?.file_offset;
    let kind = archive.rpf9_kind(*entry_index);
    Some((place, row_start, kind, override_bytes.clone()))
}

impl AppState {
    /// Open a GTA VI file row in the preview tab by the read its open leaves the load worker, where the workspace shows its kind; `false` for any other row.
    pub(crate) fn preview_gta6_row(&mut self, doc: DocumentId, node: RpfNodeId) -> bool {
        let Some((place, row_start, kind, edited)) = gta6_body(self, doc, node) else {
            return false;
        };
        // The row's kind stands for the extension a GTA V row's name gives its preview; the
        // Windows (`y`-prefixed) form is what `DocumentKind::from_path` recognises.
        let shown = (kind.and_then(|k| k.extension_pc()))
            .and_then(|ext| DocumentKind::from_path(Path::new(&format!("row.{ext}"))));
        if shown.is_some_and(|kind| self.active_workspace.handles_kind(kind)) {
            let path = body_path(&place.file, place.offset, View::Bytes);
            let rpf9 = self.gta6.rpf9.clone();
            tree_open::leave(
                &self.gta6.rpf9,
                &path,
                &place,
                row_start,
                move || rpf9_table::keys(&rpf9),
                edited,
            );
            tree_open::name(self, &path, doc, node);
            self.open_scanned_path(path, true);
        }
        true
    }

    /// Keep the GTA VI row `node`'s preview tab past the next single click, as opening the row asks.
    // ponytail: a preview opened while it is still loading stays the preview tab; keep it once it
    // arrives if that shows.
    pub(crate) fn keep_gta6_preview(&mut self, doc: DocumentId, node: RpfNodeId) {
        let Some((place, ..)) = gta6_body(self, doc, node) else {
            return;
        };
        let path = body_path(&place.file, place.offset, View::Bytes);
        if let Some(id) = self.document_holding(&path, None) {
            self.keep_tab(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::path::PathBuf;
    use std::sync::Arc;

    use or_io::container::rpf::{Gta6Context, Gta6Mount, GtaViKeys, NameResolver};
    use or_io::container::RpfArchive;

    use super::*;
    use crate::state::rpf_session::RpfDocument;

    use crate::state::rpf_archive_open::gta6_session::{self, Reading};

    /// Archives opened through [`showing`] while this is held are read with `keys` and `names`.
    fn reading_with(keys: Arc<GtaViKeys>, names: NameResolver) -> Reading {
        gta6_session::hold(Gta6Context {
            keys,
            names: Arc::new(names),
        })
    }

    /// Copy hash gives the hash the table states for every row of a few of the build's smallest
    /// archives, named or not. Install-gated: it needs the key snapshot and the build.
    #[test]
    fn copy_hash_gives_the_table_hash_of_every_row_of_the_builds_smallest_archives() {
        const BUILD_ENV: &str = "OPENRAGE_GTA6_BUILD";
        const WHAT: &str = "gta6 tree copy hash";
        const ARCHIVES: usize = 4;
        let build = (std::env::var_os(BUILD_ENV).map(PathBuf::from)).filter(|p| p.is_dir());
        let keys_set =
            std::env::var_os("OPENRAGE_GTA6_KEYS").is_some_and(|p| Path::new(&p).exists());
        let keys = (build.as_ref().filter(|_| keys_set))
            .and_then(|_| GtaViKeys::for_install(or_title::config::config_dir().as_deref()).ok())
            .flatten();
        let (Some(build), Some(keys)) = (build, keys) else {
            let why = format_args!("set OPENRAGE_GTA6_KEYS and {BUILD_ENV}");
            or_test_support::skip_install(WHAT, why);
            return;
        };
        let _serial = crate::ui::theme::serial();
        let keys = Arc::new(keys);
        let names = Arc::unwrap_or_clone(rpf9_table::resolver());
        let _reading = reading_with(Arc::clone(&keys), names);
        let mut archives: Vec<(u64, PathBuf)> = (std::fs::read_dir(&build).into_iter().flatten())
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("rpf"))
            .filter_map(|p| Some((std::fs::metadata(&p).ok()?.len(), p)))
            .collect();
        archives.sort();
        // Names are game-derived, so a row that differs is reported by its archive's file and index.
        let (mut compared, mut named, mut differ) = (0usize, 0usize, Vec::new());
        for (_, path) in archives.iter().take(ARCHIVES) {
            let crypto = gta6_session::crypto();
            let Ok(tree) = (RpfArchive::open_with(path, crypto).map_err(|e| e.to_string()))
                .and_then(RpfDocument::new)
            else {
                continue;
            };
            let mut file = File::open(path).expect("the archive");
            let mount = Gta6Mount::open_root(&mut file, &keys).expect("its table opens");
            // Each row's start in the archive names its entry, where no two rows share it.
            let mut by_start: std::collections::HashMap<u64, Vec<u64>> = Default::default();
            for entry in &mount.archive.entries {
                if let Some(start) = entry.start.filter(|&s| s != 0) {
                    by_start.entry(start).or_default().push(entry.name64);
                }
            }
            let session = &tree.session;
            let RpfNodeBacking::ArchiveDir { archive_id } =
                &session.node(session.root_id()).expect("a root").backing
            else {
                continue;
            };
            let top = *archive_id;
            let archive = &session.archive(top).expect("the top archive").archive;
            for id in session.all_nodes() {
                let node = session.node(id).expect("a row");
                let index = match &node.backing {
                    RpfNodeBacking::ArchiveFile {
                        archive_id,
                        entry_index,
                        ..
                    } if *archive_id == top => *entry_index,
                    RpfNodeBacking::Archive {
                        source:
                            ArchiveSource::Nested {
                                parent_archive_id,
                                parent_entry_index,
                                ..
                            },
                        ..
                    } if *parent_archive_id == top => *parent_entry_index,
                    _ => continue,
                };
                let start = archive.binary_entry(index).map_or(0, |e| e.file_offset);
                let Some([stated]) = by_start.get(&start).map(Vec::as_slice) else {
                    continue;
                };
                compared += 1;
                named += usize::from(!node.name.starts_with("hash_"));
                let copied = copied_hash(session, node);
                if copied != format!("0x{stated:016x}") {
                    let file = crate::state::jobs::file_name(path);
                    differ.push(format!("{file} entry {index}"));
                }
            }
        }
        if compared == 0 {
            or_test_support::skip_install(WHAT, format_args!("no row of {BUILD_ENV} compared"));
            return;
        }
        let shown = &differ[..differ.len().min(10)];
        let what = format!("{} of {compared} rows ({named} named)", differ.len());
        assert!(differ.is_empty(), "{what} copy another hash: {shown:?}");
    }
}
