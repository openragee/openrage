//! A GTA VI save document: a story save's blocks or a record's JSON payload, opened, edited in
//! place as undo steps, and written back.
//!
//! A console story save's file `0` is deciphered with the executable of the GTA VI install set,
//! opens as the story it holds, and is written back under its own header and tag.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use or_io::gta6::names::Vocabulary;
use or_io::gta6::save::{self, Save, SaveError};
use or_io::gta6::save_codec::StorySave;
use or_io::gta6::save_crypto::SaveCipher;
use or_io::meta::binary::hash_index::default_hash_index;
use serde_json::Value;

use crate::state::{AppState, Change, DocPayload, DocumentId, Swap};

pub(crate) mod players;
pub(crate) use players::{Players, SaveAction};

/// A save, and the JSON of each of its rows, parsed when it opens and after each edit.
#[derive(Clone)]
pub(crate) struct Gta6SaveDocument {
    pub save: Save,
    /// A story save's blocks, code blocks first, or a record's one payload where it is JSON.
    pub(crate) rows: Vec<Row>,
    /// The file `0` the story was deciphered from, where it was: the save is written back as one.
    sealed: Option<Arc<Sealed>>,
    /// What the story states about its players, read again after each edit.
    pub(crate) players: Players,
}

/// A console story save's file `0` as it opened, and the cipher of the executable that opened it.
struct Sealed {
    story: StorySave,
    cipher: SaveCipher,
}

/// Cached story-save cipher for the GTA VI executable set, scoped to a session.
#[derive(Clone, Default)]
pub(super) struct SaveCipherCache(Arc<Mutex<Option<(PathBuf, SaveCipher)>>>);

/// The story-save cipher of the GTA VI executable set, read once for each executable; `None`
/// where none is set or the one set holds no cipher, as a PlayStation 5 dump's.
pub(crate) fn story_cipher(bodies: &super::BodiesSession) -> Option<SaveCipher> {
    let exe = crate::state::rpf9_scan::rpf9_table::gta6_keys_flow::executable()?;
    let mut held = bodies.save.0.lock().ok()?;
    if let Some((_, cipher)) = held.as_ref().filter(|(path, _)| *path == exe) {
        return Some(cipher.clone());
    }
    let cipher = SaveCipher::from_exe(&std::fs::read(&exe).ok()?).ok()?;
    *held = Some((exe, cipher.clone()));
    Some(cipher)
}

/// Whether `payload` is a story save opened from a console save's file `0`.
pub(crate) fn is_sealed(payload: &DocPayload) -> bool {
    matches!(payload, DocPayload::Gta6Save(doc) if doc.sealed.is_some())
}

/// The tree a row shows.
#[derive(Clone)]
pub(crate) struct Row {
    /// A block's group key and its own key, where the tree is what lies under the two.
    pub(crate) under: Vec<String>,
    pub(crate) value: Value,
}

/// One edit of a story save's block, at a path under the block's two outer keys.
#[derive(Clone)]
pub(crate) enum SaveEdit {
    /// The value there replaced by this JSON text.
    Set(String),
    /// This JSON text added to the object there under the key, or to the array there with none.
    Add(Option<String>, String),
    /// The member or element there taken out.
    Remove,
}

/// Whether `bytes` start a GTA VI save container.
pub(crate) fn is_save(bytes: &[u8]) -> bool {
    save::SaveKind::of(bytes).is_some()
}

