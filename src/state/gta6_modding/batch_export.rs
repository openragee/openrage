//! GTA VI rows of Files written out in bulk as people open them, through the walk of the archives'
//! tables `openrage-cli rpf9 export` runs, as one job the jobs list shows and stops.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use or_cli::{Gta6BulkExport, Gta6BulkRoot, Gta6BulkSummary};
use or_io::container::rpf::{RpfVersion, RPF9_MAGIC};
use or_job::{Cancel, Progress, Report, Snapshot};

use crate::state::batch::Batch;
use crate::state::jobs::JobKind;
use crate::state::rpf_session::RpfEditSession;
use crate::state::{
    AppState, ArchiveId, ArchiveSource, DocPayload, DocumentId, GateOutcome, RpfNodeBacking,
    RpfNodeId, RpfSessionNode,
};

/// What a GTA VI export keeps, by kind label (none keeps every kind), and whether its textures
/// are written as DDS rather than PNG.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Gta6ExportChoice {
    pub(crate) kinds: Vec<String>,
    pub(crate) dds: bool,
}

impl Gta6ExportChoice {
    /// The kinds of GTA VI file the batch `kind` writes, as GTA V's batch takes its models or its dictionaries.
    pub(crate) fn of(kind: Batch) -> Self {
        let kinds: &[&str] = match kind {
            Batch::Gltf => &["drawable", "fragment", "drawable dictionary"],
            Batch::Pictures => &["texture dictionary"],
        };
        Self {
            kinds: kinds.iter().map(|k| k.to_string()).collect(),
            dds: false,
        }
    }
}

/// What an export of `rows` of `session` walks: each GTA VI archive whole, each folder of one as
/// its archive under the folder's path, each file of one as its row, labelled by its path in Files.
pub(crate) fn roots(session: &RpfEditSession, rows: &[RpfNodeId]) -> Vec<Gta6BulkRoot> {
    rows.iter().filter_map(|&row| root(session, row)).collect()
}

fn root(session: &RpfEditSession, row: RpfNodeId) -> Option<Gta6BulkRoot> {
    let node = session.node(row)?;
    match &node.backing {
        RpfNodeBacking::Archive { .. } => {
            let (file, base) = mount_of(session, node)?;
            Some(Gta6BulkRoot {
                label: label_of(session, node, &file)?,
                file,
                base,
                entry: None,
                under: None,
            })
        }
        RpfNodeBacking::ArchiveDir { archive_id } => {
            let archive = holder(session, node, *archive_id)?;
            let (file, base) = mount_of(session, archive)?;
            let label = label_of(session, archive, &file)?;
            let (at, folder) = (session.path_of(archive.id)?, session.path_of(row)?);
            let inside = folder.strip_prefix(at.as_str())?.trim_start_matches('/');
            Some(Gta6BulkRoot {
                under: Some(format!("{label}/{inside}")),
                label,
                file,
                base,
                entry: None,
            })
        }
        RpfNodeBacking::ArchiveFile {
            archive_id,
            entry_index,
            ..
        } => {
            let place = session
                .archive(*archive_id)?
                .archive
                .rpf9_place(*entry_index)?;
            let archive = holder(session, node, *archive_id)?;
            Some(Gta6BulkRoot {
                label: label_of(session, archive, &place.file)?,
                file: place.file,
                base: place.base,
                entry: Some(place.entry),
                under: None,
            })
        }
        _ => None,
    }
}

/// The path in Files of the archive `node`, or its file's name where it is the tree's root.
fn label_of(session: &RpfEditSession, node: &RpfSessionNode, file: &Path) -> Option<String> {
    let path = session.path_of(node.id)?;
    match path.is_empty() {
        false => Some(path),
        true => Some(file.file_name()?.to_string_lossy().into_owned()),
    }
}

/// The nearest archive above `node` whose id is `id`.
fn holder<'a>(
    session: &'a RpfEditSession,
    node: &RpfSessionNode,
    id: ArchiveId,
) -> Option<&'a RpfSessionNode> {
    let mut at = session.node(node.parent?)?;
    loop {
        if let RpfNodeBacking::Archive {
            archive_id: Some(found),
            ..
        } = &at.backing
        {
            if *found == id {
                return Some(at);
            }
        }
        at = session.node(at.parent?)?;
    }
}

