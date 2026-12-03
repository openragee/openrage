//! A body a scan of a GTA VI archive found leaves it as a file of its own, from rows of the list
//! or Save As, and a resource left as it is stored opens again from that file.

use std::time::{Duration, Instant};

use crate::state::opening_an_rpf9_archive::{
    headerless_rbm, row_at, rows, rpf9_head, said, scanned, settle, written, zlib, CHANGE_SET,
};
use crate::state::{AppState, ToastType};

/// An archive of a headerless RBM resource at 0x1000 and a registration document at 0x2000.
fn archive() -> Vec<u8> {
    let mut bytes = rpf9_head(1, 0x1A0);
    for body in [zlib(&headerless_rbm(0x5000_00E0)), zlib(CHANGE_SET)] {
        bytes.resize(bytes.len().next_multiple_of(0x1000), 0);
        bytes.extend(body);
    }
    bytes
}

/// Wait for the extraction in flight to end.
fn finished(state: &mut AppState) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.bg.extract_jobs.is_running() {
        state.poll_extract_job();
        assert!(Instant::now() < deadline, "the extraction never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn save_as_refuses_a_scanned_body_whose_edits_no_writer_takes_rather_than_drop_them() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let mut state = AppState::new();
    let doc = scanned(&mut state, written(dir.path(), &archive()));
    state.open_scanned_body(doc, row_at(&rows(&state, doc), 0x1000));
    settle(&mut state);
    let body = (state.active_document)
        .filter(|&d| d != doc)
        .unwrap_or_else(|| panic!("the body: {}", state.error_dialog.message));
    // An edit of a view whose body has no writer marks the document and leaves its bytes.
    state.document_mut(body).expect("open").mark_edited();
    state.toasts.clear();
    assert!(!state.save_active_document_as(dir.path().join("copy.rsc")));
    finished(&mut state);
    assert!(said(&state, ToastType::Error, &["would drop them"]));
    assert!(!dir.path().join("copy.rsc").exists());
}
