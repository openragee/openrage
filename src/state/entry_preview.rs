//! What the preview pane says about the selected archive row, without opening
//! it as a document.

use std::sync::Arc;

use or_io::container::rpf::BodyForm;

use super::document::{DocumentId, RpfNodeId};
use super::extract_job::{plan, TypeFilter};
use super::files_view::pictures::{PictureKind, PICTURE_LIMIT};
use super::rpf_session::RpfEditSession;
use super::{AppState, DocPayload, RpfNodeBacking};

/// Entries larger than this are described but not read.
///
/// The read is on a worker, but a preview follows the selection, so arrowing
/// through a folder starts one read per row: 4 MiB inflates in a few
/// milliseconds, where a 200 MB `.rpf` would hold the worker and the drive.
pub const READ_LIMIT: u64 = 4 * 1024 * 1024;

/// The read of a row's bytes, which the pane makes on a worker; `None` is a read that failed.
pub type BodyRead = Box<dyn FnOnce() -> Option<Vec<u8>> + Send>;

const TEXT_CHARS: usize = 16 * 1024;
const HEX_BYTES: usize = 512;
const IMAGE_SIDE: u32 = 4096;

const TEXT_EXTENSIONS: &[&str] = &[
    "xml", "meta", "txt", "dat", "ini", "lua", "json", "cfg", "csv", "log", "ide", "ipl", "gxt",
    "psc", "sps", "md",
];
pub const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "bmp", "tga"];

#[derive(Clone)]
pub enum PreviewBody {
    Folder {
        files: usize,
        folders: usize,
        bytes: u64,
        census: Vec<(String, usize)>,
    },
    Text {
        text: String,
        truncated: bool,
    },
    Image {
        width: u32,
        height: u32,
        rgba: Arc<Vec<u8>>,
    },
    Hex {
        head: Vec<u8>,
        total: usize,
    },
    /// A texture or a model, which the pane draws as its picture, made off the UI thread.
    Picture,
    /// Its bytes are being read on a worker.
    Reading,
    TooLarge,
    Unreadable,
}

#[derive(Clone)]
pub struct EntryPreview {
    pub name: String,
    pub path: String,
    pub size: Option<u64>,
    pub kind: String,
    pub stored_in: String,
    pub body: PreviewBody,
}

/// How a file's bytes are best shown: as text, as a picture, or as bytes.
///
/// ⚠ **The extension proposes and the bytes decide.** A `.dat` holding a
/// binary table is not text however it is named, so a NUL in the first few
/// kilobytes sends it to the hex view; and an image that will not decode is
/// shown as the bytes it is rather than as nothing.
pub fn classify(name: &str, bytes: &[u8]) -> PreviewBody {
    let ext = super::extract_job::extension_of(name);
    if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        if let Ok(img) = image::load_from_memory(bytes) {
            if img.width() <= IMAGE_SIDE && img.height() <= IMAGE_SIDE {
                let rgba = img.to_rgba8();
                return PreviewBody::Image {
                    width: rgba.width(),
                    height: rgba.height(),
                    rgba: Arc::new(rgba.into_raw()),
                };
            }
        }
    }
    let sniff = &bytes[..bytes.len().min(4096)];
    let looks_textual = !sniff.contains(&0) && std::str::from_utf8(sniff).is_ok()
        || std::str::from_utf8(sniff).is_err_and(|e| e.error_len().is_none());
    if looks_textual && (TEXT_EXTENSIONS.contains(&ext.as_str()) || !sniff.is_empty()) {
        let text = String::from_utf8_lossy(bytes);
        let truncated = text.chars().count() > TEXT_CHARS;
        return PreviewBody::Text {
            text: text.chars().take(TEXT_CHARS).collect(),
            truncated,
        };
    }
    PreviewBody::Hex {
        head: bytes[..bytes.len().min(HEX_BYTES)].to_vec(),
        total: bytes.len(),
    }
}

/// Offset, `per_line` bytes and their printable characters, per line.
pub fn hex_lines(bytes: &[u8], per_line: usize) -> Vec<String> {
    let per_line = per_line.max(1);
    bytes
        .chunks(per_line)
        .enumerate()
        .map(|(i, row)| line(i * per_line, row, per_line))
        .collect()
}

