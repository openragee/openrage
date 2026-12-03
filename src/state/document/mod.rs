mod history;
mod image;
mod kind;
mod kind_name;
mod location;
mod material_baseline;
mod payload;
mod text;

pub use kind::{DocumentKind, TEXT_DOCUMENT_EXTENSIONS};
pub use material_baseline::{
    drawable_mut, enhanced_drawable_mut, enhanced_drawables_of, BaselineValue, MaterialAddress,
    MaterialBaseline, Slot,
};
pub use payload::{DocPayload, FxcDocument};
pub use text::{LineEnding, TextDocument, TextEncoding};

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::edit_history::Change;
use super::rpf_session::{RpfDocument, RpfEntryBinding, RpfTreeKind};

macro_rules! app_id {
    ($($name:ident($inner:ty)),* $(,)?) => {
        $(
            #[repr(transparent)]
            #[derive(
                Debug,
                Clone,
                Copy,
                PartialEq,
                Eq,
                PartialOrd,
                Ord,
                Hash,
                Default,
                serde::Serialize,
                serde::Deserialize,
            )]
            #[serde(transparent)]
            pub struct $name(pub $inner);

            impl $name {
                pub const fn raw(self) -> $inner {
                    self.0
                }
            }

            impl std::fmt::Display for $name {
                fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    self.0.fmt(f)
                }
            }
        )*
    };
}

app_id!(DocumentId(u64), RpfNodeId(u64), ArchiveId(u32));

mod script;

pub use script::{natives_dir, ScriptDocument};

pub mod gta6_script;

pub use gta6_script::Gta6ScriptDocument;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LoadingState {
    #[default]
    Idle,
    Loading,
    Saving,
    Error(String),
}

#[allow(clippy::large_enum_variant)]
mod meta;

pub use meta::{meta_schema, MetaDocument};

mod gta6_meta_names;

mod gta6_meta_strings;

pub use gta6_meta_strings::{DocumentStrings, STRING_NAMES_NEED_KEYS};

pub use gta6_meta_names::meta_names_from_the_text;
pub(crate) use gta6_meta_names::{hash_name_or_text, hash_text_name, meta_text_name};

mod rel;

pub use rel::RelDocument;

mod dat_table;

pub use dat_table::DatTable;

mod name_table;

pub use name_table::{name_table_bytes, name_table_text};

mod hex;

pub use hex::HexDocument;

#[derive(Debug, Clone)]
pub struct ResourceImage {
    pub data: Vec<u8>,
    pub virtual_size: usize,
    /// The RSC7 header the bytes were opened under, carried so a patched
    /// image goes back beneath the same one.
    pub seal: or_io::container::resource::Rsc7Seal,
}

impl ResourceImage {
    pub fn view(&self) -> or_io::desc::Image<'_> {
        or_io::desc::Image::new(&self.data, self.virtual_size)
    }

    pub fn view_mut(&mut self) -> or_io::desc::ImageMut<'_> {
        or_io::desc::ImageMut::new(&mut self.data, self.virtual_size)
    }

    pub fn to_resource_bytes(&self) -> Result<Vec<u8>, String> {
        use or_io::container::resource::{Compression, ResourceEnvelope, Rsc7};

        Rsc7::reseal(&self.data, &self.seal, Compression::default()).map_err(|e| e.to_string())
    }
}

pub struct Document {
    pub id: DocumentId,
    pub path: Option<PathBuf>,
    pub name: String,
    pub payload: DocPayload,
    pub rpf_entry_binding: Option<RpfEntryBinding>,
    pub dirty: bool,
    /// The workspace this document was in front of last, which its tab brings back.
    pub seen_in: Option<crate::state::Workspace>,
    /// Why no view may change or save this document, when none may.
    pub read_only: Option<&'static str>,
    pub resource: Option<Arc<ResourceImage>>,
    patched: bool,
    /// The image holds an edit the payload has not been read back from: a drag writes the image each frame and is read once it ends.
    unread: bool,
    edits: u64,
    payload_epoch: u64,
    /// Captured on first ask and dropped on save; see [`MaterialBaseline`].
    material_baseline: Option<MaterialBaseline>,
    /// The size of the image the payload was decoded from, which stands for the payload once the image goes.
    decoded_bytes: usize,
    rebuild: image::Rebuild,
    pub history: super::EditHistory,
    rpf9: Option<crate::state::rpf::Rpf9Session>,
}

