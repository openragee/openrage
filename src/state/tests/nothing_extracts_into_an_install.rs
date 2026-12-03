//! The edit gate stands in front of an extraction, and one job model runs both.
//!
//! Extraction is the one write in the editor whose target a user aims
//! freely: every other one lands on a document's own path or inside an archive
//! already open. A folder picker will happily point at `<install>/x64/`, so the
//! gate has to be asked about the **destination**.
//!
//! ⚠ An extractor that writes nothing at all satisfies every assertion about a
//! refusal. So each case below runs the *same* call with the *same* fixture and
//! varies only where it points, and the permitted case asserts the bytes that
//! landed. A no-op implementation fails the first half; an ungated one fails
//! the second.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use or_io::container::rpf::BodyForm;

use crate::state::document::{Document, DocumentId, RpfNodeId};
use crate::state::extract_job::{ExtractStart, TypeFilter};
use crate::state::prefs::EditMode;
use crate::state::rpf_session::{RpfDocument, RpfEditSession};
use crate::state::{AppState, DocPayload, RetailEditDecision};

/// An install as far as [`classify`](super::retail::classify) is concerned: a
/// directory with a game executable in it.
fn fake_install(root: &Path) -> PathBuf {
    let install = root.join("GTAV");
    std::fs::create_dir_all(install.join("x64")).expect("install dirs");
    std::fs::write(install.join("gta5.exe"), b"an install marker").expect("marker");
    install
}

fn state_holding_two_entries() -> (AppState, DocumentId, RpfNodeId) {
    let mut state = AppState::new();
    state.documents.clear();
    state.active_document = None;
    state.prompts.retail_edit_session_allow = false;

    let mut session = RpfEditSession::empty();
    let root = session.root_id();
    session
        .add_file_copy(root, "a.ytd", b"one".to_vec())
        .expect("a.ytd");
    let models = session.add_folder(root, "models").expect("models");
    session
        .add_file_copy(models, "b.ydr", b"two".to_vec())
        .expect("b.ydr");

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

/// Drive the per-frame tick until the worker's report has landed.
///
/// ⚠ Deliberately `poll_extract_job` rather than a test-only wait: the tick is
/// where a result is supposed to arrive, so a job that finishes and never
/// reaches it hangs here rather than passing.
pub(in crate::state) fn run_to_completion(state: &mut AppState) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.bg.extract_jobs.is_running() {
        state.poll_extract_job();
        if Instant::now() > deadline {
            panic!("the extraction never reported through the per-frame tick");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub(in crate::state) fn files_under(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(rel) = path.strip_prefix(dir) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn a_destination_outside_an_install_extracts_and_one_inside_it_does_not() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let install = fake_install(tmp.path());
    let (mut state, doc_id, root) = state_holding_two_entries();
    state.prefs.edit_mode = EditMode::ReadOnly;

    // The control. Everything after this compares against a call that is
    // identical but for its destination.
    let outside = tmp.path().join("elsewhere");
    let started = state.extract_rpf_node(
        doc_id,
        root,
        outside.clone(),
        BodyForm::Decoded,
        TypeFilter::All,
    );
    assert_eq!(
        started,
        ExtractStart::Started { planned: 2 },
        "the fixture holds two entries; a run that planned none would make \
         every assertion below vacuous"
    );
    run_to_completion(&mut state);
    assert_eq!(
        files_under(&outside),
        vec!["a.ytd".to_string(), "models/b.ydr".to_string()],
        "the permitted extraction has to actually write, or a refusal proves \
         nothing"
    );
    assert_eq!(
        std::fs::read(outside.join("models/b.ydr")).expect("b.ydr"),
        b"two",
        "and write the entry's own bytes"
    );

    // ⚠ The same call, pointed inside the game as shipped.
    let refused = install.join("x64").join("extracted");
    let outcome = state.extract_rpf_node(
        doc_id,
        root,
        refused.clone(),
        BodyForm::Decoded,
        TypeFilter::All,
    );
    assert_eq!(
        outcome,
        ExtractStart::Refused,
        "`{}` is inside an install and the mode is read-only",
        refused.display()
    );
    assert!(
        !state.bg.extract_jobs.is_running(),
        "a refused extraction must not have spawned a worker"
    );
    assert!(
        !refused.exists(),
        "the refusal still created the destination directory, so an extraction \
         refused after the `create_dir_all` would leave litter inside the install"
    );
    assert_eq!(
        files_under(&install),
        vec!["gta5.exe".to_string()],
        "the install gained a file from an extraction the gate refused"
    );
}

/// ⚠ Declining writes nothing, and leaves the gate where it was.
#[test]
fn declining_a_shipped_destination_writes_nothing_and_grants_nothing() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let install = fake_install(tmp.path());
    let (mut state, doc_id, root) = state_holding_two_entries();
    state.prefs.edit_mode = EditMode::Everything;

    let dest = install.join("x64").join("extracted");
    assert_eq!(
        state.extract_rpf_node(
            doc_id,
            root,
            dest.clone(),
            BodyForm::Decoded,
            TypeFilter::All
        ),
        ExtractStart::AwaitingConfirmation
    );
    state.apply_pending_retail_edit(RetailEditDecision::No);
    assert!(!state.bg.extract_jobs.is_running());
    assert!(!dest.exists());
    assert!(
        !state.prompts.retail_edit_session_allow,
        "declining must not widen the gate for the rest of the session"
    );
}
