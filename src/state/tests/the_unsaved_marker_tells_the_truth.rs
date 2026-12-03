//! A document is marked unsaved exactly while a save would write something,
//! the marker clears once a save has written it, and nothing holding unsaved
//! work is dropped without asking.
//!
//! ⚠ Every case runs before any is judged, so one run names each that fails.

use std::path::PathBuf;

use crate::state::texture_resolution::AttachedDictionary;
use crate::state::{AppState, CloseAnswer, DocPayload, Document, DocumentId};

/// What the tab strip, the status bar and the hierarchy mark `doc` with.
fn marked(state: &AppState, doc: DocumentId) -> bool {
    state.document(doc).is_some_and(|d| d.dirty)
}

#[test]
fn detaching_a_dictionary_with_unsaved_edits_asks_first() {
    let mut state = AppState::new();
    let id = state.alloc_doc_id();
    state.documents.push(Document::new(
        id,
        Some(PathBuf::from("C:/mods/attached.ytd")),
        DocPayload::Resource(or_io::Asset::TextureDict(Default::default())),
    ));
    state.textures.attached_docs.push(AttachedDictionary {
        document: id,
        opened_by_attach: true,
    });
    state.document_mut(id).expect("open").mark_edited();

    state.detach_texture_dictionary(id);
    assert!(
        marked(&state, id),
        "detaching dropped the dictionary's edits before the user answered"
    );
    assert!(state.prompts.close.is_some(), "detaching asked nothing");
    state.answer_close(CloseAnswer::Cancel);
    assert!(
        state.is_attached_texture_dictionary(id) && marked(&state, id),
        "Cancel went ahead"
    );

    state.detach_texture_dictionary(id);
    state.answer_close(CloseAnswer::DontSave);
    assert!(
        state.document(id).is_none(),
        "Don't save kept the dictionary"
    );
    assert!(state.attached_texture_dictionaries().is_empty());
}