/// The save `bytes` hold as a document; a packed copy is refused by its title and slot.
pub(crate) fn open(bodies: &super::BodiesSession, bytes: &[u8]) -> Result<DocPayload, String> {
    // A console story save opens as its story where the executable set deciphers it and its tag
    // holds; any other record of that kind opens as the record it is.
    let sealed = (save::AsavHeader::read(bytes).ok())
        .filter(|header| header.kind == save::AsavKind::StorySave)
        .and_then(|_| story_cipher(bodies))
        .and_then(|cipher| Some((StorySave::open(bytes, &cipher).ok()?, cipher)));
    if let Some((story, cipher)) = sealed {
        let doc = Gta6SaveDocument::sealed(story, cipher);
        return Ok(DocPayload::Gta6Save(Arc::new(doc)));
    }
    let save = save::open(bytes).map_err(|e| match e {
        SaveError::Packed { title, slot } => tr!(
            "A packed copy (SLAYER1) of the save {title} in slot {slot}: its body is compressed or encrypted and is not decoded. Open the plain JSAV beside it, which holds the same save",
            title = title,
            slot = slot
        ),
        other => tr!("The GTA VI save does not read: {e}", e = other),
    })?;
    Ok(DocPayload::Gta6Save(Arc::new(Gta6SaveDocument::new(save))))
}

/// The tree of the JSON `text`: what lies under a block's group key and its own key, else the
/// value as it is. Text that is not JSON keeps its row, with nothing under it.
fn row_of(text: &str) -> Row {
    let value: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    let only = |v: &Value| match v {
        Value::Object(map) if map.len() == 1 => {
            (map.iter().next()).map(|(key, inner)| (key.clone(), inner.clone()))
        }
        _ => None,
    };
    let under =
        only(&value).and_then(|(group, v)| only(&v).map(|(key, inner)| (vec![group, key], inner)));
    match under {
        Some((under, value)) => Row { under, value },
        None => Row {
            under: Vec::new(),
            value,
        },
    }
}

/// The names the metadata names hold, GTA VI's own among them, each by the hash a save writes for
/// it, which keeps case: a block's structure and its members are named as the parser names them.
// ponytail: built once from the names known at the first draw; a schema installed later is not seen.
fn key_names() -> &'static HashMap<u32, String> {
    static NAMES: OnceLock<HashMap<u32, String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        // The schema is asked for so that GTA VI's name snapshot is installed before the index is built.
        crate::state::meta_schema();
        let _title = or_io::meta::binary::hash_index::title_names();
        (default_hash_index().names())
            .map(|name| (save::key_hash(name), name.to_owned()))
            .collect()
    })
}

/// The known name whose hash the key `key` states: the metadata names first, then a settings
/// record's brute-forced field names, else the one `vocabulary` holds, which is lower case and so
/// names only a key hashed from lower case.
pub(crate) fn key_name<'a>(vocabulary: &'a Vocabulary, key: &str) -> Option<&'a str> {
    let hash = save::parse_key(key)?;
    let held = || (vocabulary.name32(hash)).filter(|name| save::key_hash(name) == hash);
    (key_names().get(&hash).map(String::as_str))
        .or_else(|| save::known_field_name(hash))
        .or_else(held)
}

/// The key a member typed as `typed` is written under: a reserved key as it is, a name as its hash.
pub(crate) fn written_key(typed: &str) -> String {
    match typed.starts_with('$') {
        true => typed.to_owned(),
        false => save::key_text(typed),
    }
}

/// A block's text as it stood on the other side of an edit.
struct BlockText {
    row: usize,
    other: String,
}

impl Swap for BlockText {
    fn swap(&mut self, payload: &mut DocPayload) -> bool {
        let DocPayload::Gta6Save(doc) = payload else {
            return false;
        };
        Arc::make_mut(doc).swap_text(self.row, &mut self.other)
    }

    fn held_bytes(&self) -> usize {
        self.other.len()
    }
}

impl Gta6SaveDocument {
    fn new(save: Save) -> Self {
        let rows = match &save {
            Save::Story(story) => story.blocks().map(|block| row_of(&block.text)).collect(),
            Save::Record(record) => (record.text())
                .filter(|text| serde_json::from_str::<Value>(text).is_ok())
                .map(row_of)
                .into_iter()
                .collect(),
        };
        let players = Players::read(&save);
        Self {
            save,
            rows,
            sealed: None,
            players,
        }
    }

