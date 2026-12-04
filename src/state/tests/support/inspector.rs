//! A drawable open in the inspector, and what its rows and grid show.

use crate::state::tests::support::resources::finish_load;
use crate::state::{drawable_mut, AppState, Change, DocumentId};
use egui::accesskit::Role;
use egui::epaint::ClippedShape;
use or_io::decl::Gen8;
use or_io::gta5::gen8::EntryData;
use or_io::gta5::{File as _, GtaDrawable, RmcDrawable};
use or_test_support::Corpus;
use std::path::{Path, PathBuf};

/// `path` opened as Open File opens it.
pub(crate) fn open(state: &mut AppState, path: &Path) -> DocumentId {
    state.load_file(path.to_path_buf());
    finish_load(state).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Where the first float a material carries is: its shader and its entry.
fn material_value_at(drawable: &RmcDrawable<Gen8>) -> Option<(usize, usize)> {
    let shaders = &drawable.shader_group.as_deref()?.shaders;
    shaders.iter().enumerate().find_map(|(shader, data)| {
        let entry = (data.entries.iter())
            .position(|e| matches!(&e.data, EntryData::Float(rows) if !rows.is_empty()))?;
        Some((shader, entry))
    })
}

/// The smallest staged Legacy drawable whose materials carry a float, copied where a save may write it.
pub(crate) fn drawable_with_a_material(dir: &Path) -> Option<(PathBuf, (usize, usize))> {
    let mut files = Corpus::new(env!("CARGO_MANIFEST_DIR"), "ydr").find();
    files.sort_by_key(|p| std::fs::metadata(p).map_or(u64::MAX, |m| m.len()));
    files.into_iter().find_map(|source| {
        let drawable = <GtaDrawable>::from_bytes(&std::fs::read(&source).ok()?).ok()?;
        let at = material_value_at(&drawable.base)?;
        let copy = dir.join(source.file_name()?);
        std::fs::copy(&source, &copy).ok()?;
        Some((copy, at))
    })
}

/// The row of the drawable `doc`'s grid whose label ends with `ending`: its label and its edit.
pub(crate) fn grid_row(
    state: &AppState,
    doc: DocumentId,
    ending: &str,
) -> (String, or_editor::Edit) {
    let doc = state.document(doc).expect("open");
    let (pack, root) = crate::state::described_root(doc).expect("a drawable is described");
    let image = doc.resource.as_ref().expect("the image it was read from");
    let summary = or_editor::Summary::of(&pack, &root, image.view(), 0).expect("a summary");
    let row = (summary.rows.iter())
        .find(|r| r.label.ends_with(ending))
        .unwrap_or_else(|| panic!("the grid shows no `…{ending}`"));
    (row.label.clone(), row.edit.expect("an editable row"))
}

/// Add 1.5 to the material value at `at`, as the material editor's Set does, and return what it holds now.
pub(crate) fn edit_a_material(
    state: &mut AppState,
    doc: DocumentId,
    (shader, entry): (usize, usize),
) -> f32 {
    let document = state.document_mut(doc).expect("open");
    let shaders = &mut drawable_mut(&mut document.payload, 0)
        .and_then(|d| d.shader_group.as_deref_mut())
        .expect("materials")
        .shaders;
    let before = shaders[shader].clone();
    let EntryData::Float(rows) = &mut shaders[shader].entries[entry].data else {
        panic!("the entry holds a texture");
    };
    rows[0].x += 1.5;
    let now = rows[0].x;
    let change = Change::part(format!("material 0 {shader}"), before, move |p| {
        (drawable_mut(p, 0)?.shader_group.as_deref_mut()?.shaders).get_mut(shader)
    });
    state.record(doc, "Set a material value", change);
    now
}

/// The inspector drawn frame by frame, and what a user clicks and drags in it.
#[derive(Default)]
pub(crate) struct Inspector {
    ctx: egui::Context,
    time: f64,
}

impl Inspector {
    pub(crate) fn frame(
        &mut self,
        state: &mut AppState,
        events: Vec<egui::Event>,
    ) -> Vec<ClippedShape> {
        // ⚠ A press held past egui's click duration is a drag, not a click.
        self.time += 0.1;
        let input = egui::RawInput {
            events,
            time: Some(self.time),
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 4000.0),
            )),
            ..Default::default()
        };
        let draw = |ui: &mut egui::Ui| crate::ui::panels::inspector::draw(ui, state);
        self.ctx.run_ui(input, draw).shapes
    }

    /// A drag of `by` points to the right across the value on the row labelled `label`.
    pub(crate) fn drag(&mut self, state: &mut AppState, label: &str, by: f32) {
        let to = self.press(state, label) + egui::vec2(by, 0.0);
        self.move_to(state, to);
        self.release(state, to);
    }

    /// A press on the value on the row labelled `label`, and where.
    fn press(&mut self, state: &mut AppState, label: &str) -> egui::Pos2 {
        let shapes = self.frame(state, Vec::new());
        let at = value_beside(&shapes, label)
            .unwrap_or_else(|| panic!("the inspector shows no value beside `{label}`"));
        let primary = egui::PointerButton::Primary;
        let moved = egui::Event::PointerMoved(at);
        self.frame(state, vec![moved, pointer(at, primary, true)]);
        at
    }

    /// The pressed pointer moved to `at`, a frame.
    fn move_to(&mut self, state: &mut AppState, at: egui::Pos2) {
        self.frame(state, vec![egui::Event::PointerMoved(at)]);
    }

    fn release(&mut self, state: &mut AppState, at: egui::Pos2) {
        let primary = egui::PointerButton::Primary;
        self.frame(state, vec![pointer(at, primary, false)]);
    }

    /// A click of `button` where the inspector paints `text`.
    pub(crate) fn click(&mut self, state: &mut AppState, text: &str, button: egui::PointerButton) {
        let shapes = self.frame(state, Vec::new());
        let at = (texts(&shapes).into_iter())
            .find(|(painted, _)| painted == text)
            .map(|(_, rect)| rect.center())
            .unwrap_or_else(|| panic!("the inspector paints no `{text}`"));
        let moved = egui::Event::PointerMoved(at);
        self.frame(state, vec![moved, pointer(at, button, true)]);
        self.frame(state, vec![pointer(at, button, false)]);
    }
}

