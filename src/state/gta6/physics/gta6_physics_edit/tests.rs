use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use or_io::container::rpf::{read_rpf9_body, Rpf9Sections};
use or_io::gta6::headerless::read_bound;

use super::*;
use crate::state::opening_a_gta_vi_body::bound_body;
use crate::state::opening_an_rpf9_archive::{
    row_at, rows, rpf9_head, scanned, settle, written, zlib,
};
/// The sphere child's centre, and where its record lies in the body.
const CENTRE: [f32; 3] = [0.25, -0.5, 1.0];
const CHILD_AT: usize = 0x180;
/// The sphere child's material id, its low word at +0x4C and its high word at +0x5C.
const MATERIAL: u64 = 0x7_0002_1234;

fn put(v: &mut [u8], at: usize, bytes: &[u8]) {
    v[at..at + bytes.len()].copy_from_slice(bytes);
}

fn floats(v: &mut [u8], at: usize, xs: &[f32]) {
    for (i, x) in xs.iter().enumerate() {
        put(v, at + 4 * i, &x.to_le_bytes());
    }
}

/// The bound body whose one child is a sphere of radius 0.5 about [`CENTRE`].
fn sphere_body() -> Vec<u8> {
    let mut v = bound_body();
    // Up to the block map at 0x3E0, which stays.
    v[CHILD_AT..0x3E0].fill(0);
    let at = CHILD_AT;
    floats(&mut v, at + 0x14, &[0.5]);
    floats(&mut v, at + 0x20, &CENTRE.map(|c| c + 0.5));
    floats(&mut v, at + 0x2C, &[0.5]);
    floats(&mut v, at + 0x30, &CENTRE.map(|c| c - 0.5));
    floats(&mut v, at + 0x40, &CENTRE);
    put(&mut v, at + 0x4C, &(MATERIAL as u32).to_le_bytes());
    put(&mut v, at + 0x5C, &((MATERIAL >> 32) as u32).to_le_bytes());
    v
}

/// The body opened from a scanned archive that holds it at 0x1010.
fn opened_body(dir: &Path, body: &[u8]) -> (AppState, DocumentId) {
    let mut bytes = rpf9_head(1, 0x1A0);
    bytes.resize(0x1010, 0);
    bytes.extend(zlib(body));
    let mut state = AppState::new();
    let archive = scanned(&mut state, written(dir, &bytes));
    state.open_scanned_body(archive, row_at(&rows(&state, archive), 0x1010));
    settle(&mut state);
    let doc = (state.active_document)
        .filter(|&d| d != archive)
        .unwrap_or_else(|| panic!("the body: {}", state.error_dialog.message));
    (state, doc)
}

fn finished(state: &mut AppState) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.bg.extract_jobs.is_running() {
        state.poll_extract_job();
        assert!(Instant::now() < deadline, "the save never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The virtual section a read at offset 0 of the file at `path` returns.
fn read_back(path: &Path) -> Vec<u8> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let (find, read) = read_rpf9_body(Cursor::new(bytes), 0, u64::MAX).expect("it reads");
    Rpf9Sections::of(&find, &read)
        .expect("a resource")
        .virtual_section
}

/// `doc` saved as `name` in `dir`, once the save has ended.
fn saved(state: &mut AppState, dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    assert!(state.save_active_document_as(path.clone()));
    finished(state);
    let said: Vec<_> = state.toasts.iter().map(|t| t.message.clone()).collect();
    assert!(path.exists(), "{said:?} {}", state.error_dialog.message);
    path
}

fn bound_of(state: &AppState, doc: DocumentId) -> &Bound {
    match state.document(doc).map(|d| &d.payload) {
        Some(DocPayload::Gta6Drawable(r)) => match &**r {
            Resource::Bound(b) => b,
            other => panic!("a bound, not {other:?}"),
        },
        _ => panic!("a GTA VI body"),
    }
}

/// The sphere child's material id and radius.
fn sphere(state: &AppState, doc: DocumentId) -> (Option<u64>, f32) {
    let child = &bound_of(state, doc).children[0];
    match child.bound {
        Some(Ok(ChildBound::Sphere { radius, .. })) => (child.material_id, radius),
        ref other => panic!("a sphere, not {other:?}"),
    }
}

#[test]
fn a_primitive_child_s_key_and_radius_undo_and_save_in_place() {
    let _serial = crate::ui::theme::serial();
    let dir = tempfile::tempdir().expect("a scratch directory");
    let (mut state, doc) = opened_body(dir.path(), &sphere_body());
    assert_eq!(sphere(&state, doc), (Some(MATERIAL), 0.5));
    let copy = read_back(&saved(&mut state, dir.path(), "copy.rsc"));

    let key = 0x0055;
    let keyed = (MATERIAL & !0x7FFF) | key;
    let edit = BoundEdit::ChildKey {
        child: 0,
        key: key as u16,
    };
    state
        .edit_gta6_bound(doc, edit)
        .expect("a primitive child's key");
    let radius = BoundEdit::Dimensions {
        child: 0,
        values: vec![0.75],
    };
    state
        .edit_gta6_bound(doc, radius)
        .expect("a sphere's radius");
    // Refused, changing nothing: a sphere has one dimension, a length is not negative, and a key
    // is fifteen bits.
    for refused in [
        BoundEdit::Dimensions {
            child: 0,
            values: vec![0.75, 1.0],
        },
        BoundEdit::Dimensions {
            child: 0,
            values: vec![-1.0],
        },
        BoundEdit::ChildKey {
            child: 0,
            key: 0x8000,
        },
    ] {
        assert!(state.edit_gta6_bound(doc, refused).is_err());
    }
    assert_eq!(sphere(&state, doc), (Some(keyed), 0.75));
    assert!(state.undo().is_some());
    assert_eq!(sphere(&state, doc), (Some(keyed), 0.5));
    assert!(state.redo().is_some());

    let written = read_back(&saved(&mut state, dir.path(), "saved.rsc"));
    assert_eq!(written.len(), copy.len());
    let read = read_bound(&written).expect("the saved bound reads");
    assert_eq!(read.children[0].material_id, Some(keyed));
    assert!(
        matches!(read.children[0].bound, Some(Ok(ChildBound::Sphere { centre, radius })) if centre == CENTRE && radius == 0.75),
        "{:?}",
        read.children[0].bound
    );
    // Only the sphere's record moved.
    let record = CHILD_AT..CHILD_AT + 0x70;
    let moved = (0..copy.len()).filter(|i| copy[*i] != written[*i]);
    assert!(
        moved.clone().all(|i| record.contains(&i)),
        "{:?}",
        moved.collect::<Vec<_>>()
    );
}