    /// The story of a console save's file `0`, kept with the file it is written back as.
    fn sealed(story: StorySave, cipher: SaveCipher) -> Self {
        let mut doc = Self::new(Save::Story(story.jsav.clone()));
        doc.sealed = Some(Arc::new(Sealed { story, cipher }));
        doc
    }

    /// Whether this story save opened from a console save's file `0`.
    pub(crate) fn is_sealed(&self) -> bool {
        self.sealed.is_some()
    }

    /// Have the save write under the slot of the console save's file `0` in `file0`: that
    /// file's header around this story. The slot it then writes as.
    fn adopt(&mut self, file0: &[u8]) -> Result<String, String> {
        let sealed = (self.sealed.as_ref())
            .ok_or_else(|| tr!("The save holds no such block").to_string())?;
        let story = StorySave::open(file0, &sealed.cipher).map_err(|e| {
            tr!(
                "That file is no console story save this executable opens: {e}",
                e = e
            )
        })?;
        let slot = story.header().slot.clone();
        let cipher = sealed.cipher.clone();
        self.sealed = Some(Arc::new(Sealed { story, cipher }));
        Ok(slot)
    }

    /// Make `action` on the story: the row of the block it changed and the text the block held
    /// before, or `None` where it changed nothing.
    fn act(&mut self, action: &SaveAction) -> Result<Option<(usize, String)>, String> {
        let hash = action.block();
        let Save::Story(story) = &self.save else {
            return Err(tr!("The save holds no such block").to_string());
        };
        let (row, block) = (story.blocks().enumerate())
            .find(|(_, block)| block.hash == hash)
            .ok_or_else(|| tr!("The save holds no such block").to_string())?;
        // The edit is made on a copy, so a refusal leaves the block as it was.
        let mut edited = block.clone();
        action.apply(&mut edited).map_err(|e| e.to_string())?;
        if edited.text == block.text {
            return Ok(None);
        }
        let mut text = edited.text;
        Ok(self.swap_text(row, &mut text).then_some((row, text)))
    }

    /// Swap the text of block `row` with `other` and read its tree again; `false`, changing
    /// nothing, where there is no such block. A record has one block, its payload.
    fn swap_text(&mut self, row: usize, other: &mut String) -> bool {
        match &mut self.save {
            Save::Story(story) => {
                let block = (story.code.iter_mut().chain(&mut story.script)).nth(row);
                let (Some(block), Some(tree)) = (block, self.rows.get_mut(row)) else {
                    return false;
                };
                std::mem::swap(&mut block.text, other);
                *tree = row_of(&block.text);
                self.players = Players::read(&self.save);
                true
            }
            Save::Record(record) => {
                if row != 0 || self.rows.is_empty() {
                    return false;
                }
                let current = String::from_utf8_lossy(&record.payload).into_owned();
                record.payload = std::mem::replace(other, current).into_bytes();
                if let Some(tree) = record.text().map(row_of) {
                    self.rows[0] = tree;
                }
                true
            }
        }
    }

    /// The text, as the file writes it, of the value at `path` under the block's outer keys of
    /// block `row` (a record's payload has no outer keys, so `path` is from the payload root).
    pub(crate) fn text_at(&self, row: usize, path: &[String]) -> Option<&str> {
        let under = &self.rows.get(row)?.under;
        let full: Vec<&str> = under.iter().chain(path).map(String::as_str).collect();
        match &self.save {
            Save::Story(story) => story.blocks().nth(row)?.get(&full),
            Save::Record(record) => (row == 0).then(|| record.get(&full)).flatten(),
        }
    }