/// The most of 16, 8 or 4 bytes whose line fits `width` at `glyph` per character; 4 when none does.
pub fn bytes_per_line(width: f32, glyph: f32) -> usize {
    let chars = if glyph > 0.0 { width / glyph } else { 0.0 };
    // The offset, two spaces, each byte's two digits and a space, two spaces and its character.
    let fits = |n: usize| (8 + 2 + 3 * n - 1 + 2 + n) as f32 <= chars;
    [16, 8].into_iter().find(|&n| fits(n)).unwrap_or(4)
}

/// One line of sixteen bytes: `row`'s bytes, at `offset` into the file.
pub fn hex_line(offset: usize, row: &[u8]) -> String {
    line(offset, row, 16)
}

fn line(offset: usize, row: &[u8], per_line: usize) -> String {
    let hex: Vec<String> = row.iter().map(|b| format!("{b:02X}")).collect();
    let text: String = row
        .iter()
        .map(|&b| {
            if b.is_ascii_graphic() || b == b' ' {
                b as char
            } else {
                '.'
            }
        })
        .collect();
    let width = 3 * per_line - 1;
    format!("{offset:08X}  {:<width$}  {text}", hex.join(" "))
}

fn folder_body(session: &RpfEditSession, id: RpfNodeId) -> PreviewBody {
    let (mut files, mut folders, mut bytes) = (0, 0, 0u64);
    let mut stack = session.children_of(id);
    while let Some(at) = stack.pop() {
        let Some(node) = session.node(at) else {
            continue;
        };
        if node.is_dir() {
            folders += 1;
            stack.extend(session.children_of(at));
        } else {
            files += 1;
            bytes += session.size_for(at).unwrap_or(0);
        }
    }
    let mut census = super::extract_job::extension_census(session, id);
    census.truncate(6);
    PreviewBody::Folder {
        files,
        folders,
        bytes,
        census,
    }
}

fn stored_in(backing: &RpfNodeBacking) -> String {
    match backing {
        RpfNodeBacking::InMemoryFile { .. } => "Added in this session, not yet saved".to_string(),
        RpfNodeBacking::DiskFile { fs_path, .. } | RpfNodeBacking::DiskFolder { fs_path, .. } => {
            format!("On disk: {}", fs_path.display())
        }
        RpfNodeBacking::ArchiveFile { .. } => "Inside an archive".to_string(),
        RpfNodeBacking::Archive { .. } => "An archive".to_string(),
        _ => String::new(),
    }
}

/// Describe one row of an archive document from its tree, with the read its body waits on when it is small enough to show.
pub fn preview(
    session: &RpfEditSession,
    id: RpfNodeId,
) -> Option<(EntryPreview, Option<BodyRead>)> {
    let node = session.node(id)?;
    let path = session
        .path_of(id)
        .map(|p| format!("/{p}"))
        .unwrap_or_default();
    let held = (!node.is_dir()).then(|| session.size_for(id)).flatten();
    // A headerless row holding its loose form is listed by the sections it inflates to, as its Size column is.
    let size = held.and_then(|_| super::files_view::measured_bytes(session, id));
    let drawn = matches!(
        super::files_view::pictures::picture_kind(&node.name),
        Some(PictureKind::Texture | PictureKind::Model)
    );
    let mut read: Option<BodyRead> = None;
    let body = if node.is_dir() {
        folder_body(session, id)
    } else if drawn && held.is_some_and(|s| s <= PICTURE_LIMIT) {
        PreviewBody::Picture
    } else if held.is_some_and(|s| s > READ_LIMIT) {
        PreviewBody::TooLarge
    } else {
        match plan(session, id, &TypeFilter::All).into_iter().next() {
            Some(item) => {
                read = Some(Box::new(move || {
                    (item.read(BodyForm::Decoded))
                        .map_err(
                            |e| tracing::warn!(node_id = %id, error = %e, "preview read failed"),
                        )
                        .ok()
                }));
                PreviewBody::Reading
            }
            None => PreviewBody::Unreadable,
        }
    };
    let preview = EntryPreview {
        name: node.name.clone(),
        path,
        size,
        kind: super::files_view::kind_in_words(session, node),
        stored_in: stored_in(&node.backing),
        body,
    };
    Some((preview, read))
}