/// The file the GTA VI archive `node` is read from and where its header is in it; `None` for an
/// archive of any other generation or held only in memory.
fn mount_of(session: &RpfEditSession, node: &RpfSessionNode) -> Option<(PathBuf, u64)> {
    let RpfNodeBacking::Archive {
        archive_id, source, ..
    } = &node.backing
    else {
        return None;
    };
    match source {
        ArchiveSource::Disk(Some(path)) => {
            let rpf9 = match archive_id.and_then(|id| session.archive(id)) {
                Some(slot) => slot.archive.version == RpfVersion::Rpf9,
                None => begins_rpf9(path),
            };
            rpf9.then(|| (path.clone(), 0))
        }
        ArchiveSource::Nested {
            parent_archive_id,
            parent_entry_index,
            ..
        } => {
            let parent = holder(session, node, *parent_archive_id)?;
            let (file, base) = mount_of(session, parent)?;
            let slot = session.archive(*parent_archive_id)?;
            let at = slot.archive.binary_entry(*parent_entry_index)?.file_offset;
            Some((file, base + at))
        }
        ArchiveSource::Disk(None) => None,
    }
}

/// Whether the file at `path` begins with an RPF9 header, read once per path: the menu asks every frame.
fn begins_rpf9(path: &Path) -> bool {
    static SEEN: std::sync::Mutex<BTreeMap<PathBuf, bool>> = std::sync::Mutex::new(BTreeMap::new());
    let mut seen = SEEN.lock().unwrap_or_else(|p| p.into_inner());
    *seen.entry(path.to_path_buf()).or_insert_with(|| {
        let mut head = [0u8; 4];
        std::fs::File::open(path).is_ok_and(|mut file| file.read_exact(&mut head).is_ok())
            && u32::from_le_bytes(head) == RPF9_MAGIC
    })
}

impl AppState {
    /// Whether `rows` of `doc` hold a GTA VI archive, a folder of one or a file of one.
    pub(crate) fn offers_gta6_export(&self, doc: DocumentId, rows: &[RpfNodeId]) -> bool {
        !self.gta6_export_roots(doc, rows).is_empty()
    }

    fn gta6_export_roots(&self, doc: DocumentId, rows: &[RpfNodeId]) -> Vec<Gta6BulkRoot> {
        match self.document(doc).map(|d| &d.payload) {
            Some(DocPayload::Rpf(rpf)) => roots(&rpf.session, rows),
            _ => Vec::new(),
        }
    }

