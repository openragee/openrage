//! An open document's contents as one VFS, so the app can ask a path
//! question that crosses an archive boundary without walking archives itself,
//! and the search of every archive, which reads the file index.
//!
//! ⚠ **The device is built over the archive the session already opened**, not
//! over a path re-read from disk. `RpfEditSession` holds an
//! `Arc<RpfArchive>` per registered archive, which holds the keys that
//! opened it, and that is exactly [`ArchiveDevice`]'s constructor — so the
//! reader here is the same object the explorer is showing, which a second
//! `RpfArchive::open` would quietly break.

use std::collections::HashMap;
use std::sync::Arc;

use or_title::vfs::{is_archive_segment, ArchiveDevice, FolderDevice, GlobResult, Pattern, Vfs};

use super::document::DocumentId;
use super::memory::{hash_table_bytes, vec_bytes};
use super::navigation::Arrival;
use super::rpf_node::RpfNodeBacking;
use super::rpf_session::RpfEditSession;
use super::Selection;

/// The mount an open document's own contents answer to.
pub const DOCUMENT_MOUNT: &str = "doc:";

/// A glob's matches in one document, read from the file index as far as it has walked.
#[derive(Debug, Clone)]
pub struct DeepFind {
    pub pattern: String,
    matches: Vec<String>,
    /// The listing the matches were read from, and how much of it.
    generation: u64,
    read: usize,
    /// The index is still walking this document's files.
    pub indexing: bool,
    /// What the walk could not open or read.
    ///
    /// ⚠ **Empty is a claim, not a default**: matches read past an archive
    /// that would not open look exhaustive while missing everything in it.
    pub warnings: Vec<String>,
}

impl DeepFind {
    fn new(pattern: &str, generation: u64) -> Self {
        Self {
            pattern: pattern.to_string(),
            matches: Vec::new(),
            generation,
            read: 0,
            indexing: false,
            warnings: Vec::new(),
        }
    }

    /// The pattern, the matches and the warnings, each string at its capacity.
    fn held_bytes(&self) -> usize {
        let matches: usize = self.matches.iter().map(String::capacity).sum();
        let warnings: usize = self.warnings.iter().map(String::capacity).sum();
        self.pattern.capacity()
            + vec_bytes(&self.matches)
            + matches
            + vec_bytes(&self.warnings)
            + warnings
    }

    /// Did this find look everywhere the document holds?
    pub fn is_complete(&self) -> bool {
        !self.indexing && self.warnings.is_empty()
    }

    pub fn matches(&self) -> &[String] {
        &self.matches
    }

    /// How many files of the document it has looked at.
    pub fn read(&self) -> usize {
        self.read
    }
}

/// One document's contents behind one mount, ready to be walked.
pub struct Mounted {
    vfs: Vfs,
    /// Does this mount open the archives it lists?
    descends: bool,
}

/// Mount a document's contents.
///
/// `None` when the root is neither an opened archive nor a folder on disk —
/// an unsaved tree built in memory has nothing for a device to read.
pub fn mount_document(session: &RpfEditSession) -> Option<Mounted> {
    let root = session.node(session.root_id())?;
    let mut vfs = Vfs::new();
    let descends = match &root.backing {
        RpfNodeBacking::ArchiveDir { archive_id } => {
            let slot = session.archive(*archive_id)?;
            let device = ArchiveDevice::new(Arc::clone(&slot.archive));
            vfs.mount(DOCUMENT_MOUNT, Arc::new(device));
            true
        }
        RpfNodeBacking::DiskFolder { fs_path, .. } => {
            vfs.mount(DOCUMENT_MOUNT, Arc::new(FolderDevice::new(fs_path.clone())));
            false
        }
        _ => return None,
    };
    Some(Mounted { vfs, descends })
}

/// Run one glob over a mounted document.
///
/// Free rather than a method because it runs on a worker, and nothing on that
/// path may touch app state.
pub fn find(mounted: &Mounted, pattern: &str) -> (GlobResult, Vec<String>) {
    let result = mounted.vfs.glob(pattern);
    let undescended = if mounted.descends {
        Vec::new()
    } else {
        let mut archives: Vec<String> = mounted
            .vfs
            .glob("**/*.rpf")
            .matches
            .into_iter()
            .filter(|path| {
                path.rsplit(['/', '\\'])
                    .next()
                    .is_some_and(is_archive_segment)
            })
            .collect();
        archives.sort();
        archives
    };
    (result, undescended)
}

/// The search of every archive, per document, so two documents each keep their own.
#[derive(Debug, Default)]
pub struct VfsSession {
    found: HashMap<DocumentId, DeepFind>,
    /// The matches selected in the list, by index.
    pub selection: Selection,
}

impl VfsSession {
    /// What is already on screen for this document and pattern, if anything.
    pub fn found_for(&self, doc_id: DocumentId, pattern: &str) -> Option<&DeepFind> {
        self.found.get(&doc_id).filter(|d| d.pattern == pattern)
    }

    pub fn clear(&mut self) {
        self.found.clear();
        self.selection = Selection::default();
    }

    /// What every document's matches hold: each path and each warning.
    pub fn held_bytes(&self) -> usize {
        let finds: usize = self.found.values().map(DeepFind::held_bytes).sum();
        hash_table_bytes::<(DocumentId, DeepFind)>(self.found.capacity()) + finds
    }
}

