//! Every edit undoes in the document it was made in: undone, the document is what it opened as, and another is untouched.

use std::sync::Arc;

use egui::epaint::ClippedShape;
use or_io::container::resource::Rsc7;
use or_io::desc::ScalarValue;

use super::nested_archives_survive_a_save::save;
use crate::state::{AppState, DocPayload, Document, DocumentId, EditHistory, ResourceImage};

/// A Legacy drawable whose resource image is all zeros, at `path`.
pub(in crate::state) fn drawable(state: &mut AppState, path: &str) -> DocumentId {
    let format = or_io::gta5::formats::format("ydr").expect(".ydr is declared");
    let version = or_io::container::resource::ResourceType::Ydr
        .read_versions()
        .into_iter()
        .find(|v| format.target_of_version(*v) == Ok(or_io::Generation::Gen8))
        .expect("a Legacy .ydr version");
    let seal = Rsc7::invent_single_chunk_seal(version, 0x4000).expect("a seal");
    let data = vec![0; seal.total_size() as usize];
    let image = ResourceImage {
        virtual_size: data.len(),
        data,
        seal,
    };
    let id = state.alloc_doc_id();
    let payload = DocPayload::Resource(or_io::Asset::Drawable(Default::default()));
    let doc = Document::new(id, Some(path.into()), payload).with_resource(Some(Arc::new(image)));
    state.documents.push(doc);
    state.active_document = Some(id);
    id
}

/// The `n`th field of `doc`'s described grid that takes a float, with its label.
pub(in crate::state) fn float_field(
    state: &AppState,
    doc: DocumentId,
    n: usize,
) -> (String, or_editor::Edit) {
    let doc = state.document(doc).expect("open");
    let (pack, root) = crate::state::described_root(doc).expect("a drawable is described");
    let image = doc.resource.as_ref().expect("an image");
    let summary = or_editor::Summary::of(&pack, &root, image.view(), 0).expect("a summary");
    summary
        .rows
        .iter()
        .filter_map(|row| Some((row.label.clone(), row.edit?)))
        .filter(|(_, edit)| matches!(edit.kind, or_editor::EditKind::F32))
        .nth(n)
        .expect("the grid offers that many floats")
}

fn history(state: &AppState, doc: DocumentId) -> &EditHistory {
    &state.document(doc).expect("open").history
}

fn dirty(state: &AppState, doc: DocumentId) -> bool {
    state.document(doc).expect("open").dirty
}

#[test]
fn a_save_keeps_the_history_and_undoing_past_it_marks_the_document_unsaved() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let path = dir.path().join("probe.ydr");
    let mut state = AppState::new();
    state.documents.clear();
    let id = drawable(&mut state, &path.to_string_lossy());
    let (label, edit) = float_field(&state, id, 0);
    assert!(state.patch_scalar(id, &label, edit, ScalarValue::F32(3.0)));

    save(&mut state, id);
    assert!(
        path.is_file() && !dirty(&state, id),
        "the save did not write it"
    );
    assert!(
        history(&state, id).can_undo(),
        "the save emptied the history"
    );

    state.undo();
    assert!(
        dirty(&state, id),
        "undone past the save, it no longer matches its file"
    );
    state.redo();
    assert!(
        !dirty(&state, id),
        "redone to the save, it matches its file again"
    );
}

/// Whether the text a frame painted as `text` is set in italics, when anything painted it.
fn italic(shapes: &[ClippedShape], text: &str) -> Option<bool> {
    fn walk(shape: &egui::Shape, text: &str) -> Option<bool> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == text => Some(
                t.galley
                    .job
                    .sections
                    .iter()
                    .all(|section| section.format.italics),
            ),
            egui::Shape::Vec(inner) => inner.iter().find_map(|s| walk(s, text)),
            _ => None,
        }
    }
    shapes.iter().find_map(|c| walk(&c.shape, text))
}

#[test]
fn an_undone_step_in_the_history_panel_is_in_italics_as_well_as_dim() {
    let mut state = AppState::new();
    state.documents.clear();
    let id = drawable(&mut state, "probe.ydr");
    let (label, edit) = float_field(&state, id, 0);
    assert!(state.patch_scalar(id, &label, edit, ScalarValue::F32(1.0)));
    let step = format!("Set {label}");
    let mut screen = Screen::new(crate::ui::panels::history::draw);

    let shapes = screen.frame(&mut state, Vec::new());
    assert_eq!(
        italic(&shapes, &step),
        Some(false),
        "a step done is upright"
    );

    assert!(state.undo().is_some());
    let shapes = screen.frame(&mut state, Vec::new());
    assert_eq!(
        italic(&shapes, &step),
        Some(true),
        "a step undone differs from one done by its colour alone"
    );
    assert_eq!(italic(&shapes, "Opened probe.ydr"), Some(false));
}

/// One panel drawn frame by frame, and what a user clicks and types into it.
struct Screen {
    ctx: egui::Context,
    time: f64,
    draw: fn(&mut egui::Ui, &mut AppState),
}

impl Screen {
    fn new(draw: fn(&mut egui::Ui, &mut AppState)) -> Self {
        Self {
            ctx: egui::Context::default(),
            time: 0.0,
            draw,
        }
    }

    fn frame(&mut self, state: &mut AppState, events: Vec<egui::Event>) -> Vec<ClippedShape> {
        self.frame_with(state, events, egui::Modifiers::NONE)
    }

    fn frame_with(
        &mut self,
        state: &mut AppState,
        events: Vec<egui::Event>,
        modifiers: egui::Modifiers,
    ) -> Vec<ClippedShape> {
        // ⚠ A press held past egui's click duration is a drag, not a click.
        self.time += 0.1;
        let input = egui::RawInput {
            events,
            modifiers,
            time: Some(self.time),
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 800.0),
            )),
            ..Default::default()
        };
        self.ctx.run_ui(input, |ui| (self.draw)(ui, state)).shapes
    }
}
