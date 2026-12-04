//! Extractions run to their end, and what they left on disk.

use crate::state::extract_planning::Counting;
use crate::state::tests::support::archives::{archive, opened};
use crate::state::tests::support::resources::node_at;
use crate::state::{AppState, DocumentId, RpfNodeId};
use std::path::Path;
use std::time::{Duration, Instant};

/// `sub` holds two archives the tree lists and has not opened, and the loose `more`.
pub(crate) fn sub_of_unopened_archives(
    dir: &std::path::Path,
    more: &[(&str, Vec<u8>)],
) -> (AppState, DocumentId, RpfNodeId) {
    let sub = dir.join("mods").join("sub");
    std::fs::create_dir_all(&sub).expect("the folders");
    for (name, bytes) in more {
        std::fs::write(sub.join(name), bytes).expect("a file");
    }
    std::fs::write(sub.join("x.rpf"), archive(&[("a.txt", b"a")])).expect("x.rpf");
    let y = archive(&[("data/b.txt", b"b")]);
    std::fs::write(sub.join("y.rpf"), y).expect("y.rpf");
    let mut state = AppState::new();
    let doc = opened(&mut state, &dir.join("mods"));
    node_at(&mut state, doc, "sub/y.rpf");
    let row = node_at(&mut state, doc, "sub");
    (state, doc, row)
}

/// The counts under `row` once the click on Count types has opened the rows under it, asked as the menu asks, every frame.
pub(crate) fn counted(
    state: &mut AppState,
    doc: DocumentId,
    row: RpfNodeId,
) -> Vec<(String, usize)> {
    state.count_types_under(doc, row);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let (census, counting) = state.census_of(doc, row);
        if matches!(counting, Counting::Idle { .. }) {
            return census;
        }
        assert!(std::time::Instant::now() < until, "the rows never opened");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// Drive the per-frame tick until the worker's report has landed.
///
/// ⚠ Deliberately `poll_extract_job` rather than a test-only wait: the tick is
/// where a result is supposed to arrive, so a job that finishes and never
/// reaches it hangs here rather than passing.
pub(crate) fn run_to_completion(state: &mut AppState) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.bg.extract_jobs.is_running() {
        state.poll_extract_job();
        if Instant::now() > deadline {
            panic!("the extraction never reported through the per-frame tick");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub(crate) fn files_under(dir: &Path) -> Vec<String> {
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
