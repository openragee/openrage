//! Saving a document opened from an archive asks where it goes, and writes only there.
//!
//! ⚠ Each case edits the same entry and varies only the destination, so a save
//! that wrote somewhere else, or everywhere, fails one of them.

use std::path::{Path, PathBuf};

use crate::state::document::{Document, DocumentId, RpfNodeId, TextDocument};
use crate::state::prefs::{EditMode, ExportFixes};
use crate::state::rpf_session::{RpfEditSession, RpfEntryBinding};
use crate::state::save_destination::SaveDestination;
use crate::state::{AppState, DocPayload, RpfNodeBacking, RpfOutputMode};

const SHIPPED: &[u8] = b"shipped";
const EDITED: &[u8] = b"edited";

struct Fixture {
    state: AppState,
    entry_doc: DocumentId,
    archive: PathBuf,
    overlay: PathBuf,
}

/// An install at `root` mounted with `update/update.rpf` holding `name`, and that entry open with `edited` bytes.
fn mounted(root: &Path, install: bool, mode: EditMode, name: &str, shipped: &[u8]) -> Fixture {
    std::fs::create_dir_all(root.join("update")).expect("install dirs");
    if install {
        std::fs::write(root.join("gta5.exe"), b"an install marker").expect("marker");
    }
    let archive_path = root.join("update").join("update.rpf");

    let mut state = AppState::new();
    state.prompts.retail_edit_session_allow = false;
    state.prefs.edit_mode = mode;
    state.prefs.export_fixes = ExportFixes::Ask;
    let bytes = crate::state::document_io::serialize_archive_records(
        vec![(name.to_string(), shipped.to_vec(), false)],
        RpfOutputMode::Open,
        state.keys.provider(),
    )
    .expect("archive bytes");
    std::fs::write(&archive_path, bytes).expect("archive");
    let archive = crate::state::rpf_archive_open::open_archive_from_disk(
        &archive_path,
        state.keys.provider(),
    )
    .expect("open the archive");

    state.open_game_root(root.to_path_buf());
    let game = state.documents[0].id;
    let entry = {
        let Some(DocPayload::Rpf(rpf)) = state.document_mut(game).map(|d| &mut d.payload) else {
            panic!("the install mounts as a GameRoot");
        };
        let root_id = rpf.session.root_id();
        let node = rpf
            .session
            .add_unopened_disk_archive(root_id, "update.rpf".to_string(), archive_path.clone())
            .expect("the archive's node");
        let id = rpf
            .session
            .register_archive(archive.clone(), Some(archive_path.clone()))
            .expect("an id for the archive");
        if let Some(RpfNodeBacking::Archive { archive_id, .. }) =
            rpf.session.node_mut(node).map(|n| &mut n.backing)
        {
            *archive_id = Some(id);
        }
        let listing = crate::state::expander::list_archive(archive).expect("list");
        rpf.session
            .populate_archive_children(node, id, &listing)
            .expect("populate");
        *rpf.session.children_of(node).last().expect("the entry")
    };

    let entry_doc = open_entry(&mut state, game, entry, name);
    Fixture {
        state,
        entry_doc,
        overlay: root.join("mods").join("update").join("update.rpf"),
        archive: archive_path,
    }
}

fn open_entry(state: &mut AppState, game: DocumentId, entry: RpfNodeId, name: &str) -> DocumentId {
    let id = state.alloc_doc_id();
    let mut doc = Document::new(
        id,
        Some(PathBuf::from("update.rpf").join(name)),
        DocPayload::Text(TextDocument::decode(EDITED)),
    );
    doc.rpf_entry_binding = Some(RpfEntryBinding {
        parent_doc_id: game,
        entry_id: entry,
    });
    doc.mark_edited();
    state.documents.push(doc);
    state.active_document = Some(id);
    id
}

/// The bytes `name` holds in the archive at `path`, read back from disk.
fn entry_on_disk(state: &AppState, path: &Path, name: &str) -> Vec<u8> {
    let archive =
        crate::state::rpf_archive_open::open_archive_from_disk(path, state.keys.provider())
            .expect("the archive reopens");
    let session = RpfEditSession::from_archive((*archive).clone()).expect("the archive lists");
    let id = session
        .children_of(session.root_id())
        .into_iter()
        .find(|id| session.node(*id).is_some_and(|n| n.name == name))
        .expect("the entry is still there");
    session.bytes_for(id).expect("the entry reads").to_vec()
}

fn save(f: &mut Fixture, dest: SaveDestination) {
    assert!(f.state.save_active_document());
    let choice = f
        .state
        .prompts
        .save_destination
        .clone()
        .expect("saving an archive entry asks where it goes");
    assert_eq!(choice.doc_id, f.entry_doc);
    f.state.choose_save_destination(dest);
    assert!(f.state.prompts.save_destination.is_none());
}

#[test]
fn the_overlay_destination_writes_the_overlay_copy_and_leaves_the_shipped_archive() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut f = mounted(tmp.path(), true, EditMode::Overlay, "a.txt", SHIPPED);
    let before = std::fs::read(&f.archive).expect("archive");

    save(&mut f, SaveDestination::Overlay);

    assert_eq!(entry_on_disk(&f.state, &f.overlay, "a.txt"), EDITED);
    assert_eq!(std::fs::read(&f.archive).expect("archive"), before);
    assert!(!f.state.document(f.entry_doc).expect("the entry").dirty);

    // A second save goes to the copy the first one made.
    f.state.document_mut(f.entry_doc).expect("entry").payload =
        DocPayload::Text(TextDocument::decode(b"again"));
    f.state
        .document_mut(f.entry_doc)
        .expect("entry")
        .mark_edited();
    save(&mut f, SaveDestination::Overlay);
    assert_eq!(entry_on_disk(&f.state, &f.overlay, "a.txt"), b"again");
    assert_eq!(std::fs::read(&f.archive).expect("archive"), before);
}

#[test]
fn every_destination_is_behind_the_gate() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut f = mounted(tmp.path(), true, EditMode::ReadOnly, "a.txt", SHIPPED);
    let before = std::fs::read(&f.archive).expect("archive");
    let loose = tmp.path().join("update").join("a.txt");

    for dest in [
        SaveDestination::Archive,
        SaveDestination::Overlay,
        SaveDestination::LooseFile(loose.clone()),
    ] {
        save(&mut f, dest.clone());
        assert_eq!(
            std::fs::read(&f.archive).expect("archive"),
            before,
            "{dest:?} wrote the shipped archive in ReadOnly"
        );
        assert!(
            !f.overlay.exists(),
            "{dest:?} wrote the overlay in ReadOnly"
        );
        assert!(
            !loose.exists(),
            "{dest:?} wrote into the install in ReadOnly"
        );
        assert!(f.state.document(f.entry_doc).expect("the entry").dirty);
        f.state.bg.overlay_copy.offer = None;
    }

    // `Everything` asks first, and the answer is what writes.
    f.state.prefs.edit_mode = EditMode::Everything;
    save(&mut f, SaveDestination::Archive);
    assert!(f.state.prompts.retail_edit.is_some(), "the gate asks first");
    assert_eq!(std::fs::read(&f.archive).expect("archive"), before);
    f.state
        .apply_pending_retail_edit(crate::state::RetailEditDecision::YesSession);
    assert_eq!(entry_on_disk(&f.state, &f.archive, "a.txt"), EDITED);
}