    /// Write every GTA VI file under `rows` of `doc` into `folder` as `choice` says, each as people
    /// open it, as one job the jobs list shows and stops; `false`, doing nothing, where no row is
    /// of a GTA VI archive.
    pub(crate) fn gta6_batch_export(
        &mut self,
        doc: DocumentId,
        rows: &[RpfNodeId],
        folder: PathBuf,
        choice: Gta6ExportChoice,
    ) -> bool {
        let roots = self.gta6_export_roots(doc, rows);
        if roots.is_empty() {
            return false;
        }
        if let Some(what) = self.extract_jobs.running_noun() {
            self.show_error_toast(tr!(
                "{what} is running; export once it is done",
                what = what
            ));
            return true;
        }
        let in_install = (self.gta6_mods_install())
            .is_some_and(|install| super::mod_package::inside(&install, &folder));
        if in_install || super::mod_package::in_a_gta6_install(&folder) {
            self.show_error_toast(super::mod_package::in_game_folder(&folder));
            return true;
        }
        match self.gate_permits(Some(&folder)) {
            GateOutcome::Proceed => {}
            GateOutcome::Refused => return true,
            GateOutcome::Confirm(_) => {
                self.show_warning_toast(tr!(
                    "A batch does not ask to write into the game as shipped: choose a folder \
                     outside the install or in its mods overlay"
                ));
                return true;
            }
        }
        let reads: Vec<PathBuf> = (roots.iter().map(|r| r.file.clone()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let ask = Gta6BulkExport {
            out: folder.clone(),
            kinds: choice.kinds,
            open: true,
            dds: choice.dds,
            // A conversion holds more than the body the budget counts, so few convert at once.
            jobs: or_job::workers().min(4),
            memory: None,
            overwrite: false,
            dry_run: false,
        };
        let label = tr!("{count} row(s) as files people open", count = rows.len());
        self.extract_jobs.start(
            JobKind::Export,
            label,
            folder,
            reads,
            move |cancel, progress| exported(&roots, &ask, &cancel, &progress),
        );
        true
    }
}

/// The export run on the worker with the keys and names the app holds, as the report the jobs
/// list ends with.
fn exported(
    roots: &[Gta6BulkRoot],
    ask: &Gta6BulkExport,
    cancel: &Cancel,
    progress: &Progress,
) -> Report {
    use crate::state::rpf9_scan::rpf9_table;
    let started = Instant::now();
    let run = rpf9_table::keys().and_then(|keys| {
        let names = rpf9_table::resolver();
        or_cli::gta6_bulk_export(roots, ask, &keys, &names, cancel, progress)
    });
    let summary = run.unwrap_or_else(|why| Gta6BulkSummary {
        failures: vec![why],
        refused: 1,
        ..Gta6BulkSummary::default()
    });
    report(&summary, progress.snapshot().total, started.elapsed())
}

/// `summary` as the counts the jobs list and its toast say: a file converted or written as stored
/// is written, and a table that did not open is a failure.
fn report(summary: &Gta6BulkSummary, total: u64, elapsed: Duration) -> Report {
    let t = summary.total();
    let succeeded = t.converted + t.native;
    let failed = t.failed + summary.refused;
    let attempted = succeeded + t.skipped + failed;
    Report {
        counts: Snapshot {
            total: total.max(attempted),
            attempted,
            succeeded,
            skipped: t.skipped,
            failed,
            bytes: summary.bytes,
            item: String::new(),
        },
        cancelled: summary.cancelled,
        failures: summary.failures.clone(),
        elapsed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use or_cli::Gta6BulkTally;

    #[test]
    fn a_summary_reports_what_was_written_skipped_and_refused() {
        let mut summary = Gta6BulkSummary {
            refused: 1,
            bytes: 300,
            ..Gta6BulkSummary::default()
        };
        let tally = Gta6BulkTally {
            converted: 2,
            native: 3,
            failed: 1,
            skipped: 4,
            planned: 0,
        };
        summary.kinds.insert("drawable".to_string(), tally);
        let report = report(&summary, 5, Duration::ZERO);
        let c = &report.counts;
        assert_eq!((c.succeeded, c.skipped, c.failed), (5, 4, 2));
        assert_eq!(
            (c.attempted, c.total),
            (11, 11),
            "the total is never below the count"
        );
        assert_eq!(c.bytes, 300);
    }

    #[test]
    fn a_batch_of_models_or_pictures_keeps_the_gta_vi_kinds_it_names() {
        assert_eq!(
            Gta6ExportChoice::of(Batch::Pictures).kinds,
            ["texture dictionary"]
        );
        let models = Gta6ExportChoice::of(Batch::Gltf).kinds;
        assert!(models.iter().any(|k| k == "drawable dictionary"));
        assert!(!models.iter().any(|k| k == "texture dictionary"));
    }

    #[test]
    fn rows_of_no_gta_vi_archive_give_nothing_to_export() {
        let session = RpfEditSession::empty();
        assert!(roots(&session, &[session.root_id()]).is_empty());
        let dir = tempfile::tempdir().expect("a scratch folder");
        let path = dir.path().join("x.rpf");
        std::fs::write(&path, b"RPF7").expect("written");
        assert!(!begins_rpf9(&path));
        let path = dir.path().join("y.rpf");
        std::fs::write(&path, RPF9_MAGIC.to_le_bytes()).expect("written");
        assert!(begins_rpf9(&path));
    }
}