    /// Make `edit` at `path` of block `row`: the text the block held before, or `None` where the
    /// edit changed nothing. A record's one block is its payload JSON, at row 0.
    fn edit(
        &mut self,
        row: usize,
        path: &[String],
        edit: &SaveEdit,
    ) -> Result<Option<String>, String> {
        let no_block = || tr!("The save holds no such block").to_string();
        match &self.save {
            Save::Story(story) => {
                let (Some(block), Some(tree)) = (story.blocks().nth(row), self.rows.get(row))
                else {
                    return Err(no_block());
                };
                // The edit is made on a copy, so a refusal leaves the block as it was.
                let mut edited = block.clone();
                let full: Vec<&str> = (tree.under.iter().chain(path))
                    .map(String::as_str)
                    .collect();
                match edit {
                    SaveEdit::Set(json) => edited.set(&full, json),
                    SaveEdit::Add(key, json) => edited.insert(&full, key.as_deref(), json),
                    SaveEdit::Remove => edited.remove(&full),
                }
                .map_err(|e| e.to_string())?;
                if edited.text == block.text {
                    return Ok(None);
                }
                let mut text = edited.text;
                Ok(self.swap_text(row, &mut text).then_some(text))
            }
            Save::Record(record) => {
                let Some(tree) = (row == 0).then_some(()).and(self.rows.first()) else {
                    return Err(no_block());
                };
                let mut edited = record.clone();
                let full: Vec<&str> = (tree.under.iter().chain(path))
                    .map(String::as_str)
                    .collect();
                match edit {
                    SaveEdit::Set(json) => edited.set(&full, json),
                    SaveEdit::Add(key, json) => edited.insert(&full, key.as_deref(), json),
                    SaveEdit::Remove => edited.remove(&full),
                }
                .map_err(|e| e.to_string())?;
                if edited.payload == record.payload {
                    return Ok(None);
                }
                let mut text = String::from_utf8_lossy(&edited.payload).into_owned();
                Ok(self.swap_text(0, &mut text).then_some(text))
            }
        }
    }

    /// The file a save writes: a story save over its blocks' texts, a record over its payload with
    /// a fresh checksum.
    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        match &self.save {
            Save::Story(story) => match &self.sealed {
                Some(sealed) => {
                    let mut file = sealed.story.clone();
                    file.jsav = story.clone();
                    file.save(&sealed.cipher).map_err(|e| e.to_string())
                }
                None => story.save().map_err(|e| e.to_string()),
            },
            Save::Record(record) => record.save().map_err(|e| e.to_string()),
        }
    }

    pub fn held_bytes(&self) -> usize {
        match &self.save {
            Save::Story(story) => story.blocks().map(|block| block.text.len()).sum(),
            Save::Record(record) => record.payload.len(),
        }
    }

    /// What row `k` is called, and the bytes of its text.
    pub(crate) fn row(&self, k: usize) -> Option<(String, usize)> {
        // A code block's id is the hash of its save structure's name.
        let hex =
            |hash: u32| (key_names().get(&hash).cloned()).unwrap_or_else(|| format!("{hash:08X}"));
        match &self.save {
            Save::Story(story) => {
                let block = story.blocks().nth(k)?;
                let label = if k < story.code.len() {
                    tr!("Code block {id}", id = hex(block.hash))
                } else {
                    tr!("Script block {id}", id = hex(block.hash))
                };
                Some((label, block.text.len()))
            }
            Save::Record(record) => {
                (k < self.rows.len()).then(|| (tr!("Payload").to_string(), record.payload.len()))
            }
        }
    }

    /// The status line of the row `sel` picks.
    pub(crate) fn picked(&self, sel: crate::state::SelectionKey) -> Option<String> {
        let (label, bytes) = self.row(usize::try_from(sel.row()?).ok()?)?;
        Some(tr_n!(
            "{row}: {count} byte of JSON",
            "{row}: {count} bytes of JSON",
            bytes,
            row = label
        ))
    }

    /// What the save is, in a line.
    pub(crate) fn whole(&self) -> String {
        match &self.save {
            Save::Story(story) => tr!(
                "GTA VI story save, code blocks: {code}, script blocks: {script}",
                code = story.code.len(),
                script = story.script.len()
            ),
            Save::Record(record) => tr!(
                "GTA VI save record {slot}: {title}",
                slot = record.header.slot,
                title = record.header.title
            ),
        }
    }

    /// What the save states beyond its rows, a line each.
    pub(crate) fn facts(&self) -> Vec<String> {
        let mut lines = vec![self.whole()];
        match &self.save {
            Save::Story(_) => {
                if self.sealed.is_some() {
                    lines.push(
                        tr!("A console story save: file 0 was deciphered with the game's executable, and a save writes it back under its header and tag, with file 1 beside it restated")
                            .to_string(),
                    );
                    lines.push(
                        tr!("The game resets every statistic of a save whose statistics block was edited")
                            .to_string(),
                    );
                }
                lines.push(
                    tr!("A save writes every block's text as it is held, so a save nothing edited is written as the same bytes")
                        .to_string(),
                );
                lines.push(
                    tr!("In the outline, a click on a value edits it as JSON, and a right-click on a row adds to it or takes it out")
                        .to_string(),
                );
            }
            Save::Record(record) => {
                let h = &record.header;
                let kind = match h.kind {
                    save::AsavKind::StorySave => tr!("a packed story save").to_string(),
                    save::AsavKind::Settings => tr!("settings").to_string(),
                    save::AsavKind::Profile => tr!("a profile record").to_string(),
                    save::AsavKind::Other(other) => {
                        tr!("kind {kind}, which was not measured", kind = other)
                    }
                };
                lines.push(tr!("Kind: {kind}", kind = kind));
                lines.push(tr!(
                    "Saved {seconds} seconds after 1970, UTC",
                    seconds = h.time
                ));
                lines.push(tr_n!(
                    "Payload: {count} byte",
                    "Payload: {count} bytes",
                    record.payload.len()
                ));
                if self.rows.is_empty() && h.kind == save::AsavKind::StorySave {
                    lines.push(
                        tr!("An enciphered story save: set the GTA VI install folder in Settings, then open it again to edit it")
                            .to_string(),
                    );
                } else if self.rows.is_empty() {
                    lines.push(tr!("The payload is not JSON text and is not decoded").to_string());
                } else {
                    lines.push(
                        tr!("In the outline, a click on a value edits it as JSON, and a right-click on a row adds to it or takes it out")
                            .to_string(),
                    );
                }
            }
        }
        lines
    }
}

