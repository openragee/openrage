//! GTA VI archives and bodies built by hand, and the scan that opens them.

use crate::state::rpf9_scan::Row;
use crate::state::{AppState, DocPayload, DocumentId, ToastType};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The virtual section of a GTA VI bound: a composite of one geometry child, placed 10 m along X,
/// that holds a triangle of 1 m legs and a capsule.
pub(crate) fn bound_body() -> Vec<u8> {
    const V: u64 = 0x5000_0000;
    let mut v = vec![0u8; 0x400];
    let put =
        |v: &mut Vec<u8>, at: usize, bytes: &[u8]| v[at..at + bytes.len()].copy_from_slice(bytes);
    let floats = |v: &mut Vec<u8>, at: usize, xs: &[f32]| {
        for (i, x) in xs.iter().enumerate() {
            put(v, at + 4 * i, &x.to_le_bytes());
        }
    };
    // The block map at 0x3E0, its 24 bytes inside the section: one virtual block.
    put(&mut v, 0x08, &(V + 0x3E0).to_le_bytes());
    v[0x3E8] = 1;
    // The composite: type 6, its radius, box and centroid, one child.
    v[0x10] = 6;
    v[0x11] = 1;
    floats(&mut v, 0x14, &[20.0]);
    floats(&mut v, 0x20, &[11.0, 1.0, 1.0, 0.005]);
    floats(&mut v, 0x30, &[-1.0, -1.0, -1.0]);
    put(&mut v, 0x3C, &1u32.to_le_bytes());
    floats(&mut v, 0x40, &[5.0, 0.5, 0.5]);
    put(&mut v, 0x70, &(V + 0x100).to_le_bytes());
    put(&mut v, 0x78, &(V + 0x110).to_le_bytes());
    put(&mut v, 0x80, &(V + 0x110).to_le_bytes());
    put(&mut v, 0x98, &[1, 0, 1, 0]);
    put(&mut v, 0x100, &(V + 0x180).to_le_bytes());
    // Its matrix: the three axes, then the origin.
    floats(&mut v, 0x110, &[1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    floats(&mut v, 0x130, &[0.0, 0.0, 1.0, 0.0, 10.0, 0.0, 0.0, 0.0]);
    // The geometry child at 0x180: type 5, its box, quantised vertices and two primitives.
    let g = 0x180;
    v[g + 0x10] = 5;
    floats(&mut v, g + 0x20, &[1.0, 1.0, 1.0]);
    put(&mut v, g + 0x88, &(V + 0x2E0).to_le_bytes());
    floats(&mut v, g + 0x90, &[0.001, 0.001, 0.001]);
    put(&mut v, g + 0xB0, &(V + 0x300).to_le_bytes());
    put(&mut v, g + 0xD0, &3u32.to_le_bytes());
    put(&mut v, g + 0xD4, &2u32.to_le_bytes());
    let mut triangle = [0u8; 16];
    triangle[..3].fill(0xFF);
    triangle[4..10].copy_from_slice(&[0, 0, 1, 0, 2, 0]);
    triangle[10..].fill(0xFF);
    put(&mut v, 0x2E0, &triangle);
    let mut capsule = [0u8; 16];
    capsule[3] = 2;
    capsule[4..8].copy_from_slice(&0.25f32.to_le_bytes());
    capsule[8] = 1;
    capsule[10..].fill(0xFF);
    put(&mut v, 0x2F0, &capsule);
    for (i, q) in [[0i16, 0, 0], [1000, 0, 0], [0, 1000, 0]]
        .iter()
        .enumerate()
    {
        for (a, x) in q.iter().enumerate() {
            put(&mut v, 0x300 + 6 * i + 2 * a, &x.to_le_bytes());
        }
    }
    v
}

pub(crate) fn le32(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

/// An RPF9 head of layout 4 that holds every measured rule, and its table, `toc_end` bytes in
/// all; parts A to C take the first 0x190.
pub(crate) fn rpf9_head(entries: u32, toc_end: u32) -> Vec<u8> {
    let mut bytes = vec![0x5Au8; toc_end as usize];
    bytes[..0x40].fill(0);
    bytes[..4].copy_from_slice(b"9FPR");
    bytes[0x04..0x08].copy_from_slice(&le32(toc_end));
    bytes[0x08..0x0C].copy_from_slice(&le32(toc_end - (entries * 9).next_multiple_of(16)));
    bytes[0x0C..0x10].copy_from_slice(&le32(0x40));
    bytes[0x1C..0x20].copy_from_slice(&le32(0x150));
    bytes[0x22..0x24].copy_from_slice(&1u16.to_le_bytes());
    bytes[0x24..0x28].copy_from_slice(&le32(entries));
    bytes[0x30..0x34].copy_from_slice(&le32(0x10));
    bytes[0x2C] = 1;
    (bytes[0x19], bytes[0x1A], bytes[0x20]) = (0x7A, 4, 5);
    (bytes[0x2D], bytes[0x2E]) = (0x0F, 0x09);
    bytes
}

/// `data` as a zlib stream of one stored deflate block, under the `78 DA` head a scan looks for.
pub(crate) fn zlib(data: &[u8]) -> Vec<u8> {
    let len = u16::try_from(data.len()).expect("one stored block");
    let mut out = vec![0x78, 0xDA, 0x01];
    out.extend(len.to_le_bytes());
    out.extend((!len).to_le_bytes());
    out.extend_from_slice(data);
    let (a, b) = data.iter().fold((1u32, 0u32), |(a, b), &c| {
        let a = (a + u32::from(c)) % 65_521;
        (a, (b + a) % 65_521)
    });
    out.extend(((b << 16) | a).to_be_bytes());
    out
}

const ROOT: u32 = 0x1111_0001;

const FIELD: u32 = 0x2222_0000;

/// A u32 member.
const U32: u8 = 0x15;

/// A 32-byte class record of one u32 member whose member table is at `members`.
fn class(members: u64, size: u32) -> [u8; 32] {
    let mut c = [0u8; 32];
    c[0..4].copy_from_slice(&le32(ROOT));
    c[4..8].copy_from_slice(&le32(0x5151_5151));
    c[9] = 3;
    c[16..24].copy_from_slice(&members.to_le_bytes());
    c[24..28].copy_from_slice(&le32(size));
    c[30..32].copy_from_slice(&1u16.to_le_bytes());
    c
}

fn member() -> [u8; 16] {
    let mut m = [0u8; 16];
    m[0..4].copy_from_slice(&le32(FIELD));
    m[8] = U32;
    m
}

/// The virtual section of a headerless RBM resource whose root holds one u32 in the block at
/// `block`: 0x5 addresses the virtual section, 0x6 the physical.
pub(crate) fn headerless_rbm(block: u64) -> Vec<u8> {
    const VIRTUAL: u64 = 0x5000_0000;
    let mut v = vec![0u8; 0x100];
    let mut put = |at: usize, bytes: &[u8]| v[at..at + bytes.len()].copy_from_slice(bytes);
    // The block map: one virtual block and no physical one.
    put(0x08, &(VIRTUAL + 0xF0).to_le_bytes());
    put(0xF8, &[1, 0]);
    put(0x10, b"0DRP");
    put(0x14, &0x7Au16.to_le_bytes());
    put(0x20, &le32(1));
    put(0x28, &(VIRTUAL + 0x60).to_le_bytes());
    put(0x30, &(VIRTUAL + 0x80).to_le_bytes());
    put(0x38, &(VIRTUAL + 0xC0).to_le_bytes());
    put(0x48, &[1, 0, 0, 0, 1, 0]);
    put(0x60, &class(VIRTUAL + 0xA0, 4));
    put(0xA0, &member());
    put(0xC0, &le32(ROOT));
    put(0xC4, &le32(4));
    put(0xC8, &block.to_le_bytes());
    put(0xE0, &le32(77));
    v
}

pub(crate) const CHANGE_SET: &[u8] =
    b"<?xml version=\"1.0\"?>\n<CDataFileMgr__ContentChangeSetDef>\
    <id>ccs_test</id><fileList><Item><filename>a.rpf</filename><fileType>RPF_FILE</fileType>\
    </Item></fileList></CDataFileMgr__ContentChangeSetDef>\n";

pub(crate) fn written(dir: &Path, bytes: &[u8]) -> PathBuf {
    let path = dir.join("data.rpf");
    std::fs::write(&path, bytes).expect("written");
    path
}

/// Load `path` and wait for the load to end.
pub(crate) fn load(state: &mut AppState, path: PathBuf) {
    state.load_file(path);
    settle(state);
}

/// Wait for the loads in flight to end.
pub(crate) fn settle(state: &mut AppState) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.io_queue.load_receiver.is_some() || !state.io_queue.pending_loads.is_empty() {
        state.poll_load_result();
        assert!(Instant::now() < deadline, "the load never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Open the archive and wait for its scan to end.
pub(crate) fn scanned(state: &mut AppState, path: PathBuf) -> DocumentId {
    load(state, path);
    let doc = (state.active_document)
        .unwrap_or_else(|| panic!("the archive did not open: {}", state.error_dialog.message));
    let Some(DocPayload::Rpf9(scan)) = state.document(doc).map(|d| &d.payload) else {
        panic!(
            "not a GTA VI archive document: {}",
            state.error_dialog.message
        );
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    while scan.found().ended.is_none() {
        assert!(Instant::now() < deadline, "the scan never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
    doc
}

pub(crate) fn rows(state: &AppState, doc: DocumentId) -> Vec<Row> {
    match state.document(doc).map(|d| &d.payload) {
        Some(DocPayload::Rpf9(scan)) => scan.found().rows.clone(),
        _ => panic!("not a GTA VI archive document"),
    }
}

/// The row of the top-level body at `offset`.
pub(crate) fn row_at(rows: &[Row], offset: u64) -> usize {
    rows.iter()
        .position(|r| matches!(r, Row::Body(f) if f.offset == offset && f.container.is_none()))
        .unwrap_or_else(|| panic!("no body at {offset:#X} in {rows:?}"))
}

pub(crate) fn said(state: &AppState, kind: ToastType, words: &[&str]) -> bool {
    (state.toasts.iter())
        .filter(|t| t.toast_type == kind)
        .any(|t| words.iter().all(|w| t.message.contains(w)))
}

/// The virtual section of a GTA VI navigation mesh of one water triangle over a 128 m cell.
pub(crate) fn navmesh_cell() -> Vec<u8> {
    let mut v = vec![0u8; 0x360];
    let put =
        |v: &mut Vec<u8>, at: usize, bytes: &[u8]| v[at..at + bytes.len()].copy_from_slice(bytes);
    let ptr = |v: &mut Vec<u8>, at: usize, to: usize| {
        put(v, at, &(0x5000_0000 + to as u64).to_le_bytes())
    };
    // A split array at `at` of one chunk: header, chunk row, start, then the items.
    let list = |v: &mut Vec<u8>, at: usize, items: &[u8], stride: usize| {
        let count = (items.len() / stride) as u64;
        put(v, at + 8, &count.to_le_bytes());
        ptr(v, at + 0x10, at + 0x30);
        ptr(v, at + 0x18, at + 0x40);
        put(v, at + 0x20, &1u64.to_le_bytes());
        ptr(v, at + 0x30, at + 0x50);
        put(v, at + 0x38, &count.to_le_bytes());
        put(v, at + 0x50, items);
    };
    ptr(&mut v, 0x08, 0xF0);
    v[0xF8] = 1;
    put(&mut v, 0x10, &le32(9));
    put(&mut v, 0x14, &le32(0x0001_0015));
    for at in [0x20, 0x34, 0x48] {
        put(&mut v, at, &1.0f32.to_le_bytes());
    }
    let vertices: Vec<u8> = [0u16, 0, 0, 65535, 0, 0, 0, 65535, 0]
        .iter()
        .flat_map(|q| q.to_le_bytes())
        .collect();
    list(&mut v, 0x100, &vertices, 6);
    list(&mut v, 0x170, &[0, 0, 1, 0, 2, 0], 2);
    list(
        &mut v,
        0x1D0,
        &[[0xFF; 4], [0; 4], [0; 4]].repeat(3).concat(),
        12,
    );
    let mut polygon = [0u8; 44];
    polygon[4] = 3;
    polygon[8] = 0x80;
    list(&mut v, 0x250, &polygon, 44);
    for (slot, at) in [
        (0x70, 0x100),
        (0x80, 0x170),
        (0x88, 0x1D0),
        (0x98, 0x250),
        (0xA0, 0x2D0),
    ] {
        ptr(&mut v, slot, at);
    }
    put(&mut v, 0x90, &le32(3));
    for (at, x) in [
        (0x2D0, 0.0f32),
        (0x2E0, 128.0),
        (0x2E4, 128.0),
        (0x2E8, 4.0),
    ] {
        put(&mut v, at, &x.to_le_bytes());
    }
    ptr(&mut v, 0x2D0 + 0x2C, 0x330);
    ptr(&mut v, 0x330 + 0x08, 0x350);
    v[0x330 + 0x18] = 1;
    for (at, word) in [
        (0xC0, 3),
        (0xC4, 1),
        (0xC8, 256 + 512 * 256),
        (0xCC, 6 * 3 + 14 * 3 + 44),
    ] {
        put(&mut v, at, &le32(word));
    }
    v
}
