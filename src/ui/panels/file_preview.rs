//! The preview pane: what the selected archive row is and holds, without
//! opening it as a document; a texture as its image and a model as a render.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Mutex;

use crate::render::RenderBridge;
use crate::state::entry_preview::{self, BodyRead, EntryPreview, PreviewBody};
use crate::state::files_view::{row_facts, RowFacts};
use crate::state::{AppState, DocPayload, DocumentId, RpfNodeId};
use crate::ui::panels::hierarchy::pictures::{picture, Shown};
use crate::ui::theme;

/// The longest side the pane's picture is made at, in pixels.
const PICTURE_SIDE: u32 = 512;

/// What a row's preview is built from: a change to any field rebuilds it.
#[derive(Clone, PartialEq)]
struct PreviewKey {
    doc: DocumentId,
    node: RpfNodeId,
    size: Option<u64>,
    /// The size listed for the row, `None` while a worker measures it.
    listed: Option<u64>,
    name: String,
    children: usize,
    /// The document's file and place in its history, which a save as or an undo moves.
    path: Option<PathBuf>,
    at: u64,
    /// What holds the row's bytes, which an edit of the same length or a saved archive changes.
    held: (usize, u32),
}

/// The last preview built, kept until the selection or the entry changes so a
/// frame does not re-read the bytes.
#[derive(Default)]
pub struct PreviewCache {
    key: Option<PreviewKey>,
    preview: Option<EntryPreview>,
    texture: Option<egui::TextureHandle>,
    /// The body of `key` a worker is reading.
    /// ⚠ Behind a lock only because a panel's state is shared across threads; one thread reads it.
    reading: Option<Mutex<Receiver<EntryPreview>>>,
}

impl crate::ui::panel_state::PanelState for PreviewCache {
    const KEY: &'static str = "file-preview";
}

impl PreviewCache {
    /// Show `head` for `key` now, and the body `read` gives once a worker has it.
    fn show(&mut self, key: PreviewKey, head: Option<EntryPreview>, read: Option<BodyRead>) {
        // ⚠ A read for the key before is dropped with its receiver, so what it sends is never shown.
        self.reading = match (&head, read) {
            (Some(head), Some(read)) => {
                let (tx, rx) = channel();
                let head = head.clone();
                std::thread::spawn(move || {
                    let bytes = read();
                    let _ = tx.send(entry_preview::with_bytes(head, bytes.as_deref()));
                });
                Some(Mutex::new(rx))
            }
            _ => None,
        };
        self.preview = head;
        self.texture = None;
        self.key = Some(key);
    }

    /// Take in the body the worker read, if it has.
    fn collect(&mut self) {
        let Some(reading) = &self.reading else {
            return;
        };
        let landed = match reading.lock() {
            Ok(rx) => rx.try_recv(),
            Err(_) => Err(TryRecvError::Disconnected),
        };
        match landed {
            Ok(read) => self.preview = Some(read),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                if let Some(preview) = &mut self.preview {
                    preview.body = PreviewBody::Unreadable;
                }
            }
        }
        self.reading = None;
        self.texture = None;
    }
}

fn key_of(state: &AppState, doc: DocumentId, node: RpfNodeId) -> Option<PreviewKey> {
    let document = state.document(doc)?;
    let DocPayload::Rpf(rpf) = &document.payload else {
        return None;
    };
    let row = rpf.session.node(node)?;
    Some(PreviewKey {
        doc,
        node,
        size: rpf.session.size_for(node),
        listed: crate::state::files_view::measured_bytes(&rpf.session, node),
        name: row.name.clone(),
        children: row.children.len(),
        path: document.path.clone(),
        at: document.history.at(),
        held: entry_preview::backing_revision(&rpf.session, node),
    })
}