impl Document {
    pub fn new(id: DocumentId, path: Option<PathBuf>, payload: DocPayload) -> Self {
        let name = path
            .as_ref()
            .and_then(|p| p.file_stem().and_then(|s| s.to_str()))
            .unwrap_or(tr!("Untitled"))
            .to_string();

        Self {
            id,
            path,
            name,
            payload,
            rpf_entry_binding: None,
            dirty: false,
            seen_in: None,
            read_only: None,
            resource: None,
            patched: false,
            unread: false,
            edits: 0,
            payload_epoch: 0,
            material_baseline: None,
            decoded_bytes: 0,
            rebuild: Default::default(),
            history: Default::default(),
            rpf9: None,
        }
    }

    /// Attach the owning app's RPF9 session so tree-opened documents show their tree path and name.
    pub(in crate::state) fn with_rpf9(mut self, rpf9: crate::state::rpf::Rpf9Session) -> Self {
        if let Some(shown) = self
            .path
            .as_deref()
            .and_then(|p| super::rpf_archive_open::tree_open::shown(&rpf9, p))
        {
            if let Some(stem) = shown.file_stem().and_then(|s| s.to_str()) {
                self.name = stem.to_string();
            }
        }
        self.rpf9 = Some(rpf9);
        self
    }

    pub(crate) fn rpf9_session(&self) -> Option<&crate::state::rpf::Rpf9Session> {
        self.rpf9.as_ref()
    }

    pub fn kind(&self) -> DocumentKind {
        self.payload.kind()
    }

    pub fn edit_epoch(&self) -> u64 {
        self.edits
    }

    /// The material baseline, captured on first ask.
    ///
    /// ⚠ **First ask is before any material edit and that is what makes it
    /// exact**: the editor is the only thing that mutates a material, and it
    /// calls this to draw before it can offer a change.
    pub fn material_baseline(&mut self) -> &MaterialBaseline {
        self.material_baseline
            .get_or_insert_with(|| MaterialBaseline::of(&self.payload))
    }

    pub fn with_resource(mut self, resource: Option<Arc<ResourceImage>>) -> Self {
        self.set_resource(resource);
        self
    }

    pub fn set_resource(&mut self, resource: Option<Arc<ResourceImage>>) {
        self.opened_as(resource.as_deref());
        self.decoded_bytes = resource.as_ref().map_or(0, |image| image.data.len());
        self.resource = resource;
        // ⚠ A new image comes with a payload decoded from it, as a live reload's does.
        self.payload_epoch = self.payload_epoch.wrapping_add(1);
    }

