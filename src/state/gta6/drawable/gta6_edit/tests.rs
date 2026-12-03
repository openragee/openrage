use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use or_io::container::rpf::{read_rpf9_body, Rpf9Sections};
use or_io::gta6::headerless::{read_drawable, ParameterValue, Resource};

use super::*;
use crate::state::opening_an_rpf9_archive::{
    row_at, rows, rpf9_head, scanned, settle, written, zlib,
};

const V: u64 = 0x5000_0000;
const SHADER_HASH: u32 = 0xABCD_0123;
const CONSTANT_HASH: u32 = 0x3333_0001;
const KEY: u64 = 0x1122_3344_5566_7788;
/// Where the drawable body puts its constant's two words and its one texture key.
const WORDS_AT: usize = 0x208;
const KEY_AT: usize = 0x2A8;

fn put(v: &mut [u8], at: usize, bytes: &[u8]) {
    v[at..at + bytes.len()].copy_from_slice(bytes);
}

fn ptr(v: &mut [u8], at: usize, to: usize) {
    put(v, at, &(V + to as u64).to_le_bytes());
}

/// The virtual section of a GTA VI drawable of no model and one shader: a texture slot bound to
/// [`KEY`] and a constant of two words; its block map at 0x3E0, one virtual block.
pub(in crate::state) fn drawable_body() -> Vec<u8> {
    let mut v = vec![0u8; 0x400];
    ptr(&mut v, 0x08, 0x3E0);
    v[0x3E8] = 1;
    ptr(&mut v, 0x10, 0x100);
    for (i, x) in [0.5f32, 0.5, 0.5, 2.0, -1.0, -1.0, -1.0].iter().enumerate() {
        put(&mut v, 0x20 + 4 * i, &x.to_le_bytes());
    }
    put(
        &mut v,
        0x40,
        &[1.0f32, 1.0, 1.0].map(f32::to_le_bytes).concat(),
    );
    ptr(&mut v, 0x50, 0x140);
    put(&mut v, 0x7C, &50.0f32.to_le_bytes());
    ptr(&mut v, 0xA8, 0x150);
    put(&mut v, 0x150, b"edit#dr\0");
    // The shader group, its one shader, the parameter infos, the block and the texture binding.
    ptr(&mut v, 0x110, 0x160);
    put(&mut v, 0x118, &1u16.to_le_bytes());
    ptr(&mut v, 0x160, 0x180);
    put(&mut v, 0x180, &SHADER_HASH.to_le_bytes());
    ptr(&mut v, 0x188, 0x200);
    ptr(&mut v, 0x190, 0x218);
    ptr(&mut v, 0x1A0, 0x1C0);
    put(&mut v, 0x1C0, &[1, 1, 0, 0, 2, 0, 0, 8]);
    put(&mut v, 0x1C8, &0x1111_0001u32.to_le_bytes());
    put(&mut v, 0x1D0, &CONSTANT_HASH.to_le_bytes());
    put(&mut v, 0x1D4, &(3u32 | 2 << 22).to_le_bytes());
    ptr(&mut v, 0x200, WORDS_AT);
    put(
        &mut v,
        WORDS_AT,
        &[0.25f32, 0.75].map(f32::to_le_bytes).concat(),
    );
    ptr(&mut v, 0x218, 0x240);
    ptr(&mut v, 0x240 + 0x30, KEY_AT - 8);
    put(&mut v, KEY_AT, &KEY.to_le_bytes());
    v
}