impl AppState {
    /// Make `edit` at `path` of block `row` of the story save `doc`, as a step of its history.
    pub(crate) fn edit_gta6_save(
        &mut self,
        doc: DocumentId,
        row: usize,
        path: &[String],
        edit: &SaveEdit,
    ) -> Result<(), String> {
        let document = (self.document_mut(doc)).ok_or_else(|| tr!("its document is closed"))?;
        let DocPayload::Gta6Save(save) = &mut document.payload else {
            return Err(tr!("The save holds no such block").to_string());
        };
        let Some(before) = Arc::make_mut(save).edit(row, path, edit)? else {
            return Ok(());
        };
        let label = match edit {
            SaveEdit::Set(_) => tr!("Edit a save value"),
            SaveEdit::Add(..) => tr!("Add to a save"),
            SaveEdit::Remove => tr!("Remove from a save"),
        };
        let change = Change::Part {
            key: None,
            parts: vec![Box::new(BlockText { row, other: before })],
        };
        self.record(doc, label, change);
        Ok(())
    }

    /// Have the console story save `doc` write under the slot of the file `0` at `path`; the slot.
    /// It is no step of undo: the save is marked changed, and writes as that slot from then on.
    pub(crate) fn adopt_gta6_save_slot(
        &mut self,
        doc: DocumentId,
        path: &std::path::Path,
    ) -> Result<String, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let document = (self.document_mut(doc)).ok_or_else(|| tr!("its document is closed"))?;
        let DocPayload::Gta6Save(save) = &mut document.payload else {
            return Err(tr!("The save holds no such block").to_string());
        };
        let slot = Arc::make_mut(save).adopt(&bytes)?;
        document.mark_edited();
        Ok(slot)
    }

    /// Make `action` on the story save `doc`, as a step of its history.
    pub(crate) fn act_on_gta6_save(
        &mut self,
        doc: DocumentId,
        action: SaveAction,
    ) -> Result<(), String> {
        let document = (self.document_mut(doc)).ok_or_else(|| tr!("its document is closed"))?;
        let DocPayload::Gta6Save(save) = &mut document.payload else {
            return Err(tr!("The save holds no such block").to_string());
        };
        let Some((row, before)) = Arc::make_mut(save).act(&action)? else {
            return Ok(());
        };
        let change = Change::Part {
            key: None,
            parts: vec![Box::new(BlockText { row, other: before })],
        };
        self.record(doc, tr!("Edit a save value"), change);
        Ok(())
    }
}