    /// The bytes this document holds on the CPU: the image it was read from, and its payload.
    pub fn held_bytes(&self) -> usize {
        let image = self.resource.as_ref().map_or(0, |image| image.data.len());
        let payload = match &self.payload {
            DocPayload::Text(text) | DocPayload::NameTable(text) => text.text.len_bytes(),
            DocPayload::Meta(meta) => meta.text.text.len_bytes() + meta.raw_bytes.len(),
            DocPayload::Bik(bik) => bik.bytes.len(),
            DocPayload::Hex(hex) => hex.bytes.len(),
            DocPayload::Compare(compared) => compared.held_bytes(),
            DocPayload::Awc(awc) => awc.held_bytes(),
            DocPayload::HeightMap(map) => map.max.len() + map.min.len() + map.water_mask.len(),
            DocPayload::DistantLights(lights) => {
                std::mem::size_of_val(lights.points.as_slice())
                    + std::mem::size_of_val(lights.groups.as_slice())
                    + 4 * 3 * lights.block_first_group.len()
            }
            DocPayload::WaterMap(map) => {
                std::mem::size_of_val(map.tiles.as_slice())
                    + std::mem::size_of_val(map.ref_ids.as_slice())
                    + std::mem::size_of_val(map.pools.as_slice())
                    + 16 * (map.river_points.len() + map.lake_boxes.len())
            }
            DocPayload::WorldBlanket(blanket) => 2 * blanket.cells.len(),
            DocPayload::NavPrecalc(precalc) => {
                precalc.bits.len()
                    + precalc
                        .cells
                        .iter()
                        .map(|c| 8 + 4 * c.entries())
                        .sum::<usize>()
            }
            DocPayload::DatTable(table) => table.held_bytes(),
            DocPayload::Rel(rel) => rel.held_bytes(),
            DocPayload::Gfx(movie) => movie.tags.iter().map(|t| t.body.len()).sum(),
            DocPayload::MoveNetwork(network) => {
                network.nodes.len() * std::mem::size_of::<or_io::mrf::MvNodeDef>()
            }
            DocPayload::Dds(texture) => texture.backing_store.len(),
            DocPayload::Ttpf(ttpf) => {
                std::mem::size_of_val(ttpf.pack.rows.as_slice())
                    + std::mem::size_of_val(ttpf.pack.entries.as_slice())
            }
            DocPayload::Fxc(fxc) => fxc.bytes.len(),
            DocPayload::Gxt2(gxt2) => gxt2
                .entries
                .iter()
                .map(|e| std::mem::size_of_val(e) + e.value.len())
                .sum(),
            DocPayload::Rpf(rpf) => rpf.session.held_bytes(),
            DocPayload::Rpf9(scan) => scan.held_bytes(),
            DocPayload::Resource(asset) => asset.heap_bytes(),
            // Counted as the image it was decoded from: nothing walks these values' heap.
            DocPayload::Ypdb(_)
            | DocPayload::Registered { .. }
            | DocPayload::Gta6Anim(_)
            | DocPayload::Gta6Drawable(_)
            | DocPayload::Gta6Expressions(_) => self.decoded_bytes,
            DocPayload::Gta6Text(text) => text.held_bytes(),
            DocPayload::Gta6AudioData(audio) => audio.held_bytes(),
            DocPayload::Gta6Save(save) => save.held_bytes(),
            DocPayload::Gta6Script(script) => script.held_bytes(),
        };
        image + payload
    }

    /// Mark an edit no step of the history holds, which leaves nothing before it to undo.
    ///
    /// ⚠ Reads back an image edit the payload lacks before the image goes, so
    /// a payload changed before this call while one was unread is read over:
    /// catch up before changing it, as `bake_anim_edits` does.
    pub fn mark_edited(&mut self) {
        self.catch_up();
        self.history.clear();
        self.resource = None;
        self.touch(false);
    }

    /// Mark `archive` written, with every archive nested in it; an install or a folder is saved once no other archive is left.
    pub fn archive_written(&mut self, archive: ArchiveId) {
        if let DocPayload::Rpf(rpf) = &mut self.payload {
            rpf.session.clear_archive_dirty(archive);
        }
        // ⚠ A row put back after the write would read an entry the file no longer holds there.
        if self.history.reads_an_archive() {
            self.history.clear();
        }
        if self.unwritten_archives() == Some(false) {
            self.dirty = false;
            self.history.saved_at(self.history.at());
        }
    }

    /// Whether an install's or a folder's tree holds an archive not yet written; `None` for any other document.
    ///
    /// ⚠ Such a tree writes a disk edit as it happens, so a delete, rename or
    /// move on disk leaves it nothing to save.
    fn unwritten_archives(&self) -> Option<bool> {
        match &self.payload {
            DocPayload::Rpf(rpf)
                if matches!(self.kind(), DocumentKind::GameRoot | DocumentKind::Folder) =>
            {
                Some(!rpf.session.dirty_archive_ids().is_empty())
            }
            _ => None,
        }
    }

    /// Hand the resource image to `edit`; `true` from it marks the document patched, its payload to be read back, and keeps the image as it was in a step called `label` that Undo puts back.
    ///
    /// ⚠ One call is one step, whatever `edit` changed in it: a run that patches several fields and replaces the file is undone whole, and a run that changed nothing makes none.
    pub fn patch_resource_image(
        &mut self,
        label: &str,
        edit: impl FnOnce(&mut ResourceImage) -> bool,
    ) -> bool {
        let Some(image) = self.resource.as_mut() else {
            return false;
        };
        let before = Arc::clone(image);
        if !edit(Arc::make_mut(image)) {
            return false;
        }
        self.record(label.to_string(), Change::Image { other: before });
        true
    }

