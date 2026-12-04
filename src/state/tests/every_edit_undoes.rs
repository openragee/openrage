//! Every edit undoes in the document it was made in: undone, the document is what it opened as, and another is untouched.

use egui::epaint::ClippedShape;
use or_io::desc::ScalarValue;

use crate::state::tests::support::archives::save;
use crate::state::tests::support::resources::{drawable, float_field};
use crate::state::{AppState, DocumentId, EditHistory};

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