impl super::AppState {
    /// Read `pattern`'s matches in this document from the file index, as far as its walk has come.
    ///
    /// Called every repaint: only the files the index found since the last call are matched.
    pub fn deep_find_tick(&mut self, doc_id: DocumentId, pattern: &str) {
        self.tick_file_index();
        let root = self.find.file_index.root_of(doc_id);
        let generation = root.map_or(0, |root| root.generation);
        let found = self
            .find
            .deep
            .found
            .entry(doc_id)
            .or_insert_with(|| DeepFind::new(pattern, generation));
        let files = root.map_or(&[][..], |root| &root.listing.files[..]);
        if found.pattern != pattern || found.generation != generation || found.read > files.len() {
            *found = DeepFind::new(pattern, generation);
        }
        if found.read < files.len() {
            let glob = Pattern::new(pattern);
            let fresh = files[found.read..]
                .iter()
                .filter(|path| glob.matches_path(path));
            found
                .matches
                .extend(fresh.map(|path| format!("{DOCUMENT_MOUNT}/{path}")));
            found.read = files.len();
        }
        found.indexing = root.is_some_and(|root| root.is_walking());
        // A listing's warnings arrive whole at the end of its walk, so their count says when to copy them.
        let warnings = root.map_or(&[][..], |root| &root.listing.warnings[..]);
        if found.warnings.len() != warnings.len() {
            found.warnings = warnings.to_vec();
        }
    }

    /// Go to the matches at `rows` of this document's find, then do what `then` says.
    pub fn go_to_deep_find_matches(&mut self, doc_id: DocumentId, rows: &[usize], then: Arrival) {
        let Some(source) = self.document(doc_id).and_then(|doc| doc.path.clone()) else {
            return;
        };
        let Some(found) = self.find.deep.found.get(&doc_id) else {
            return;
        };
        let inners = rows
            .iter()
            .filter_map(|&row| found.matches().get(row))
            .map(|path| inner_path(path).to_string())
            .collect();
        self.walk_to(&source, inners, then);
    }
}

/// A match's path inside the document searched, without the mount it was found through.
pub fn inner_path(path: &str) -> &str {
    path.strip_prefix(DOCUMENT_MOUNT)
        .unwrap_or(path)
        .trim_start_matches('/')
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// Which app files reach this VFS, and which still walk archives around it.
    ///
    /// The RPF reader is shared; what is duplicated is the traversal.
    ///
    /// `state/clip_regions.rs` calls `build_vfs_for_install_with` to fetch a
    /// single table. `state/name_index.rs` mounts the game and walks every entry
    /// for its names, and `state/reference_names.rs` mounts it to read every
    /// `.ytyp` for its interiors. `state/dependencies.rs` mounts it to read what
    /// a row's Uses and Placed by answer from, as `openrage-cli depends` does, and
    /// asks the mount where each file it names sits in the install's tree.
    /// `state/vfs_session.rs` mounts the *open document* over the
    /// `Arc<RpfArchive>` the explorer already holds, so no second open
    /// happens, and resolves the hierarchy's glob into nested archives the tree
    /// has never expanded. `state/expander.rs` lists an archive through
    /// `ArchiveDevice::entries` off the UI thread, and `state/rpf_session.rs`
    /// fills the explorer's tree from that listing: each node takes its entry
    /// index and, for a nested archive, the opened handle. The session reads an
    /// entry's bytes and opens a nested archive the listing could not through
    /// `ArchiveDevice::read_entry` and `ArchiveDevice::open_nested`, and
    /// `state/extract_job.rs` extracts through the same device; an override
    /// slot is the session's own. `state/compare/mod.rs` reads the game's own copy
    /// of a file in the mods overlay through an `ArchiveDevice` over the
    /// install's archive, and `state/compare/archive.rs` lists the entries of two
    /// archives, a nested one among them, and reads each both hold through the
    /// same device. `photo/mod.rs` matches names in an install's archives for the garments
    /// it draws, `state/workbench/dressed.rs` and `state/workbench/dressed/read.rs`
    /// mount the game to dress a ped, `state/workbench/game_collections.rs` mounts it
    /// with every DLC to list the collections a pack may replace, and
    /// `state/workbench/imports.rs` tells an archive segment of a path from a folder.
    #[test]
    fn the_app_still_walks_archives_without_this_vfs() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");

        let mut naming = Vec::new();
        let files = or_test_support::rust_files(&root);
        assert!(
            files.len() > 50,
            "the walk found {} file(s) under src/, which is not the app",
            files.len()
        );

        for file in &files {
            let Ok(text) = std::fs::read_to_string(file) else {
                continue;
            };
            if text.contains("or_title::vfs")
                || text.contains("Vfs::")
                || text.contains("build_vfs_for_install")
                || text.contains("MountedGame")
            {
                naming.push(
                    file.strip_prefix(&root)
                        .unwrap_or(file)
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
        naming.sort();

        eprintln!("\n=== app files that reach the VFS: {naming:?} ===");
        assert_eq!(
            naming,
            vec![
                "photo/mod.rs",
                "state/clip_regions.rs",
                "state/compare/archive.rs",
                "state/compare/mod.rs",
                "state/cutscene/load.rs",
                "state/dependencies.rs",
                "state/expander.rs",
                "state/extract_job.rs",
                "state/name_index.rs",
                "state/reference_names.rs",
                "state/retail.rs",
                "state/rpf/rpf_session.rs",
                "state/tests/the_panel_counts_the_apps_cpu_state.rs",
                "state/vfs_session.rs",
                "state/workbench/dressed/mod.rs",
                "state/workbench/dressed/read.rs",
                "state/workbench/game_collections.rs",
                "state/workbench/imports.rs",
            ],
            "the set of app files using the VFS has changed.\n\n\
             If it **grew**, R19's residue is shrinking and this row should record \
             the new set. If it **shrank to nothing**, the app has stopped using \
             the VFS entirely and the risk R19 names has got worse rather than \
             better."
        );
    }
}
