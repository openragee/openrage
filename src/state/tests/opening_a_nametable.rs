//! A `.nametable` opens as its own kind, its names one per line, and saves
//! back through the reader's writer.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use or_io::gta5::data::nametable;

use crate::state::{AppState, DocPayload, DocumentId, DocumentKind, LoadingState};

fn open(state: &mut AppState, path: PathBuf) -> DocumentId {
    state.load_file(path);
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.io_queue.load_receiver.is_some() && Instant::now() < deadline {
        state.poll_load_result();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        matches!(state.loading, LoadingState::Idle),
        "the load did not finish: {}",
        state.error_dialog.message
    );
    state.active_document.expect("the .nametable opened")
}

/// The document's lines, or a panic naming what it opened as instead.
fn lines(state: &AppState, doc: DocumentId) -> Vec<String> {
    let doc = state.document(doc).expect("the document");
    assert_eq!(doc.kind(), DocumentKind::NameTable);
    let DocPayload::NameTable(text) = &doc.payload else {
        panic!("opened as {:?}", doc.payload.kind());
    };
    text.text.to_string().lines().map(str::to_owned).collect()
}

fn set_text(state: &mut AppState, doc: DocumentId, text: &str) {
    let doc = state.document_mut(doc).expect("the document");
    let DocPayload::NameTable(table) = &mut doc.payload else {
        panic!("not a name table");
    };
    table.text = ropey::Rope::from_str(text);
    doc.mark_edited();
}

/// The bytes `state` saved to `path`, or the error it reported.
fn save(state: &mut AppState, path: PathBuf) -> Result<Vec<u8>, String> {
    state.clear_error();
    assert!(state.save_active_document_as(path.clone()));
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.io_queue.save_receiver.is_some() && Instant::now() < deadline {
        state.poll_save_result();
        std::thread::sleep(Duration::from_millis(5));
    }
    if !state.error_dialog.message.is_empty() {
        return Err(state.error_dialog.message.clone());
    }
    std::fs::read(&path).map_err(|e| e.to_string())
}

#[test]
fn an_edited_nametable_saves_and_reopens_equal() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let path = dir.path().join("dlctest_amp.dat10.nametable");
    std::fs::write(&path, nametable::write(&["BIFTA", "KALAHARI"])).expect("written");
    let mut state = AppState::new();
    let doc = open(&mut state, path);

    set_text(&mut state, doc, "KALAHARI\nBIFTA\n\nNEW_NAME\n");
    let saved_path = dir.path().join("saved.dat10.nametable");
    let saved = save(&mut state, saved_path.clone()).expect("the save");
    assert_eq!(
        nametable::parse(&saved)
            .expect("the reader reads the save")
            .names,
        ["KALAHARI", "BIFTA", "NEW_NAME"]
    );

    let mut again = AppState::new();
    let reopened = open(&mut again, saved_path);
    assert_eq!(lines(&again, reopened), ["KALAHARI", "BIFTA", "NEW_NAME"]);
}

/// ⚠ The reader skips such an entry, so writing it would lose it on the next open.
#[test]
fn a_line_that_cannot_be_a_name_is_refused_by_name_at_save() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let path = dir.path().join("dlctest_amp.dat10.nametable");
    std::fs::write(&path, nametable::write(&["BIFTA"])).expect("written");
    let mut state = AppState::new();
    let doc = open(&mut state, path);

    set_text(&mut state, doc, "BIFTA\nBAD\tNAME\n");
    let error = save(&mut state, dir.path().join("saved.nametable")).expect_err("refused");
    assert!(
        error.contains("line 2") && error.contains("BAD\\tNAME"),
        "{error}"
    );
    assert!(state.document(doc).expect("doc").dirty);
}
