//! An export writes OpenRage's canonical form, and asks first where that
//! alters the bytes of the file as it stands.
//!
//! ⚠ Each case exports the same tables and varies only the answer, so an
//! export that ignored the answer, or wrote nothing, fails one of them.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use or_io::container::rpf::BodyForm;
use or_io::gta5::text::Gxt2;
use or_io::gta5::File as _;

use crate::state::document::{Document, DocumentId, RpfNodeId};
use crate::state::extract_job::{ExtractStart, TypeFilter};
use crate::state::prefs::{EditMode, ExportFixes};
use crate::state::rpf_session::{RpfDocument, RpfEditSession};
use crate::state::{AppState, DocPayload};

/// A table as OpenRage writes it.
fn canonical_gxt2() -> Vec<u8> {
    let mut table = Gxt2::new();
    table.insert_key("HELLO", "hi");
    table.to_bytes().expect("a one-string table writes")
}

/// The same table with four bytes after its strings, which a reader skips and
/// a save does not write.
fn altered_gxt2() -> Vec<u8> {
    [canonical_gxt2(), vec![0; 4]].concat()
}

fn state_holding(files: &[(&str, Vec<u8>)]) -> (AppState, DocumentId, RpfNodeId) {
    let mut state = AppState::new();
    state.documents.clear();
    state.active_document = None;
    state.prefs.edit_mode = EditMode::ReadOnly;
    state.prefs.export_fixes = ExportFixes::Ask;

    let mut session = RpfEditSession::empty();
    let root = session.root_id();
    for (name, bytes) in files {
        session
            .add_file_copy(root, name, bytes.clone())
            .expect("a file the test just named");
    }
    let doc_id = state.alloc_doc_id();
    let mut doc = Document::new(
        doc_id,
        Some(PathBuf::from("fixture.rpf")),
        DocPayload::Rpf(RpfDocument {
            session,
            expanded: Default::default(),
            focused_node: None,
            tree_kind: Default::default(),
            entry_documents: Default::default(),
        }),
    );
    doc.dirty = false;
    state.documents.push(doc);
    (state, doc_id, root)
}

fn run_to_completion(state: &mut AppState) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.bg.extract_jobs.is_running() {
        state.poll_extract_job();
        assert!(Instant::now() < deadline, "the extraction never reported");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn export(state: &mut AppState, doc: DocumentId, root: RpfNodeId, dest: &Path) -> ExtractStart {
    state.extract_rpf_node(
        doc,
        root,
        dest.to_path_buf(),
        BodyForm::Decoded,
        TypeFilter::All,
    )
}

#[test]
fn declining_the_fixes_writes_the_original_bytes() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (mut state, doc, root) = state_holding(&[("b.gxt2", altered_gxt2())]);
    let dest = tmp.path().join("out");
    export(&mut state, doc, root, &dest);
    state.apply_export_fixes(false, false);
    assert!(state.prompts.export_fixes.is_none());
    run_to_completion(&mut state);
    assert_eq!(
        std::fs::read(dest.join("b.gxt2")).expect("b.gxt2"),
        altered_gxt2()
    );
    assert_eq!(state.prefs.export_fixes, ExportFixes::Ask, "not remembered");
}