/// `preview` with the body `bytes` show and the kind their head names; `None` is a read that failed.
pub fn with_bytes(mut preview: EntryPreview, bytes: Option<&[u8]>) -> EntryPreview {
    preview.body = match bytes {
        Some(bytes) => {
            preview.kind =
                super::files_view::kind_by_head(std::mem::take(&mut preview.kind), bytes);
            classify(&preview.name, bytes)
        }
        None => PreviewBody::Unreadable,
    };
    preview
}

/// What holds row `id`'s bytes, by address, and its entry: bytes put into it, or a saved archive under it, change it.
pub fn backing_revision(session: &RpfEditSession, id: RpfNodeId) -> (usize, u32) {
    let Some(node) = session.node(id) else {
        return (0, 0);
    };
    match &node.backing {
        RpfNodeBacking::InMemoryFile { bytes }
        | RpfNodeBacking::DiskFile {
            override_bytes: Some(bytes),
            ..
        } => (Arc::as_ptr(bytes).addr(), 0),
        RpfNodeBacking::ArchiveFile {
            override_bytes: Some(bytes),
            entry_index,
            ..
        } => (Arc::as_ptr(bytes).addr(), *entry_index),
        RpfNodeBacking::ArchiveFile {
            archive_id,
            entry_index,
            ..
        } => (
            (session.archive(*archive_id)).map_or(0, |slot| Arc::as_ptr(&slot.archive).addr()),
            *entry_index,
        ),
        _ => (0, 0),
    }
}

impl AppState {
    /// The archive row the preview pane follows: the focus of the active
    /// archive, or of the archive the active document was opened out of.
    pub fn preview_target(&self) -> Option<(DocumentId, RpfNodeId)> {
        let active = self.active_document?;
        let doc = self.document(active)?;
        let archive = match (&doc.payload, doc.rpf_entry_binding.as_ref()) {
            (DocPayload::Rpf(_), _) => active,
            (_, Some(binding)) => binding.parent_doc_id,
            _ => return None,
        };
        let node = RpfNodeId(self.selection.selected(archive)?);
        match &self.document(archive)?.payload {
            DocPayload::Rpf(rpf) if rpf.session.node(node).is_some() => Some((archive, node)),
            _ => None,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Selecting a drawable in the tree previews it as a picture made off the
    /// UI thread and hands the viewport nothing: no document opens, no mesh is
    /// built for the active document, and the preview scene stays empty.
    #[test]
    fn browsing_a_drawable_loads_nothing_into_the_renderer() {
        use or_io::container::rpf::RpfBuilder;

        use crate::state::navigation::{resolve_path, Location, Resolved};
        use crate::state::DocumentKind;

        let drawable = [
            or_io::container::resource::Rsc7::header_from_entry_flags(0x10, 0x20).header_bytes(),
            vec![0u8; 32],
        ]
        .concat();
        let archive = RpfBuilder::default()
            .insert_with("models/props.ydr", drawable, false)
            .expect("add")
            .build()
            .expect("opens");

        let mut state = AppState::default();
        let doc = state.new_empty_document(DocumentKind::Rpf);
        let Some(DocPayload::Rpf(rpf)) = state.document_mut(doc).map(|d| &mut d.payload) else {
            panic!("an empty RPF document holds an RPF payload");
        };
        rpf.session = RpfEditSession::from_archive(archive).expect("session");
        let Resolved::Found(ydr) = resolve_path(&rpf.session, "models/props.ydr") else {
            panic!("the drawable is listed");
        };
        state.set_active_document(doc);

        state.navigate_to(Location {
            doc,
            node: ydr.raw(),
        });

        assert_eq!(state.preview_target(), Some((doc, ydr)));
        let Some(DocPayload::Rpf(rpf)) = state.document(doc).map(|d| &d.payload) else {
            panic!("the archive is still open");
        };
        assert!(
            matches!(
                preview(&rpf.session, ydr).expect("a preview").0.body,
                PreviewBody::Picture
            ),
            "a drawable previews as its picture"
        );
        assert!(rpf.entry_documents.is_empty(), "no entry document opened");
        assert_eq!(state.documents.len(), 1, "browsing opened a document");
        assert_eq!(state.active_document, Some(doc));
        assert!(crate::render::meshes::build_meshes_for_active_document(&state).is_empty());
        assert!(state.preview_scene.mesh_sources.is_empty());
        assert!(state.preview_scene.texture_sources.is_empty());
        assert!(state.preview_scene.skeleton_source.is_none());
    }
}