    pub fn patched(&self) -> bool {
        self.patched && self.resource.is_some()
    }

    /// ⚠ Drops the material baseline: after a save the file is what the
    /// payload holds, and load-time values would make "reset to the file's
    /// value" undo work the user already committed.
    pub fn mark_saved(&mut self) {
        self.opened_as(None);
        self.dirty = false;
        self.patched = false;
        self.material_baseline = None;
        if self.history.reads_an_archive() {
            self.history.clear();
        }
        self.history.saved_at(self.history.at());
    }

    pub fn new_game_root(id: DocumentId, install_root: PathBuf, mut doc: RpfDocument) -> Self {
        doc.tree_kind = RpfTreeKind::GameRoot;
        let name = install_root
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("GTA V")
            .to_string();
        Self {
            name,
            ..Self::new(id, Some(install_root), DocPayload::Rpf(doc))
        }
    }

    pub fn new_folder(id: DocumentId, folder: PathBuf, mut doc: RpfDocument) -> Self {
        doc.tree_kind = RpfTreeKind::Folder;
        let name = folder
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(tr!("Folder"))
            .to_string();
        Self {
            name,
            ..Self::new(id, Some(folder), DocPayload::Rpf(doc))
        }
    }

    pub fn title(&self) -> String {
        if self.dirty {
            format!("{} *", self.name)
        } else {
            self.name.clone()
        }
    }

    /// Its file's name, extension included, or its name while it has no file.
    pub fn file_name(&self) -> String {
        let shown = self.rpf9.as_ref().and_then(|rpf9| {
            self.path
                .as_deref()
                .and_then(|p| super::rpf_archive_open::tree_open::shown(rpf9, p))
        });
        (shown.as_deref().or(self.path.as_deref()))
            .and_then(Path::file_name)
            .map_or_else(|| self.name.clone(), |n| n.to_string_lossy().into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mark_edited_is_the_only_way_a_document_becomes_dirty() {
        let root = or_test_support::workspace_root(env!("CARGO_MANIFEST_DIR"))
            .expect("the app crate sits in the workspace")
            .join("src");
        let mut offenders = Vec::new();
        walk_rust_files(&root, &mut |path, text| {
            for (n, line) in text.lines().enumerate() {
                let line = line.trim();
                if !line.ends_with(".dirty = true;") {
                    continue;
                }
                if line.starts_with("self.dirty") || line.starts_with("slot.dirty") {
                    continue;
                }
                offenders.push(format!("{}:{}: {line}", path.display(), n + 1));
            }
        });
        assert!(
            offenders.is_empty(),
            "these set a document dirty without dropping its resource image; \
             call `Document::mark_edited` instead:\n{}",
            offenders.join("\n")
        );
    }

    #[cfg(test)]
    fn walk_rust_files(dir: &std::path::Path, f: &mut impl FnMut(&std::path::Path, &str)) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk_rust_files(&path, f);
            } else if path.extension().is_some_and(|e| e == "rs") {
                if let Ok(text) = std::fs::read_to_string(&path) {
                    f(&path, &text);
                }
            }
        }
    }

    #[test]
    fn a_non_resource_never_yields_an_image_however_convincing_the_bytes() {
        // `.rpf` opens with the same RSC7-shaped magic check further along, so
        // the guard has to be the kind rather than the bytes.
        let rsc7 = {
            let mut bytes = vec![0u8; 64];
            bytes[0..4].copy_from_slice(&0x3743_5352u32.to_le_bytes());
            bytes
        };
        for kind in [DocumentKind::Rpf, DocumentKind::Text, DocumentKind::Meta] {
            assert!(
                crate::state::document_io::resource_image_for(kind, &rsc7).is_none(),
                "{kind:?} should never keep a resource image"
            );
        }
    }
}
