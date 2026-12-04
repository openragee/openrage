//! Archives staged on disk and opened in a state, and the keys and saves that drive them.

use crate::state::document::{DocumentId, RpfNodeId, TextDocument};
use crate::state::rpf_session::RpfEditSession;
use crate::state::save_destination::SaveDestination;
use crate::state::tests::support::files_view::frame;
use crate::state::tests::support::resources::finish_load;
use crate::state::{AppState, DocPayload, DocumentKind, RpfOutputMode, ToastType};
use crate::ui::{commands, shortcuts};
use or_io::container::rpf::{BodyForm, RpfArchive, RpfBuilder, RpfEntry};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

/// `files` written into a new folder `mods`, opened with Open Folder.
pub(crate) fn folder_of(root: &Path, files: &[(&str, Vec<u8>)]) -> (AppState, DocumentId) {
    let folder = root.join("mods");
    std::fs::create_dir_all(&folder).expect("the folder");
    for (name, bytes) in files {
        std::fs::write(folder.join(name), bytes).expect("an archive");
    }
    let mut state = AppState::new();
    let doc = opened(&mut state, &folder);
    (state, doc)
}

/// An archive whose largest file was moved to the end, leaving a hole where it was.
pub(crate) fn fragmented() -> Vec<u8> {
    let mut bytes = RpfBuilder::default()
        .insert_with("a.bin", vec![0xA5; 8192], false)
        .expect("add")
        .insert_with("dir/b.txt", b"compressible ".repeat(400), true)
        .expect("add")
        .insert_with("c.bin", vec![0x5A; 1000], false)
        .expect("add")
        .to_bytes()
        .expect("save");

    let mut archive = RpfArchive::from_bytes(bytes.clone()).expect("opens");
    let moved = archive
        .entries
        .iter_mut()
        .find_map(|e| match e {
            RpfEntry::Binary(b) if b.uncompressed_size == 8192 => Some(b),
            _ => None,
        })
        .expect("a.bin");
    let at = moved.file_offset as usize;
    let body = bytes[at..at + 8192].to_vec();
    let end = bytes.len().next_multiple_of(512);
    bytes.resize(end, 0);
    bytes.extend_from_slice(&body);
    bytes.resize(bytes.len().next_multiple_of(512), 0);
    moved.file_offset = end as u64;

    // An `Open` archive's entry table is plain, straight after the 16-byte header.
    let mut toc = Cursor::new(&mut bytes[16..]);
    for entry in &archive.entries {
        entry.write(&mut toc).expect("entry");
    }
    bytes
}

pub(crate) fn settle(state: &mut AppState) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while state.bg.defrag.is_running() {
        state.poll_defrag();
        assert!(Instant::now() < deadline, "the defragment never reported");
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub(crate) fn session(state: &AppState, doc: DocumentId) -> &RpfEditSession {
    match &state.document(doc).expect("the document").payload {
        DocPayload::Rpf(rpf) => &rpf.session,
        _ => panic!("an archive tree"),
    }
}

pub(crate) fn child(
    state: &AppState,
    doc: DocumentId,
    folder: RpfNodeId,
    name: &str,
) -> Option<RpfNodeId> {
    let session = session(state, doc);
    session
        .children_of(folder)
        .into_iter()
        .find(|&id| session.node(id).is_some_and(|n| n.name == name))
}

/// The row at `path`, each folder on the way scanned as the tree scans it.
pub(crate) fn node_at(state: &mut AppState, doc: DocumentId, path: &str) -> RpfNodeId {
    let mut node = session(state, doc).root_id();
    for name in path.split('/') {
        state.request_expand(doc, node);
        let deadline = Instant::now() + Duration::from_secs(30);
        while state.bg.expander.is_in_flight(doc, node) {
            state.poll_expansions();
            assert!(Instant::now() < deadline, "the tree's scan never finished");
            std::thread::sleep(Duration::from_millis(2));
        }
        node = child(state, doc, node, name).unwrap_or_else(|| panic!("the tree has no {name}"));
    }
    node
}

/// `folder` opened with Open Folder, and its document.
pub(crate) fn opened(state: &mut AppState, folder: &Path) -> DocumentId {
    state.open_folder(folder.to_path_buf());
    state
        .documents
        .iter()
        .find(|d| d.kind() == DocumentKind::Folder)
        .expect("the folder's tree")
        .id
}

pub(crate) const EDITED: &[u8] = b"edited";

/// An unencrypted archive of `entries`.
pub(crate) fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    crate::state::document_io::serialize_archive_records(
        entries
            .iter()
            .map(|(path, bytes)| (path.to_string(), bytes.to_vec(), false))
            .collect(),
        RpfOutputMode::Open,
        Arc::new(or_io::container::NoOpCryptoProvider::new()),
    )
    .expect("archive bytes")
}

/// How a test opens `outer.rpf`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Opened {
    InAnInstallTree,
}

/// `outer` written to `root/outer.rpf` and opened `how`: the document holding it, the file, and the prefix of a path inside it.
pub(crate) fn open(
    state: &mut AppState,
    root: &Path,
    outer: &[u8],
    how: Opened,
) -> (DocumentId, PathBuf, &'static str) {
    let path = root.join("outer.rpf");
    std::fs::write(&path, outer).expect("the archive is written");
    match how {
        Opened::InAnInstallTree => {
            state.open_game_root(root.to_path_buf());
            let tree = state
                .documents
                .iter()
                .find(|d| d.kind() == DocumentKind::GameRoot)
                .expect("the install's tree")
                .id;
            (tree, path, "outer.rpf/")
        }
    }
}

