//! The kind a GTA VI tree's row states, for the document opened from that row.

use crate::state::{AppState, DocPayload, DocumentId};

impl AppState {
    /// The kind in words of the tree row `doc_id` was opened from; `None` for a document no row opened.
    pub(crate) fn tree_row_kind(&self, doc_id: DocumentId) -> Option<String> {
        let path = self.document(doc_id)?.path.as_deref()?;
        let row = crate::state::rpf_archive_open::tree_open::row_of(self, path)?;
        let DocPayload::Rpf(rpf) = &self.document(row.parent_doc_id)?.payload else {
            return None;
        };
        let node = rpf.session.node(row.entry_id)?;
        Some(crate::state::files_view::kind_in_words(&rpf.session, node))
    }
}
