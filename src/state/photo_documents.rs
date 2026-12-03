//! Files held as documents with no load job, tab or history, for a photograph of a model.

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};

use or_io::container::rpf::gta6_kinds::kind_label;
use or_io::container::rpf::{Gta6Mount, GtaViKeys, NameResolver, RPF9_SLOT};

use super::{document_io, AppState, Document, DocumentId, DocumentKind};

/// A GTA VI model to photograph: its name, the archive file it is in and where its body starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gta6Model {
    pub name: String,
    pub archive: PathBuf,
    pub offset: u64,
}

/// The deepest nesting of archives walked.
const MOST_NESTED: usize = 8;
/// The endings of a model's levels of detail, the most detailed first; a name with none is the model's own.
const DETAIL_LEVELS: [&str; 3] = ["_hi", "", "_mid"];
/// Endings of files that are no level of detail to photograph.
const NOT_MODELS: [&str; 3] = ["_lo", "_batchlod", "+hi"];

/// The model `leaf`, the last part of a path, is a level of detail of, and how detailed it is, 0
/// the most: `None` for a file with no name, for one that is no model to photograph, and for a
/// model `only` is given and does not hold.
fn level_of(leaf: &str, only: Option<&HashSet<String>>) -> Option<(String, usize)> {
    if leaf.starts_with("hash_") || NOT_MODELS.iter().any(|ending| leaf.ends_with(ending)) {
        return None;
    }
    let (model, level) = (DETAIL_LEVELS.iter().enumerate())
        .filter(|(_, ending)| !ending.is_empty())
        .find_map(|(level, ending)| Some((leaf.strip_suffix(ending)?, level)))
        .unwrap_or((leaf, 1));
    only.is_none_or(|only| only.contains(model))
        .then(|| (model.to_string(), level))
}

/// Every drawable and fragment whose path starts with `under`, in every archive below `root`,
/// nested ones included: one per model, at the most detailed level it has, in name order.
pub(crate) fn gta6_models(
    gta6: &crate::state::gta6::session::Gta6Session,
    root: &Path,
    under: &str,
    only: Option<&HashSet<String>>,
) -> Result<Vec<Gta6Model>, String> {
    Ok(gta6_models_and_kits(gta6, root, under, only, None)?.0)
}

/// [`gta6_models`], and in the same walk the ped catalogue of each kit `kits` names, by the
/// kit's name: the metadata body of that name in an archive that holds paths under `under`.
pub(crate) fn gta6_models_and_kits(
    gta6: &crate::state::gta6::session::Gta6Session,
    root: &Path,
    under: &str,
    only: Option<&HashSet<String>>,
    kits: Option<&HashSet<String>>,
) -> Result<(Vec<Gta6Model>, BTreeMap<String, Gta6Model>), String> {
    let keys = super::rpf9_scan::rpf9_table::keys(&gta6.rpf9)?;
    let names = super::rpf9_scan::rpf9_table::resolver();
    let mut archives = Vec::new();
    archives_under(root, &mut archives)
        .map_err(|e| format!("cannot read {}: {e}", root.display()))?;
    archives.sort();
    let (mut found, mut catalogues) = (BTreeMap::new(), BTreeMap::new());
    for path in &archives {
        let Ok(mut file) = File::open(path) else {
            continue;
        };
        let Ok(mut mount) = Gta6Mount::open_root(&mut file, &keys) else {
            continue;
        };
        mount.archive.resolve_names(&names);
        let mut walk = Walk {
            file: &mut file,
            keys: &keys,
            names: &names,
            archive: path,
            under,
            only,
            found: &mut found,
            kits,
            catalogues: &mut catalogues,
            labels: BTreeMap::new(),
        };
        walk.mount(&mount, "", 0);
        // A weapon's parts are found by the names of the bodies beside it.
        let labels = std::mem::take(&mut walk.labels);
        if !labels.is_empty() {
            super::gta6_names::add_labels(&gta6.install, path, labels);
        }
    }
    let models = found.into_values().map(|(_, model)| model).collect();
    Ok((models, catalogues))
}

fn archives_under(folder: &Path, archives: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            archives_under(&path, archives)?;
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("rpf"))
        {
            archives.push(path);
        }
    }
    Ok(())
}

/// `name` under `folder`, which is empty at an archive's root.
fn below(folder: &str, name: &str) -> String {
    match folder {
        "" => name.to_string(),
        folder => format!("{folder}/{name}"),
    }
}

/// One archive file's walk for the models under a path.
struct Walk<'a> {
    file: &'a mut File,
    keys: &'a GtaViKeys,
    names: &'a NameResolver,
    archive: &'a Path,
    under: &'a str,
    only: Option<&'a HashSet<String>>,
    /// Each model's most detailed level found so far, and how detailed it is.
    found: &'a mut BTreeMap<String, (usize, Gta6Model)>,
    /// The kits whose catalogues are looked for, and those found, by name.
    kits: Option<&'a HashSet<String>>,
    catalogues: &'a mut BTreeMap<String, Gta6Model>,
    /// The name of every model under the path, by where its body starts.
    labels: BTreeMap<u64, String>,
}