/// The status line of the row picked, else what the save is.
pub(crate) fn summary(payload: &DocPayload, sel: crate::state::SelectionKey) -> String {
    let DocPayload::Gta6Save(doc) = payload else {
        return String::new();
    };
    doc.picked(sel).unwrap_or_else(|| doc.whole())
}

/// Whether the save has a row.
pub(crate) fn has_rows(payload: &DocPayload) -> bool {
    matches!(payload, DocPayload::Gta6Save(doc) if !doc.rows.is_empty())
}

/// How many members an object or an array holds; `None` for a value with none.
pub(crate) fn member_count(value: &Value) -> Option<usize> {
    match value {
        Value::Object(map) => Some(map.len()),
        Value::Array(items) => Some(items.len()),
        _ => None,
    }
}

#[cfg(test)]
mod story_tests;

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::state::{Document, DocumentKind};

    /// A story save of one code block and one script block, laid out by hand.
    fn story() -> Vec<u8> {
        let texts = [
            "{\"$0x00000001\":{\"$0x000000aa\":{\"$0x000000b1\":[1,2,3],\"$x\":1.500000}}}",
            "{\"$0x00000002\":{\"$0x000000bb\":{}}}",
        ];
        let mut bytes = b"JSAV".to_vec();
        for word in [3u32, 1, 1] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        // Two entries end at 0x38, so the texts start at 0x40, a CRLF between them.
        let offsets = [0x40, 0x40 + texts[0].len() + 2];
        for (k, hash) in [0xAAu32, 0xBB].into_iter().enumerate() {
            for word in [hash, 1, 0, offsets[k] as u32, texts[k].len() as u32] {
                bytes.extend_from_slice(&word.to_le_bytes());
            }
        }
        bytes.resize(0x40, 0);
        bytes.extend_from_slice(format!("{}\r\n{}", texts[0], texts[1]).as_bytes());
        bytes.resize(bytes.len().next_multiple_of(16), 0);
        bytes
    }

    fn document(bytes: &[u8]) -> Arc<Gta6SaveDocument> {
        let bodies = super::super::BodiesSession::default();
        match open(&bodies, bytes) {
            Ok(DocPayload::Gta6Save(doc)) => doc,
            Ok(other) => panic!("opened as {:?}", other.kind()),
            Err(e) => panic!("{e}"),
        }
    }

    fn path(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|key| (*key).to_owned()).collect()
    }

    /// A settings record, slot SAVE03, carrying `payload` as its body, written with a valid
    /// checksum so the strict reader accepts it.
    fn record(payload: &str) -> Vec<u8> {
        let header = save::AsavHeader {
            kind: save::AsavKind::Settings,
            word_0c: 1,
            word_10: 0,
            payload_offset: save::ASAV_HEADER as u32,
            stored_size: 0,
            size: 0,
            time: 0,
            title: "Profile Settings".to_owned(),
            slot: "SAVE03".to_owned(),
            checksum: 0,
            word_164: 0,
            size_again: 0,
        };
        save::Asav {
            header,
            payload: payload.as_bytes().to_vec(),
        }
        .save()
        .expect("the record writes")
    }

    #[test]
    fn a_story_save_opens_with_a_row_per_block_and_saves_as_the_same_bytes() {
        let bytes = story();
        assert!(is_save(&bytes));
        let doc = document(&bytes);
        let payload = DocPayload::Gta6Save(Arc::clone(&doc));
        assert_eq!(payload.kind(), DocumentKind::Gta6Save);
        assert!(has_rows(&payload));
        // A row holds what lies under the block's two outer keys.
        assert_eq!(doc.rows.len(), 2);
        assert_eq!(doc.rows[0].under, path(&["$0x00000001", "$0x000000aa"]));
        assert_eq!(doc.rows[0].value["$x"], 1.5);
        assert_eq!(member_count(&doc.rows[0].value["$0x000000b1"]), Some(3));
        assert_eq!(member_count(&doc.rows[0].value["$x"]), None);
        assert_eq!(doc.rows[1].value, serde_json::json!({}));
        assert!(doc
            .row(0)
            .is_some_and(|(label, _)| label.contains("000000AA")));
        assert!(doc
            .row(1)
            .is_some_and(|(label, _)| label.contains("000000BB")));
        assert_ne!(
            doc.row(0).map(|r| r.0.replace("AA", "BB")),
            doc.row(1).map(|r| r.0)
        );
        assert_eq!(doc.row(2), None);
        assert_eq!(
            summary(&payload, crate::state::SelectionKey::Row(9)),
            doc.whole()
        );
        assert_ne!(
            summary(&payload, crate::state::SelectionKey::Row(1)),
            doc.whole()
        );
        assert_eq!(doc.to_bytes().as_deref(), Ok(bytes.as_slice()));
    }

    #[test]
    fn a_packed_copy_and_a_file_that_is_no_save_are_told_apart() {
        assert!(!is_save(b"RSC7"));
        // A packed copy wraps a real record; opening it is refused, naming the slot it packs.
        let packed = save::Slayer1::write("", &record("{\"$v\":1}")).expect("a packed copy writes");
        assert!(is_save(&packed));
        let bodies = super::super::BodiesSession::default();
        let refused = open(&bodies, &packed)
            .err()
            .expect("a packed copy is refused");
        assert!(refused.contains("SAVE03"), "{refused}");
        // A record whose payload is not JSON opens but shows no row and takes no edit.
        let opaque = document(&record("not json at all"));
        assert!(!has_rows(&DocPayload::Gta6Save(Arc::clone(&opaque))));
        assert_eq!(opaque.facts().len(), 5);
        let mut held = (*opaque).clone();
        assert_eq!(
            held.edit(0, &[], &SaveEdit::Remove),
            Err(tr!("The save holds no such block").to_string())
        );
    }

    #[test]
    fn a_value_is_replaced_added_and_removed_and_the_save_written_opens_as_the_same_trees() {
        let bytes = story();
        let mut doc = (*document(&bytes)).clone();
        let x = path(&["$x"]);
        let list = path(&["$0x000000b1"]);
        // The digits typed are the digits written.
        let before = (doc.edit(0, &x, &SaveEdit::Set(" 2.250000 ".into())))
            .expect("a number")
            .expect("a changed block");
        assert_eq!(doc.text_at(0, &x), Some("2.250000"));
        assert_eq!(doc.rows[0].value["$x"], 2.25);
        for json in ["\"text\"", "true", "null"] {
            (doc.edit(0, &x, &SaveEdit::Set(json.into()))).expect("a value");
            assert_eq!(doc.text_at(0, &x), Some(json));
        }
        // The same text again is no edit, and text that is not JSON is refused and changes nothing.
        assert_eq!(doc.edit(0, &x, &SaveEdit::Set("null".into())), Ok(None));
        assert!(doc.edit(0, &x, &SaveEdit::Set("nul".into())).is_err());
        assert_eq!(doc.text_at(0, &x), Some("null"));
        (doc.edit(0, &list, &SaveEdit::Add(None, "null".into()))).expect("an element");
        let key = written_key("Health");
        assert_eq!(key, save::key_text("Health"));
        assert_eq!(written_key("$data"), "$data");
        (doc.edit(0, &[], &SaveEdit::Add(Some(key.clone()), "\"full\"".into()))).expect("a member");
        (doc.edit(0, &path(&["$0x000000b1", "0"]), &SaveEdit::Remove)).expect("an element out");
        (doc.edit(0, &x, &SaveEdit::Remove)).expect("a member out");
        let mut expected = serde_json::Map::new();
        expected.insert("$0x000000b1".to_owned(), serde_json::json!([2, 3, null]));
        expected.insert(key, Value::from("full"));
        let expected = Value::Object(expected);
        assert_eq!(doc.rows[0].value, expected);
        assert!(doc.edit(0, &x, &SaveEdit::Remove).is_err());
        assert!(doc.edit(9, &[], &SaveEdit::Remove).is_err());
        // What is written opens as the same trees, the block no edit touched as the same text.
        let again = document(&doc.to_bytes().expect("a story save is written"));
        assert_eq!(again.rows[0].value, expected);
        assert_eq!(again.rows[0].under, doc.rows[0].under);
        assert_eq!(again.text_at(1, &[]), Some("{}"));
        // The first text swapped back is the file as it was read.
        let mut payload = DocPayload::Gta6Save(Arc::new(doc));
        let mut step = BlockText {
            row: 0,
            other: before,
        };
        assert!(step.swap(&mut payload));
        let DocPayload::Gta6Save(undone) = &payload else {
            panic!("a save");
        };
        assert_eq!(undone.to_bytes().as_deref(), Ok(bytes.as_slice()));
        assert_eq!(undone.rows[0].value["$x"], 1.5);
        let mut gone = BlockText {
            row: 9,
            other: String::new(),
        };
        assert!(!gone.swap(&mut payload));
    }

    #[test]
    fn an_edit_in_the_app_is_a_step_of_undo_and_marks_the_save_changed() {
        let bytes = story();
        let mut state = AppState::new();
        let payload = open(&state.gta6.bodies, &bytes).expect("a save");
        let file = Some(PathBuf::from("SAVE01"));
        state
            .documents
            .push(Document::new(crate::state::DocumentId(1), file, payload));
        state.active_document = Some(crate::state::DocumentId(1));
        let x = path(&["$x"]);
        let text = |state: &AppState| match state
            .document(crate::state::DocumentId(1))
            .map(|d| &d.payload)
        {
            Some(DocPayload::Gta6Save(doc)) => doc.text_at(0, &x).map(str::to_owned),
            _ => None,
        };
        let dirty = |state: &AppState| {
            state
                .document(crate::state::DocumentId(1))
                .is_some_and(|d| d.dirty)
        };
        (state.edit_gta6_save(
            crate::state::DocumentId(1),
            0,
            &x,
            &SaveEdit::Set("7".into()),
        ))
        .expect("an edit");
        assert_eq!(text(&state).as_deref(), Some("7"));
        assert!(dirty(&state));
        // An edit that changes nothing is no step, and a refused one says why.
        (state.edit_gta6_save(
            crate::state::DocumentId(1),
            0,
            &x,
            &SaveEdit::Set("7".into()),
        ))
        .expect("no edit");
        assert!(state
            .edit_gta6_save(
                crate::state::DocumentId(1),
                0,
                &path(&["$nope"]),
                &SaveEdit::Remove
            )
            .is_err());
        assert!(state
            .edit_gta6_save(crate::state::DocumentId(2), 0, &x, &SaveEdit::Remove)
            .is_err());
        assert!(state.undo().is_some());
        assert_eq!(text(&state).as_deref(), Some("1.500000"));
        assert!(!dirty(&state));
        assert!(state.undo().is_none());
        assert!(state.redo().is_some());
        assert_eq!(text(&state).as_deref(), Some("7"));
    }
}
