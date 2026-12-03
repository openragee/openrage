//! The mission state tables of a GTA VI script body in the outline of its metadata document:
//! a row per state, by its name where one is known, opening into the records or the placed
//! elements it owns. Read from the document's current form, and read only.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::{Arc, Mutex};

use or_io::gta6::mission_tables::{Body, Run, StateTable, RECORD};

mod other;

use super::*;
use crate::state::MetaDocument;

/// The document last drawn, its tree and text revisions and its current form, `None` where that
/// does not write.
// ponytail: one document kept, so two edited outlines drawn by turns each encode every frame.
#[allow(clippy::type_complexity)]
static CURRENT: Mutex<Option<(DocumentId, u64, u64, Option<Arc<[u8]>>)>> = Mutex::new(None);

/// The edited document's current form, encoded once per revision; `None` where it does not write.
fn current_form(doc_id: DocumentId, meta: &MetaDocument) -> Option<Arc<[u8]>> {
    let key = (doc_id, meta.revision(), meta.text_revision);
    let mut kept = CURRENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((id, revision, text, form)) = kept.as_ref() {
        if (*id, *revision, *text) == key {
            return form.clone();
        }
    }
    let form: Option<Arc<[u8]>> = meta.to_bytes().ok().map(Arc::from);
    *kept = Some((key.0, key.1, key.2, form.clone()));
    form
}

/// The tables a state's run is followed through before the outline stops, against a table that owns itself.
const DEPTH: usize = 8;

/// The bytes a metadata document was read from.
fn raw(payload: &DocPayload) -> Option<&[u8]> {
    match payload {
        DocPayload::Meta(meta) => Some(&meta.raw_bytes),
        _ => None,
    }
}

/// Whether the document is a GTA VI body whose type table declares a state table; no record is read.
pub(crate) fn has_tables(payload: &DocPayload) -> bool {
    raw(payload)
        .and_then(|bytes| Body::open(bytes).ok())
        .is_some_and(|body| body.holds_tables())
}

/// A body's tables while they are drawn.
struct Tables<'a> {
    install: &'a crate::state::gta6::install::InstallSession,
    bytes: &'a [u8],
    body: &'a Body,
    tables: &'a [StateTable],
}

impl Tables<'_> {
    /// The table a state's run is records of.
    fn owned(&self, record: &or_io::gta6::mission_tables::StateRecord) -> Option<usize> {
        match self.body.run(self.bytes, self.tables, record)? {
            Run::Table(table) => Some(table),
            _ => None,
        }
    }

    /// A row per state of `rows` of table `table`, each opening into what it owns.
    fn states(
        &self,
        ui: &mut egui::Ui,
        id: egui::Id,
        table: usize,
        rows: Range<usize>,
        depth: usize,
    ) {
        let Some(records) = self.tables.get(table).and_then(|t| t.records.get(rows)) else {
            return;
        };
        for (k, record) in records.iter().enumerate() {
            let name = {
                // GTA VI's name snapshot names a key before the text does.
                let _names = or_io::meta::binary::hash_index::title_names();
                crate::state::hash_name_or_text(self.install, record.key)
            };
            let detail = match record.run {
                Some((block, offset)) => tr_n!(
                    "{count} element at {offset} of block {block}",
                    "{count} elements at {offset} of block {block}",
                    usize::from(record.count),
                    offset = format!("{offset:#X}"),
                    block = block + 1
                ),
                None => tr!("no element").to_string(),
            };
            let id = id.with(k);
            collapsing_row(
                ui,
                id,
                false,
                |ui, _| {
                    ui.label(name.as_str());
                    ui.add(detail_label(detail));
                },
                |ui| match self.body.run(self.bytes, self.tables, record) {
                    Some(Run::Table(to)) if depth < DEPTH => {
                        let from = record.run.map_or(0, |run| run.1 / RECORD);
                        let rows = from..from + usize::from(record.count);
                        self.states(ui, id, to, rows, depth + 1);
                    }
                    Some(Run::Placed(elements)) => {
                        for (at, element) in elements {
                            let [x, y, z] = element.position;
                            let [a, b, c] = element.rotation;
                            leaf_row(ui, |ui| {
                                ui.label(crate::state::gta6_names::said32(
                                    self.install,
                                    element.archetype,
                                ));
                                ui.add(detail_label(tr!(
                                    "at {at}: position {position}, rotation {rotation}, link {link}",
                                    at = format!("{at:#X}"),
                                    position = format!("{x:.3} {y:.3} {z:.3}"),
                                    rotation = format!("{a:.3} {b:.3} {c:.3}"),
                                    link = crate::state::gta6_names::said32(self.install, element.link)
                                )));
                            });
                        }
                    }
                    Some(Run::Other { element }) => {
                        ui.add(detail_label(tr_n!(
                            "{count} element of {size} bytes that is not placed in the world",
                            "{count} elements of {size} bytes each that are not placed in the world",
                            usize::from(record.count),
                            size = element
                        )));
                        other::rows(ui, id, self.install, self.bytes, self.body, record);
                    }
                    _ => {}
                },
            );
        }
    }
}

/// The body's state tables, each a collapsing row of its states, a table a state owns drawn
/// under that state; `false`, drawing nothing, for a document that declares no state table.
pub(crate) fn draw(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) -> bool {
    let Some(DocPayload::Meta(meta)) = state.document(doc_id).map(|d| &d.payload) else {
        return false;
    };
    // Every metadata document reaches here: only a body read with tables is encoded again.
    if !Body::open(&meta.raw_bytes).is_ok_and(|b| b.holds_tables()) {
        return false;
    }
    // An edit shows once the document writes; one that does not is drawn as the body was read.
    let current = meta.is_edited().then(|| current_form(doc_id, meta));
    let (bytes, as_read) = match &current {
        Some(Some(form)) => (&form[..], false),
        Some(None) => (meta.raw_bytes.as_slice(), true),
        None => (meta.raw_bytes.as_slice(), false),
    };
    let Some(body) = Body::open(bytes).ok().filter(Body::holds_tables) else {
        return false;
    };
    let tables = match body.tables(bytes) {
        Ok(tables) => tables,
        Err(e) => {
            ui.add(detail_label(tr!(
                "The mission state tables do not read: {e}",
                e = e
            )));
            return true;
        }
    };
    let drawn = Tables {
        install: &state.gta6.install,
        bytes,
        body: &body,
        tables: &tables,
    };
    let heading = if as_read {
        tr_n!(
            "{count} mission state table, as the body was read: an edit of the document is not shown here",
            "{count} mission state tables, as the body was read: an edit of the document is not shown here",
            tables.len()
        )
    } else {
        tr_n!(
            "{count} mission state table, as the document now stands",
            "{count} mission state tables, as the document now stands",
            tables.len()
        )
    };
    ui.add(detail_label(heading));
    let owned: HashSet<usize> = (tables.iter().flat_map(|t| &t.records))
        .filter_map(|record| drawn.owned(record))
        .collect();
    let id_root = ui.make_persistent_id(("hierarchy_gta6_mission", doc_id));
    for (k, table) in tables.iter().enumerate() {
        if owned.contains(&k) {
            continue;
        }
        let id = id_root.with(k);
        collapsing_row(
            ui,
            id,
            true,
            |ui, _| {
                ui.label(tr!(
                    "State table at {offset}",
                    offset = format!("{:#X}", table.offset)
                ));
                ui.add(detail_label(tr_n!(
                    "{count} state",
                    "{count} states",
                    table.records.len()
                )));
            },
            |ui| drawn.states(ui, id, k, 0..table.records.len(), 0),
        );
    }
    true
}
