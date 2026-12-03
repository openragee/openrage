//! New file, New folder and Copy into archive add to the folder or archive the row
//! shows: into a folder on disk at once, into an archive once a save writes it.

use std::path::Path;

use crate::state::{AppState, DocumentId, DocumentKind};

/// `folder` opened with Open Folder, and its document.
pub(in crate::state) fn opened(state: &mut AppState, folder: &Path) -> DocumentId {
    state.open_folder(folder.to_path_buf());
    state
        .documents
        .iter()
        .find(|d| d.kind() == DocumentKind::Folder)
        .expect("the folder's tree")
        .id
}