/// What the app reported going wrong.
pub(crate) fn errors(state: &AppState) -> Vec<String> {
    state
        .toasts
        .iter()
        .filter(|t| t.toast_type == ToastType::Error)
        .map(|t| t.message.clone())
        .collect()
}

/// Save `doc` as Ctrl+S does, and wait for a save that runs on a thread.
pub(crate) fn save(state: &mut AppState, doc: DocumentId) {
    state.set_active_document(doc);
    assert!(state.save_active_document(), "{:?}", errors(state));
    let deadline = Instant::now() + Duration::from_secs(60);
    while state.io_queue.save_receiver.is_some() {
        assert!(Instant::now() < deadline, "the save did not finish");
        state.poll_save_result();
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn on_disk(state: &AppState, path: &Path) -> Arc<RpfArchive> {
    crate::state::rpf_archive_open::open_archive_from_disk(path, state.keys.provider())
        .expect("the saved archive opens")
}

fn index_of(archive: &RpfArchive, name: &str) -> u32 {
    archive
        .nodes
        .iter()
        .find(|n| n.name() == name)
        .unwrap_or_else(|| panic!("{name} is not in the saved archive"))
        .entry_index()
}

pub(crate) fn body(archive: &RpfArchive, name: &str, form: BodyForm) -> Vec<u8> {
    archive
        .read_form(index_of(archive, name), form)
        .unwrap_or_else(|e| panic!("{name} does not read: {e}"))
}

/// The archive `archive` holds as `name`, opened from its stored bytes as the game opens it.
pub(crate) fn nested(archive: &Arc<RpfArchive>, name: &str) -> Arc<RpfArchive> {
    let opened = archive.open_nested(index_of(archive, name));
    Arc::new(opened.unwrap_or_else(|e| panic!("{name} no longer opens as an archive: {e}")))
}

/// `archives` written into `root`, opened as an install's tree.
pub(crate) fn install(root: &Path, archives: &[(&str, Vec<u8>)]) -> (AppState, DocumentId) {
    for (name, bytes) in archives {
        std::fs::write(root.join(name), bytes).expect("the archive is written");
    }
    let mut state = AppState::new();
    state.open_game_root(root.to_path_buf());
    let tree = state
        .documents
        .iter()
        .find(|d| d.kind() == DocumentKind::GameRoot)
        .expect("the install's tree")
        .id;
    (state, tree)
}

/// `entry` edited in its tab and saved back into its archive, which saves that archive alone.
pub(crate) fn save_alone(state: &mut AppState, tree: DocumentId, entry: RpfNodeId) {
    state.open_rpf_entry(tree, entry);
    let tab = finish_load(state).expect("the entry opens");
    let edited = state.document_mut(tab).expect("the entry's tab");
    edited.payload = DocPayload::Text(TextDocument::decode(EDITED));
    edited.mark_edited();
    assert!(state.save_active_document());
    state.choose_save_destination(SaveDestination::Archive);
}

/// `key` as winit hands it over, run through the registry as the key dispatcher runs a press.
pub(crate) fn press(
    state: &mut AppState,
    ctx: &egui::Context,
    key: Key,
    code: KeyCode,
    mods: ModifiersState,
) {
    let code = PhysicalKey::Code(code);
    let action = shortcuts::action_for_press(&key, code, mods, false, &state.prefs)
        .expect("the key is bound");
    commands::run_action(state, ctx, action);
}

pub(crate) fn ctrl_z(state: &mut AppState, ctx: &egui::Context) {
    let z = Key::Character("z".into());
    press(
        state,
        ctx,
        z,
        KeyCode::KeyZ,
        crate::ui::shortcuts::PRIMARY_STATE,
    );
}

pub(crate) fn name_of(state: &AppState, doc: DocumentId, row: RpfNodeId) -> String {
    match state.document(doc).map(|d| &d.payload) {
        Some(DocPayload::Rpf(rpf)) => rpf.session.node(row).map(|n| n.name.clone()),
        _ => None,
    }
    .unwrap_or_default()
}

/// `name` typed over the name being edited in place, and Enter.
pub(crate) fn type_name(ctx: &egui::Context, state: &mut AppState, name: &str) {
    frame(ctx, state, Vec::new());
    frame(ctx, state, Vec::new());
    frame(ctx, state, vec![egui::Event::Text(name.into())]);
    let enter = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(ctx, state, vec![enter]);
}

pub(crate) fn rename_with_f2(ctx: &egui::Context, state: &mut AppState, name: &str) {
    let f2 = Key::Named(NamedKey::F2);
    press(state, ctx, f2, KeyCode::F2, ModifiersState::empty());
    type_name(ctx, state, name);
}

/// An archive holding `notes.txt`, none of it on disk.
pub(crate) fn an_archive(state: &mut AppState) -> (DocumentId, RpfNodeId) {
    let archive = state.new_empty_document(DocumentKind::Rpf);
    let Some(DocPayload::Rpf(rpf)) = state.document_mut(archive).map(|d| &mut d.payload) else {
        panic!("an empty archive document holds an archive");
    };
    let root = rpf.session.root_id();
    let notes = (rpf.session)
        .add_file_copy(root, "notes.txt", b"a note".to_vec())
        .expect("a file in the archive");
    (archive, notes)
}