impl Walk<'_> {
    /// `folder` is the path of the nested archives walked to reach `mount`, which an entry's own name follows.
    fn mount(&mut self, mount: &Gta6Mount, folder: &str, depth: usize) {
        let extras = mount.archive.entry_extras();
        for (at, entry) in mount.archive.entries.iter().enumerate() {
            // A 20-byte row holds a headerless resource; only a 24-byte row can hold an archive.
            let Some(row) = extras.get(at).and_then(|extra| extra.nested) else {
                // An archive holds a path under the one asked for only where one path starts the other.
                let path = below(folder, &entry.display_name());
                let nested = entry.class.is_some()
                    && depth < MOST_NESTED
                    && (path.starts_with(self.under) || self.under.starts_with(&path))
                    && matches!(mount.entry_begins_archive(&mut *self.file, entry), Ok(true));
                if nested {
                    if let Ok(mut child) = mount.open_nested(&mut *self.file, entry, self.keys) {
                        child.archive.resolve_names(self.names);
                        self.mount(&child, &path, depth + 1);
                    }
                }
                continue;
            };
            let kind = kind_label(entry.class, Some(row.resource_type));
            let plain = entry.cipher.is_none() && entry.stored.is_none();
            let name = entry.display_name();
            if kind == "headerless metadata"
                && plain
                && self.kits.is_some_and(|k| k.contains(&name))
            {
                if let Some(start) = mount.absolute_start(entry) {
                    let kit = Gta6Model {
                        name: name.clone(),
                        archive: self.archive.to_path_buf(),
                        offset: start + RPF9_SLOT,
                    };
                    self.catalogues.insert(name, kit);
                }
                continue;
            }
            // A ped's part is a dictionary of one drawable; a vehicle's dictionary is no model of it.
            let model = match kind.as_ref() {
                "drawable" | "fragment" => true,
                "drawable dictionary" => self.kits.is_some(),
                _ => false,
            };
            if !model || entry.cipher.is_some() || entry.stored.is_some() {
                continue;
            }
            let path = below(folder, &entry.display_name());
            let Some(rest) = path.strip_prefix(self.under) else {
                continue;
            };
            let leaf = rest.rsplit('/').next().unwrap_or(rest);
            let Some(start) = mount.absolute_start(entry) else {
                continue;
            };
            self.labels.insert(start + RPF9_SLOT, leaf.to_string());
            let Some((name, level)) = level_of(leaf, self.only) else {
                continue;
            };
            if self
                .found
                .get(&name)
                .is_some_and(|(held, _)| *held <= level)
            {
                continue;
            }
            let model = Gta6Model {
                name: name.clone(),
                archive: self.archive.to_path_buf(),
                offset: start + RPF9_SLOT,
            };
            self.found.insert(name, (level, model));
        }
    }
}

impl AppState {
    /// `bytes` read as the file at `path` and held as a document that is not made active.
    pub fn hold_bytes(&mut self, path: &Path, bytes: &[u8]) -> Result<DocumentId, String> {
        let kind = DocumentKind::from_path(path).ok_or("not a kind of file OpenRage opens")?;
        let payload =
            document_io::parse_payload_with(&self.gta6, path, kind, bytes, self.keys.provider())?;
        let id = self.alloc_doc_id();
        self.documents
            .push(Document::new(id, Some(path.to_path_buf()), payload));
        Ok(id)
    }

    /// The GTA VI model at `model` read and held as a document that is not made active, its
    /// textures served by the packs under `root`.
    pub fn hold_gta6_model(
        &mut self,
        model: &Gta6Model,
        root: &Path,
    ) -> Result<DocumentId, String> {
        let view = super::rpf9_scan::View::Drawable;
        let path = super::rpf9_scan::body_path(&model.archive, model.offset, view);
        let crypto = self.keys.provider();
        let (payload, _) =
            document_io::parse_payload_from_path(&self.gta6, &path, DocumentKind::Hex, crypto)?;
        if !matches!(payload, super::DocPayload::Gta6Drawable(_)) {
            return Err("holds no model".into());
        }
        // A ped's part is a dictionary of one drawable, drawn only while it is selected.
        let entry = super::selection_lookup::ydd_first_entry_hash(&payload);
        let id = self.alloc_doc_id();
        self.documents.push(Document::new(id, Some(path), payload));
        if let Some(hash) = entry {
            (self.selection).select(id, super::SelectionKey::dict_entry(hash));
        }
        self.serve_textures_from(id, root);
        Ok(id)
    }

    /// `bytes` read as the resource file at `path` of `kind`, held by nobody: a photograph keeps what it parsed itself.
    pub fn parse_resource(
        &self,
        path: &Path,
        kind: DocumentKind,
        bytes: &[u8],
    ) -> Result<or_io::Asset, String> {
        match document_io::parse_payload_with(&self.gta6, path, kind, bytes, self.keys.provider())?
        {
            super::DocPayload::Resource(asset) => Ok(asset),
            _ => Err("not a resource file".into()),
        }
    }

    /// Drop documents [`Self::hold_bytes`] held, and what texture resolution kept about them.
    pub fn let_go(&mut self, ids: &[DocumentId]) {
        self.documents.retain(|doc| !ids.contains(&doc.id));
        for id in ids {
            self.forget_texture_resolution(*id);
        }
        if self.active_document.is_some_and(|id| ids.contains(&id)) {
            self.active_document = None;
        }
    }
}
