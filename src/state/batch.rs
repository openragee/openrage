//! One export over many files: the rows selected in Files, each written into one folder, as one job.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use or_interchange::gltf::{self, Container};
use or_interchange::{ExtractOptions, LodSelection};
use or_job::Step;

use super::document::{DocumentId, RpfNodeId};
use super::extract_job::extension_of;
use super::jobs::JobKind;
use super::{AppState, DocPayload, GateOutcome};

/// What a batch writes of each file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Batch {
    /// Each model as a `.glb` named for it, as Export to glTF… writes one with nothing changed in its question.
    Gltf,
    /// The first level of each texture of each dictionary as a PNG, in a folder named for the dictionary.
    Pictures,
}

impl Batch {
    /// Whether a file called `name` is one this batch takes.
    pub fn takes(self, name: &str) -> bool {
        let ext = extension_of(name);
        match self {
            Batch::Gltf => matches!(ext.as_str(), "ydr" | "ydd" | "yft"),
            Batch::Pictures => ext == "ytd",
        }
    }

    /// Write what this makes of the file `name` into `folder`: the bytes written, or why nothing was.
    fn write(self, name: &str, bytes: &[u8], folder: &Path) -> Result<u64, String> {
        let stem = Path::new(name)
            .file_stem()
            .map_or_else(|| "file".to_string(), |s| s.to_string_lossy().into_owned());
        match self {
            Batch::Gltf => {
                let options = ExtractOptions {
                    lods: LodSelection::Highest,
                    textures: true,
                };
                let exported = or_interchange::export_scene(name, bytes, &stem, None, &options)?;
                let files = gltf::write(&exported.scene, &stem, Container::Glb);
                let dest = folder.join(format!("{stem}.glb"));
                std::fs::write(&dest, &files.primary)
                    .map_err(|e| format!("{}: {e}", dest.display()))?;
                Ok(files.primary.len() as u64)
            }
            Batch::Pictures => {
                or_io::gta5::texture_listing::export_pngs(name, bytes, &folder.join(&stem))
            }
        }
    }
}

impl AppState {
    /// The files among `rows` of `doc` that a batch of `kind` takes, each with its name, a folder or an archive walked down the rows it lists.
    pub fn batch_inputs(
        &self,
        doc: DocumentId,
        rows: &[RpfNodeId],
        kind: Batch,
    ) -> Vec<(RpfNodeId, String)> {
        let Some(DocPayload::Rpf(rpf)) = self.document(doc).map(|d| &d.payload) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut left: Vec<RpfNodeId> = rows.iter().rev().copied().collect();
        while let Some(row) = left.pop() {
            let Some(node) = rpf.session.node(row).filter(|_| seen.insert(row)) else {
                continue;
            };
            // ⚠ Only the rows already listed: an archive nobody has expanded holds none yet, so it adds nothing.
            let inside = rpf.session.children_of(row);
            if node.is_dir() || !inside.is_empty() {
                left.extend(inside.into_iter().rev());
            } else if kind.takes(&node.name) {
                out.push((row, node.name.clone()));
            }
        }
        out
    }

    /// Write what `kind` makes of each of `rows` into `folder`, as one job that Background jobs lists and cancels.
    ///
    /// ponytail: reads every file before the job starts, as a conversion of rows does; a selection is not an install, whose batches are `openrage-cli bulk`'s.
    pub fn batch_export(
        &mut self,
        doc: DocumentId,
        rows: &[RpfNodeId],
        kind: Batch,
        folder: PathBuf,
    ) {
        let gta6 = super::gta6_modding::batch_export::Gta6ExportChoice::of(kind);
        if self.gta6_batch_export(doc, rows, folder.clone(), gta6) {
            return;
        }
        let inputs = self.batch_inputs(doc, rows, kind);
        let Some(DocPayload::Rpf(rpf)) = self.document(doc).map(|d| &d.payload) else {
            return;
        };
        let read: Vec<(String, Arc<Vec<u8>>)> = (inputs.into_iter())
            .filter_map(|(row, name)| Some((name, rpf.session.bytes_for(row)?)))
            .collect();
        if read.is_empty() {
            return self.show_warning_toast(tr!("Nothing selected is a file this exports"));
        }
        if let Some(what) = self.bg.extract_jobs.running_noun() {
            return self.show_error_toast(tr!(
                "{what} is running; export once it is done",
                what = what
            ));
        }
        match self.gate_permits(Some(&folder)) {
            GateOutcome::Proceed => {}
            GateOutcome::Refused => return,
            GateOutcome::Confirm(_) => {
                return self.show_warning_toast(tr!(
                    "A batch does not ask to write into the game as shipped: choose a folder \
                     outside the install or in its mods overlay"
                ))
            }
        }
        let label = tr!("{count} file(s)", count = read.len());
        let dest = folder.clone();
        self.bg.extract_jobs.start(
            JobKind::Export,
            label,
            folder,
            Vec::new(),
            move |cancel, progress| {
                or_job::run(read, &cancel, &progress, |(name, bytes)| {
                    progress.now_on(name.clone());
                    match kind.write(&name, &bytes, &dest) {
                        Ok(written) => Step::Done(written),
                        Err(why) => Step::Failed(why),
                    }
                })
            },
        );
    }
}
