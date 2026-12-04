//! A GTA VI bound, fragment or dictionary of drawables a scan found opens in the model view, and an
//! effect container it lists is read as a job of the list.

use std::time::{Duration, Instant};

use crate::state::jobs::JobKind;
use crate::state::tests::support::rpf9::{
    le32, row_at, rows, rpf9_head, said, scanned, settle, written, zlib,
};
use crate::state::{AppState, ToastType};

#[test]
fn the_cells_across_a_gta_vi_cell_s_borders_are_found_in_its_scan_as_a_job_and_open() {
    use crate::state::jobs::Outcome;
    use crate::state::tests::support::rpf9::navmesh_cell;
    let cell = |index: u32| {
        let mut v = navmesh_cell();
        v[0xC8..0xCC].copy_from_slice(&le32(index));
        v
    };
    let here = 256 + 512 * 256;
    let mut bytes = rpf9_head(1, 0x1A0);
    let mut offsets = Vec::new();
    // This cell, the cell east of it twice, then one that is no neighbour.
    for body in [cell(here), cell(here + 1), cell(here + 1), cell(here + 7)] {
        bytes.resize(bytes.len().next_multiple_of(0x1000) + 16, 0);
        offsets.push(bytes.len() as u64);
        bytes.extend(zlib(&body));
    }
    let dir = tempfile::tempdir().expect("a scratch directory");
    let mut state = AppState::new();
    let archive = written(dir.path(), &bytes);
    let doc = scanned(&mut state, archive.clone());
    state.open_scanned_body(doc, row_at(&rows(&state, doc), offsets[0]));
    settle(&mut state);
    let opened = (state.active_document)
        .filter(|&d| d != doc)
        .unwrap_or_else(|| panic!("the cell: {}", state.error_dialog.message));
    let path = state
        .document(opened)
        .and_then(|d| d.path.clone())
        .expect("a path");
    let physics = state.gta6.physics.clone();
    let joins = || {
        let m = crate::state::gta6_navmesh::scanned_cell(&physics, &path).expect("the cell");
        let near = crate::state::gta6_navmesh::neighbours(&physics, &path, &m);
        crate::state::gta6_navmesh::join_lines(&m, &near).join("\n")
    };
    let east_unjoined = format!("Cell {}, across the east border, has no body", here + 1);
    assert!(joins().contains(&east_unjoined), "{}", joins());

    // The first body of the east cell, opened by hand, is not the one its neighbours join.
    state.open_scanned_body(doc, row_at(&rows(&state, doc), offsets[1]));
    settle(&mut state);
    let first = (state.active_document)
        .filter(|&d| d != doc && d != opened)
        .unwrap_or_else(|| panic!("the first east body: {}", state.error_dialog.message));
    state.close_document(first);
    assert!(joins().contains(&east_unjoined), "{}", joins());

    let finds: Vec<_> = (rows(&state, doc).into_iter())
        .filter_map(|r| match r {
            crate::state::rpf9_scan::Row::Body(find) => Some(*find),
            _ => None,
        })
        .collect();
    let stopped = or_job::Cancel::new();
    stopped.set();
    let progress = or_job::Progress::new();
    let found =
        crate::state::gta6_navmesh::find_cells(&archive, &finds, &[here + 1], &stopped, &progress);
    assert_eq!(found, Err(None), "a stopped search reads nothing");

    state.find_neighbour_cells(opened);
    let deadline = Instant::now() + Duration::from_secs(30);
    let ended = loop {
        state.poll_jobs();
        let ended = (state.jobs.ended().iter()).find(|j| j.kind == JobKind::NeighbourCells);
        if let Some(ended) = ended {
            break ended.clone();
        }
        assert!(Instant::now() < deadline, "the search never ended");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(
        ended.outcome,
        Outcome::Done(crate::state::jobs::Then::Nothing)
    );
    assert!(ended.said.contains("1 neighbouring cell"), "{}", ended.said);
    settle(&mut state);
    let open = |offset: u64| {
        let name = format!("{offset:#X}.rsc");
        (state.documents.iter()).any(|d| d.path.as_deref().is_some_and(|p| p.ends_with(&name)))
    };
    assert!(open(offsets[2]), "the second body of the east cell opens");
    assert!(!open(offsets[1]) && !open(offsets[3]));
    let said = joins();
    assert!(
        said.contains("No polygon meets one of cell 131329"),
        "{said}"
    );
}

/// An `SGD5` head of one binding layout of `records` records.
fn sgd5_head(records: u8) -> Vec<u8> {
    let mut bytes = vec![0u8; 0x40];
    bytes[..4].copy_from_slice(b"SGD5");
    bytes[0x0C..0x10].copy_from_slice(&le32(1));
    bytes[0x10..0x14].copy_from_slice(&le32(24 + 8 * u32::from(records)));
    bytes[0x1C..0x1E].copy_from_slice(&u16::from(records).to_le_bytes());
    bytes[0x1F] = records;
    bytes
}

#[test]
fn an_effect_container_is_read_as_a_job_with_progress_that_stops_when_asked_and_says_how_it_ended()
{
    use crate::state::jobs::Outcome;
    let mut bytes = rpf9_head(1, 0x1A0);
    bytes.resize(0x1000, 0);
    bytes.extend(sgd5_head(3));
    let dir = tempfile::tempdir().expect("a scratch directory");
    let path = written(dir.path(), &bytes);
    // A long run of zeros after the head, which the container spans to the file's end.
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("reopened");
    file.set_len(256 << 20).expect("a long file");
    drop(file);
    let mut state = AppState::new();
    let doc = scanned(&mut state, path);
    state.open_scanned_body(doc, row_at(&rows(&state, doc), 0x1000));
    assert!(said(&state, ToastType::Info, &["effects", "background"]));
    let job = (state.running_jobs().into_iter())
        .find(|j| j.kind == JobKind::EffectsRead)
        .expect("the read is a row of the job list");
    assert!(job.fraction.is_some(), "the row shows how far it has read");
    state.cancel_job(JobKind::EffectsRead);
    let deadline = Instant::now() + Duration::from_secs(30);
    let ended = loop {
        state.poll_jobs();
        let ended = (state.jobs.ended().iter()).find(|j| j.kind == JobKind::EffectsRead);
        if let Some(ended) = ended {
            break ended.clone();
        }
        assert!(Instant::now() < deadline, "the read never ended");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(
        ended.outcome,
        Outcome::Stopped(crate::state::jobs::Then::Nothing)
    );
    assert!(state
        .running_jobs()
        .iter()
        .all(|j| j.kind != JobKind::EffectsRead));
}