/// The preview of `target`, rebuilt only when that or the row changed; its bytes are read on a worker.
fn current_for(
    state: &mut AppState,
    target: Option<(DocumentId, RpfNodeId)>,
) -> Option<EntryPreview> {
    let (doc, node) = target?;
    let key = key_of(state, doc, node)?;
    let mut cache = state.panels.take::<PreviewCache>();
    if cache.key.as_ref() != Some(&key) {
        let built = match state.document(doc).map(|d| &d.payload) {
            Some(DocPayload::Rpf(rpf)) => entry_preview::preview(&rpf.session, node),
            _ => None,
        };
        let (head, read) = built.unzip();
        cache.show(key, head, read.flatten());
    }
    cache.collect();
    let out = cache.preview.clone();
    state.panels.put(cache);
    out
}

pub fn draw(ui: &mut egui::Ui, state: &mut AppState, bridge: Option<&mut RenderBridge>) {
    let target = state.preview_target();
    draw_for(ui, state, bridge, target);
}

/// The pane for the row `target`, which the Files view makes its folder when no row is selected.
pub fn draw_for(
    ui: &mut egui::Ui,
    state: &mut AppState,
    bridge: Option<&mut RenderBridge>,
    target: Option<(DocumentId, RpfNodeId)>,
) {
    let Some(preview) = current_for(state, target) else {
        ui.add_space(theme::SPACING_RELAXED);
        ui.vertical_centered(|ui| {
            ui.label(
                egui::RichText::new(egui_phosphor::regular::EYE)
                    .size(28.0)
                    .color(theme::TEXT_DISABLED),
            );
            ui.label(
                egui::RichText::new(tr!("Select a file or folder in an archive to preview it"))
                    .color(theme::TEXT_SECONDARY),
            );
        });
        return;
    };
    let facts = target.and_then(
        |(doc, node)| match state.document(doc).map(|d| &d.payload) {
            Some(DocPayload::Rpf(rpf)) => row_facts(&rpf.session, node),
            _ => None,
        },
    );
    let measuring = target.is_some_and(|(doc, node)| {
        matches!(state.document(doc).map(|d| &d.payload),
            Some(DocPayload::Rpf(rpf)) if crate::state::files_view::measured_bytes(&rpf.session, node).is_none())
    });
    if measuring {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(30));
    }

    ui.label(egui::RichText::new(&preview.name).strong());
    egui::Grid::new("file_preview_facts")
        .num_columns(2)
        .spacing([10.0, 2.0])
        .show(ui, |ui| {
            for (label, value) in facts_of(&preview, facts.as_ref()) {
                ui.label(
                    egui::RichText::new(label)
                        .small()
                        .color(theme::TEXT_SECONDARY),
                );
                ui.add(egui::Label::new(egui::RichText::new(value).small()).truncate());
                ui.end_row();
            }
        });
    ui.separator();

    egui::ScrollArea::both()
        .id_salt("file_preview_body")
        .auto_shrink([false, false])
        .show(ui, |ui| draw_body(ui, state, bridge, target, &preview));
}

/// The facts the pane lists over the body: the row's columns that apply, and where it is.
fn facts_of(preview: &EntryPreview, facts: Option<&RowFacts>) -> Vec<(&'static str, String)> {
    let mut out = vec![(tr!("Type"), preview.kind.clone())];
    if let Some(size) = preview.size {
        out.push((
            tr!("Size"),
            tr!(
                "{human} ({bytes} bytes)",
                human = or_job::human_bytes(size),
                bytes = size
            ),
        ));
    }
    if let Some(facts) = facts {
        if let Some(stored) = facts.stored.filter(|&s| Some(s) != preview.size) {
            out.push((tr!("Stored size"), or_job::human_bytes(stored)));
        }
        if let Some(compression) = facts.compression {
            out.push((tr!("Compression"), compression.to_string()));
        }
        if let Some(encryption) = facts.encryption {
            out.push((tr!("Encryption"), encryption.to_string()));
        }
        match (facts.edition, facts.version) {
            (Some(edition), Some(version)) => out.push((
                tr!("Edition"),
                tr!(
                    "{edition}, version {version}",
                    edition = edition,
                    version = version
                ),
            )),
            (None, Some(version)) => out.push((tr!("Version"), version.to_string())),
            _ => {}
        }
    }
    out.push((tr!("Path"), preview.path.clone()));
    if !preview.stored_in.is_empty() {
        out.push((tr!("Stored"), preview.stored_in.clone()));
    }
    out
}