fn pointer(pos: egui::Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Default::default(),
    }
}

/// Where egui painted the first text to the right of `label`, on its row.
fn value_beside(shapes: &[ClippedShape], label: &str) -> Option<egui::Pos2> {
    let texts = texts(shapes);
    let (_, at) = texts.iter().find(|(text, _)| text == label)?;
    (texts.iter())
        .filter(|(_, r)| r.min.x >= at.max.x && (r.center().y - at.center().y).abs() < 8.0)
        .min_by(|a, b| a.1.min.x.total_cmp(&b.1.min.x))
        .map(|(_, r)| r.center())
}

/// Every text egui painted, and the rectangle it covers.
pub(crate) fn texts(shapes: &[ClippedShape]) -> Vec<(String, egui::Rect)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(t) => {
                let rect = t.galley.rect.translate(t.pos.to_vec2());
                out.push((t.galley.text().to_string(), rect));
            }
            egui::Shape::Vec(inner) => inner.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    shapes.iter().for_each(|c| walk(&c.shape, &mut out));
    out
}

/// Every text `draw` lays out over three frames: its role and its words.
pub(crate) fn drawn_by(
    state: &mut AppState,
    draw: impl Fn(&mut egui::Ui, &mut AppState),
) -> Vec<(Role, String)> {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut texts = Vec::new();
    // egui lays some widgets out only on the second frame.
    for frame in 0..3 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 8000.0),
            )),
            time: Some(f64::from(frame) / 60.0),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| draw(ui, state));
        if let Some(update) = output.platform_output.accesskit_update {
            texts = (update.nodes.iter())
                .filter_map(|(_, node)| {
                    let text = node.label().or_else(|| node.value())?;
                    Some((node.role(), text.to_string()))
                })
                .collect();
        }
    }
    texts
}

/// A grid label's own field: `Base > LodGroup > LodDistances [0]` is `LodDistances`.
pub(crate) fn leaf(label: &str) -> &str {
    let last = label.rsplit(" > ").next().unwrap_or(label);
    match last.rsplit_once(" [") {
        Some((name, index)) if index.ends_with(']') => name,
        _ => last,
    }
}

/// Each text that writes `hash` another way than `0x` and eight digits: with `#`, `hash_`, bare, unpadded, in lower case or in decimal.
pub(crate) fn other_spellings(texts: &[(Role, String)], hash: u32) -> Vec<String> {
    let one = format!("0x{hash:08X}");
    let others = [
        format!("{hash:08X}"),
        format!("{hash:08x}"),
        format!("{hash:X}"),
        format!("{hash:x}"),
        hash.to_string(),
    ];
    (texts.iter())
        .filter(|(role, _)| *role != Role::TextRun)
        .filter(|(_, text)| {
            let rest = text.replace(&one, "");
            rest.split(|c: char| !c.is_ascii_alphanumeric())
                .map(|word| word.trim_start_matches("0x").trim_start_matches("0X"))
                .any(|word| others.iter().any(|other| word == other))
        })
        .map(|(_, text)| text.clone())
        .collect()
}