fn finished(state: &mut AppState) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.bg.extract_jobs.is_running() {
        state.poll_extract_job();
        assert!(Instant::now() < deadline, "the save never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The sections a read at offset 0 of the file at `path` returns.
fn read_back(path: &Path) -> Rpf9Sections {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let (find, read) = read_rpf9_body(Cursor::new(bytes), 0, u64::MAX).expect("it reads");
    Rpf9Sections::of(&find, &read).expect("a resource")
}

/// The document `path` opens to, other than `not`.
fn opened(state: &mut AppState, path: PathBuf, not: DocumentId) -> DocumentId {
    state.load_file(path);
    settle(state);
    (state.active_document)
        .filter(|&d| d != not)
        .unwrap_or_else(|| panic!("opened: {}", state.error_dialog.message))
}

/// The texture key of `name`, which the app then knows by that name.
fn known(ttpf: &crate::state::ttpf_document::TtpfSession, name: &str) -> u64 {
    let key = or_io::gta6::hash::name_hash64(name.as_bytes());
    crate::state::ttpf_document::learn_named(ttpf, [(key, name.to_string())]);
    key
}

fn shader(state: &AppState, doc: DocumentId) -> Shader {
    let Some(DocPayload::Gta6Drawable(resource)) = state.document(doc).map(|d| &d.payload) else {
        panic!("a GTA VI body");
    };
    let Resource::Drawable(d) = &**resource else {
        panic!("a drawable");
    };
    d.shaders[0].clone()
}

#[test]
fn a_material_edit_undoes_and_saves_as_a_loose_resource_that_reads_back_to_it() {
    let _serial = crate::ui::theme::serial();
    let dir = tempfile::tempdir().expect("a scratch directory");
    let mut bytes = rpf9_head(1, 0x1A0);
    bytes.resize(0x1010, 0);
    bytes.extend(zlib(&drawable_body()));
    let mut state = AppState::new();
    let archive = scanned(&mut state, written(dir.path(), &bytes));
    state.open_scanned_body(archive, row_at(&rows(&state, archive), 0x1010));
    settle(&mut state);
    let doc = (state.active_document)
        .filter(|&d| d != archive)
        .unwrap_or_else(|| panic!("the drawable: {}", state.error_dialog.message));
    let opened_as = shader(&state, doc);
    assert_eq!(opened_as.texture_keys, [Some(KEY)]);

    // Nothing edited: Save As copies the body, whose sections are the ones stored.
    let copy = dir.path().join("copy.rsc");
    assert!(state.save_active_document_as(copy.clone()));
    finished(&mut state);
    let said: Vec<_> = state.toasts.iter().map(|t| t.message.clone()).collect();
    assert!(copy.exists(), "{said:?} {}", state.error_dialog.message);
    assert_eq!(read_back(&copy).virtual_section, drawable_body());

    let words = vec![2.5f32.to_bits(), (-4.0f32).to_bits()];
    let constant = MaterialEdit::Constant {
        parameter: 1,
        words: words.clone(),
    };
    // A slot's key record states its key's name hash, so a bound slot takes a key the app names.
    let other = known(&state.gta6.ttpf, "edit_test_rebound");
    let bind = MaterialEdit::TextureKey {
        slot: 0,
        key: other,
    };
    let unnamed = MaterialEdit::TextureKey {
        slot: 0,
        key: other ^ 1,
    };
    assert!(state.edit_gta6_material(doc, None, 0, unnamed).is_err());
    state
        .edit_gta6_material(doc, None, 0, constant)
        .expect("a constant of its size");
    state
        .edit_gta6_material(doc, None, 0, bind)
        .expect("a bound slot");
    let edited = shader(&state, doc);
    assert_eq!(edited.texture_keys, [Some(other)]);
    assert!(
        matches!(&edited.parameters[1].value, ParameterValue::Constant { words: w, .. } if *w == words)
    );

    // Refused: another size, an empty slot, a body another holder reads.
    let longer = MaterialEdit::Constant {
        parameter: 1,
        words: vec![0; 3],
    };
    assert!(state.edit_gta6_material(doc, None, 0, longer).is_err());
    let texture = MaterialEdit::Constant {
        parameter: 0,
        words: vec![0],
    };
    assert!(state.edit_gta6_material(doc, None, 0, texture).is_err());
    let held = match &state.document(doc).expect("open").payload {
        DocPayload::Gta6Drawable(r) => Arc::clone(r),
        _ => panic!("a GTA VI body"),
    };
    let again = MaterialEdit::TextureKey { slot: 0, key: 1 };
    assert!(state.edit_gta6_material(doc, None, 0, again).is_err());
    drop(held);
    assert_eq!(
        shader(&state, doc),
        edited,
        "a refused edit changed nothing"
    );

    assert!(state.undo().is_some());
    assert_eq!(shader(&state, doc), opened_as, "undone, it is as it opened");
    assert!(state.redo().is_some());
    assert_eq!(shader(&state, doc), edited, "redone, an edit is lost");

    // Edited: Save As writes the values in place, each byte else as it was.
    let saved = dir.path().join("saved.rsc");
    assert!(state.save_active_document_as(saved.clone()));
    finished(&mut state);
    let said: Vec<_> = state.toasts.iter().map(|t| t.message.clone()).collect();
    assert!(saved.exists(), "{said:?} {}", state.error_dialog.message);
    let mut expected = drawable_body();
    put(
        &mut expected,
        WORDS_AT,
        &[2.5f32, -4.0].map(f32::to_le_bytes).concat(),
    );
    put(&mut expected, KEY_AT, &other.to_le_bytes());
    let sections = read_back(&saved);
    assert!(sections.virtual_section == expected);
    let read = read_drawable(&sections.virtual_section, Some(&sections.physical)).expect("reads");
    assert_eq!(read.shaders, std::slice::from_ref(&edited));
    let twice = dir.path().join("twice.rsc");
    assert!(state.save_active_document_as(twice.clone()));
    finished(&mut state);
    assert!(
        std::fs::read(&twice).ok() == std::fs::read(&saved).ok(),
        "a second save writes the same bytes"
    );

    // The loose resource opens to the edit, and an edit of it saves over its own file.
    let loose = opened(&mut state, saved.clone(), doc);
    assert_eq!(shader(&state, loose), edited);
    let back = MaterialEdit::Constant {
        parameter: 1,
        words: vec![0.25f32.to_bits(), 0.75f32.to_bits()],
    };
    state
        .edit_gta6_material(loose, None, 0, back)
        .expect("edits");
    state.active_document = Some(loose);
    assert!(state.document(loose).is_some_and(|d| d.dirty));
    assert!(state.save_active_document());
    finished(&mut state);
    assert!(
        state.document(loose).is_some_and(|d| !d.dirty),
        "saved over its own file, it is no longer unsaved"
    );
    put(
        &mut expected,
        WORDS_AT,
        &[0.25f32, 0.75].map(f32::to_le_bytes).concat(),
    );
    assert!(read_back(&saved).virtual_section == expected);
}

#[test]
fn an_empty_slot_takes_only_a_key_whose_name_hash_is_stated() {
    let mut s = Shader {
        name_hash: SHADER_HASH,
        texture_keys: vec![None],
        parameters: vec![Parameter {
            hash: 0x1111_0001,
            value: ParameterValue::Texture { slot: 0 },
        }],
    };
    let bind = MaterialEdit::TextureKey { slot: 0, key: 7 };
    assert!(apply(&mut s, bind.clone(), false).is_err());
    assert_eq!(s.texture_keys, [None], "a refused key changed nothing");
    apply(&mut s, bind, true).expect("a stated word");
    assert_eq!(s.texture_keys, [Some(7)]);
    let past = MaterialEdit::TextureKey { slot: 1, key: 7 };
    assert!(apply(&mut s, past, true).is_err(), "no such slot");

    // A bound slot's key record states its word too, so another key needs the same.
    let rebind = MaterialEdit::TextureKey { slot: 0, key: 9 };
    assert!(apply(&mut s, rebind.clone(), false).is_err());
    assert_eq!(s.texture_keys, [Some(7)], "a refused key changed nothing");
    let same = MaterialEdit::TextureKey { slot: 0, key: 7 };
    apply(&mut s, same, false).expect("its own key");
    apply(&mut s, rebind, true).expect("a stated word");
    assert_eq!(s.texture_keys, [Some(9)]);
}