fn draw_body(
    ui: &mut egui::Ui,
    state: &mut AppState,
    bridge: Option<&mut RenderBridge>,
    target: Option<(DocumentId, RpfNodeId)>,
    preview: &EntryPreview,
) {
    let dim = |ui: &mut egui::Ui, text: &str| {
        ui.label(
            egui::RichText::new(text)
                .small()
                .color(theme::TEXT_SECONDARY),
        );
    };
    match &preview.body {
        PreviewBody::Folder {
            files,
            folders,
            bytes,
            census,
        } => {
            dim(
                ui,
                &tr!(
                    "{files} file(s) and {folders} folder(s) loaded, {size}",
                    files = files,
                    folders = folders,
                    size = or_job::human_bytes(*bytes)
                ),
            );
            for (ext, count) in census {
                let ext = if ext.is_empty() { tr!("(none)") } else { ext };
                ui.label(
                    egui::RichText::new(format!(".{ext}  {count}"))
                        .small()
                        .monospace(),
                );
            }
        }
        PreviewBody::Text { text, truncated } => {
            ui.add(
                egui::Label::new(egui::RichText::new(text).small().monospace()).selectable(true),
            );
            if *truncated {
                dim(ui, tr!("… the rest is in the file; open it to read it all"));
            }
        }
        PreviewBody::Image {
            width,
            height,
            rgba,
        } => {
            let mut cache = state.panels.take::<PreviewCache>();
            let texture = cache.texture.get_or_insert_with(|| {
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [*width as usize, *height as usize],
                    rgba,
                );
                ui.ctx()
                    .load_texture("file-preview", image, egui::TextureOptions::LINEAR)
            });
            let size = egui::vec2(*width as f32, *height as f32);
            let fit = (ui.available_width() / size.x).min(1.0);
            ui.image((texture.id(), size * fit));
            state.panels.put(cache);
            dim(ui, &format!("{width} × {height}"));
        }
        PreviewBody::Picture => {
            let Some((doc, node)) = target else {
                return;
            };
            match picture(ui.ctx(), state, bridge, doc, node, PICTURE_SIDE) {
                Shown::Ready { id, size } => {
                    let fit = (ui.available_width() / size.x).min(2.0);
                    ui.image((id, size * fit));
                }
                Shown::Waiting => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        dim(ui, tr!("Drawing it…"));
                    });
                }
                Shown::None => dim(
                    ui,
                    tr!("OpenRage could not draw it here; open it to see it in its own view"),
                ),
            }
        }
        PreviewBody::Hex { head, total } => {
            let font = egui::TextStyle::Monospace.resolve(ui.style());
            let glyph = ui.ctx().fonts_mut(|f| f.glyph_width(&font, '0'));
            let per_line = entry_preview::bytes_per_line(ui.available_width(), glyph);
            for line in entry_preview::hex_lines(head, per_line) {
                ui.label(egui::RichText::new(line).small().monospace());
            }
            if head.len() < *total {
                dim(
                    ui,
                    &tr!(
                        "first {count} of {total} bytes",
                        total = total,
                        count = head.len()
                    ),
                );
            }
        }
        PreviewBody::Reading => {
            ui.horizontal(|ui| {
                ui.spinner();
                dim(ui, tr!("Reading…"));
            });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(30));
        }
        PreviewBody::TooLarge => dim(
            ui,
            &tr!(
                "Larger than {size} — open it or extract it to look inside",
                size = or_job::human_bytes(entry_preview::READ_LIMIT)
            ),
        ),
        PreviewBody::Unreadable => dim(ui, tr!("Its bytes could not be read")),
    }
}
