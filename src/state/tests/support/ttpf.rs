//! A TTPF texture pack built by hand, opened and saved.

use crate::state::{AppState, DocumentId, LoadingState};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A 128x64 BC1 texture is 32x16 blocks: one 4 KiB tile, so a solid colour reads whatever the tiling.
pub(crate) const SIDE: (u32, u32) = (128, 64);

/// Each texture's decoded size.
pub(crate) const BODY: usize = 0x1000;

/// A format code whose DXGI number, 34, has no measured element.
const NOT_BC: u16 = 0x110;

/// A pack laid out as the container is measured to be, one body per texture: its format code, its
/// codec kind and its stored bytes, which a stored body decodes to and any other kind to [`BODY`]
/// bytes.
pub(crate) fn pack_of(textures: &[(u16, u8, Vec<u8>)]) -> Vec<u8> {
    let count = textures.len() as u64;
    let directory = (16 + 8 * (count + 2)).next_multiple_of(0x100);
    let directory_len = (16 + 32 * count).next_multiple_of(0x1000);
    let mut file = vec![0u8; (directory + directory_len) as usize];
    let put = |file: &mut Vec<u8>, at: u64, word: u32| {
        let at = at as usize;
        file[at..at + 4].copy_from_slice(&word.to_le_bytes());
    };
    put(&mut file, directory, u32::from_le_bytes(*b"ETPF"));
    put(&mut file, directory + 4, 0x27A);
    put(&mut file, directory + 8, count as u32);

    // (offset, kind, virtual address) of each row, the sentinel last.
    let mut rows = vec![(directory, 0, 0)];
    let mut va = directory_len;
    for (k, (code, kind, stored)) in textures.iter().enumerate() {
        let entry = directory + 16 + 16 * k as u64;
        put(
            &mut file,
            entry,
            (SIDE.0 - 1) | (SIDE.1 - 1) << 14 | 1 << 28,
        );
        put(&mut file, entry + 4, u32::from(*code) | 1 << 21 | 1 << 24);
        put(&mut file, entry + 8, (va >> 12) as u32);
        rows.push((file.len() as u64, *kind, va));
        file.extend(stored);
        va += if *kind == 0 { stored.len() } else { BODY } as u64;
    }
    let (_, last_kind, _) = rows[rows.len() - 1];
    let virtual_size = va;
    rows.push((file.len() as u64, last_kind, virtual_size));

    put(&mut file, 0, u32::from_le_bytes(*b"RDS5"));
    put(&mut file, 4, rows.len() as u32);
    put(&mut file, 8, virtual_size as u32);
    for (i, &(offset, kind, va)) in rows.iter().enumerate() {
        let page = va >> 12;
        let at = 16 + 8 * i as u64;
        let lo = (offset >> 8) as u32 | u32::from(kind) << 26 | ((page & 3) as u32) << 30;
        put(&mut file, at, lo);
        put(&mut file, at + 4, (page >> 2) as u32);
    }
    file
}

/// Two stored textures: a BC1 one of solid `rgb565`, then one whose format is not BC.
pub(crate) fn pack(rgb565: u16) -> Vec<u8> {
    let [lo, hi] = rgb565.to_le_bytes();
    let solid = [lo, hi, lo, hi, 0, 0, 0, 0].repeat(BODY / 8);
    pack_of(&[(0x238, 0, solid.clone()), (NOT_BC, 0, solid)])
}

pub(crate) fn open(state: &mut AppState, path: PathBuf) -> DocumentId {
    state.load_file(path.clone());
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.io_queue.load_receiver.is_some() && Instant::now() < deadline {
        state.poll_load_result();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        matches!(state.loading, LoadingState::Idle),
        "{}: {}",
        path.display(),
        state.error_dialog.message
    );
    state
        .active_document
        .expect("the file opened as a document")
}

pub(crate) fn written(dir: &Path, bytes: &[u8]) -> PathBuf {
    let path = dir.join("textures.ttpf");
    std::fs::write(&path, bytes).expect("written");
    path
}

/// Save As to `to`, waited for; whether the save was started.
pub(crate) fn save_as(state: &mut AppState, doc: DocumentId, to: &Path) -> bool {
    state.set_active_document(doc);
    let started = state.save_active_document_as(to.to_path_buf());
    let until = Instant::now() + Duration::from_secs(60);
    while state.io_queue.save_receiver.is_some() {
        assert!(Instant::now() < until, "the save did not finish");
        state.poll_save_result();
        std::thread::sleep(Duration::from_millis(5));
    }
    started
}
