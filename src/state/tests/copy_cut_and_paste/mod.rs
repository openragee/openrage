//! Copy, cut and paste: files between archives and folders and with Explorer.
//!
//! ⚠ The system clipboard is the desktop's, so every test reads and writes
//! `platform::clipboard::fake` instead.

mod fields;
mod files;
mod records;

use std::path::Path;

use crate::state::tests::support::archives::opened;
use crate::state::tests::support::files_view::{forget_offered, names_under};
use crate::state::{AppState, DocPayload, DocumentId, RpfNodeId};

/// `files` written into a new folder `mods` under `root`, opened with Open Folder.
fn folder_of(root: &Path, files: &[(&str, Vec<u8>)]) -> (AppState, DocumentId) {
    let folder = root.join("mods");
    std::fs::create_dir_all(&folder).expect("the folder");
    for (name, bytes) in files {
        let path = folder.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the file's folder");
        }
        std::fs::write(path, bytes).expect("a file");
    }
    let mut state = AppState::new();
    let doc = opened(&mut state, &folder);
    (state, doc)
}
