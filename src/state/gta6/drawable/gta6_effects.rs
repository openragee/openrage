//! An `SGD5` effect container a scan found, read on a worker as a row of the job list with its
//! progress and Cancel; its effects then name GTA VI drawables' shaders and their parameters.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Mutex};

use or_io::container::rpf::{read_rpf9_body, Rpf9ScanFind};
use or_job::{Cancel, Progress};

use crate::state::gta6::session::Gta6Session;
use crate::state::jobs::{file_name, JobKind, Outcome, RunningJob, Then};
use crate::state::{AppState, DocPayload};

/// How an effects read ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectsEnded {
    /// How many effects the container holds.
    Read(usize),
    Stopped,
    Failed(String),
}

pub struct EffectsRead {
    doing: String,
    cancel: Cancel,
    progress: Progress,
    ended: Arc<Mutex<Option<EffectsEnded>>>,
}

impl EffectsRead {
    /// Read the container `find` of `archive`, at most `limit` bytes, on a worker.
    pub(in crate::state) fn start(
        gta6: Gta6Session,
        archive: &Path,
        find: Rpf9ScanFind,
        limit: u64,
    ) -> Self {
        let doing = tr!(
            "Reading the effects at {offset} of {archive}",
            offset = format!("{:#X}", find.offset),
            archive = file_name(archive),
        );
        let archive = archive.to_path_buf();
        Self::run(doing, move |cancel, progress| {
            effects(&gta6, &archive, find, limit, cancel, progress)
        })
    }

    /// Read every `SGD5` container a scan of `archive` finds, at most `limit` bytes each, on a worker.
    pub(in crate::state) fn every_container(gta6: Gta6Session, archive: &Path, limit: u64) -> Self {
        let doing = tr!(
            "Reading the effects of {archive}",
            archive = file_name(archive)
        );
        let archive = archive.to_path_buf();
        Self::run(doing, move |cancel, progress| {
            every_container(&gta6, &archive, limit, cancel, progress)
        })
    }

    fn run(
        doing: String,
        work: impl FnOnce(&Cancel, &Progress) -> Result<usize, String> + Send + 'static,
    ) -> Self {
        let read = Self {
            doing,
            cancel: Cancel::new(),
            progress: Progress::new(),
            ended: Arc::default(),
        };
        let (cancel, progress, ended) = (
            read.cancel.clone(),
            read.progress.clone(),
            Arc::clone(&read.ended),
        );
        std::thread::spawn(move || {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                match work(&cancel, &progress) {
                    Ok(count) => EffectsEnded::Read(count),
                    Err(_) if cancel.is_set() => EffectsEnded::Stopped,
                    Err(why) => EffectsEnded::Failed(why),
                }
            }))
            .unwrap_or_else(|_| {
                EffectsEnded::Failed("The effects read stopped unexpectedly".into())
            });
            *ended.lock().unwrap_or_else(|p| p.into_inner()) = Some(outcome);
        });
        read
    }

    /// The read while it runs, as the job list draws it.
    pub(in crate::state) fn job(&self) -> Option<RunningJob> {
        if self.ended().is_some() {
            return None;
        }
        Some(RunningJob {
            kind: JobKind::EffectsRead,
            doing: self.doing.clone(),
            fraction: Some(self.progress.snapshot().fraction()),
            detail: String::new(),
            stopping: self.cancel.is_set(),
        })
    }

    pub(in crate::state) fn stop(&self) {
        self.cancel.set();
    }

    pub(in crate::state) fn ended(&self) -> Option<EffectsEnded> {
        self.ended.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

impl Drop for EffectsRead {
    fn drop(&mut self) {
        self.cancel.set();
    }
}

/// The container's bytes read through a file that reports how far it has got and stops when asked.
fn effects(
    gta6: &Gta6Session,
    archive: &Path,
    find: Rpf9ScanFind,
    limit: u64,
    cancel: &Cancel,
    progress: &Progress,
) -> Result<usize, String> {
    let file = File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    progress.reached(0, find.span);
    let watched = Watched {
        file,
        cancel,
        progress,
        from: find.offset,
        span: find.span,
    };
    let (_, bytes) = read_rpf9_body(watched, find.offset, limit).map_err(|e| e.to_string())?;
    if cancel.is_set() {
        return Err(tr!("Stopped before it finished").to_string());
    }
    let platform =
        or_io::container::rpf::rpf9_platform_of(archive).unwrap_or(or_io::Platform::XboxSeries);
    let count = crate::state::gta6_resource::learn_effects(&gta6.bodies, &bytes, platform)?;
    crate::state::gta6_shaders::add_source(&gta6.drawable, archive, find.offset, &bytes, platform);
    Ok(count)
}

/// The effects of each `SGD5` container a scan of `archive` finds, the scan's place its progress.
fn every_container(
    gta6: &Gta6Session,
    archive: &Path,
    limit: u64,
    cancel: &Cancel,
    progress: &Progress,
) -> Result<usize, String> {
    use or_io::container::rpf::{Rpf9BodyKind, Rpf9Scan};
    let file = File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let mut scan = Rpf9Scan::new(&file, 0..u64::MAX).map_err(|e| e.to_string())?;
    let (len, mut learned) = (scan.file_len(), 0);
    let platform =
        or_io::container::rpf::rpf9_platform_of(archive).unwrap_or(or_io::Platform::XboxSeries);
    while let Some(find) = scan.next() {
        if cancel.is_set() {
            return Err(tr!("Stopped before it finished").to_string());
        }
        progress.reached(scan.position().min(len), len);
        let find = find.map_err(|e| e.to_string())?;
        if matches!(find.kind, Rpf9BodyKind::Sgd5 { .. }) {
            let (_, bytes) =
                read_rpf9_body(&file, find.offset, limit).map_err(|e| e.to_string())?;
            learned += crate::state::gta6_resource::learn_effects(&gta6.bodies, &bytes, platform)?;
            crate::state::gta6_shaders::add_source(
                &gta6.drawable,
                archive,
                find.offset,
                &bytes,
                platform,
            );
        }
    }
    Ok(learned)
}

/// The read of the effects of the GTA VI install folder's `shaders.rpf`, under the folder it was
/// started for; `None` beside a folder where none was started.
type InstallReadSlot = Option<(std::path::PathBuf, Option<EffectsRead>)>;

#[derive(Clone, Default)]
pub(super) struct InstallReadCache(Arc<Mutex<InstallReadSlot>>);

fn install_read(drawable: &super::DrawableSession) -> std::sync::MutexGuard<'_, InstallReadSlot> {
    drawable
        .install_read
        .0
        .lock()
        .unwrap_or_else(|p| p.into_inner())
}

/// The install folder's effects read while it runs, as the job list draws it.
pub(in crate::state) fn install_job(drawable: &super::DrawableSession) -> Option<RunningJob> {
    install_read(drawable).as_ref()?.1.as_ref()?.job()
}

/// Ask the install folder's effects read to stop.
pub(in crate::state) fn stop_install_read(drawable: &super::DrawableSession) {
    if let Some((_, Some(read))) = install_read(drawable).as_ref() {
        read.stop();
    }
}

/// A file whose reads past `from` count toward `span` bytes, and fail once the read is stopped.
struct Watched<'a> {
    file: File,
    cancel: &'a Cancel,
    progress: &'a Progress,
    from: u64,
    span: u64,
}

impl Read for Watched<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        // ⚠ Not `Interrupted`, which a reader retries forever.
        if self.cancel.is_set() {
            return Err(std::io::Error::other("stopped"));
        }
        let read = self.file.read(buf)?;
        let at = self.file.stream_position()?;
        let done = at.saturating_sub(self.from).min(self.span);
        self.progress.reached(done, self.span);
        Ok(read)
    }
}

impl Seek for Watched<'_> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.file.seek(to)
    }
}

impl AppState {
    /// Start reading the effects of the GTA VI install folder's `shaders.rpf` once for each folder
    /// set, unless the app already knows effects.
    fn start_install_effects(&self) {
        let Some((_, root)) = crate::state::gta_vi::install(&self.prefs) else {
            return;
        };
        if !crate::state::gta6_resource::kept_effects_ready(&self.gta6.bodies) {
            return;
        }
        let mut read = install_read(&self.gta6.drawable);
        if read.as_ref().is_some_and(|(tried, _)| tried == root) {
            return;
        }
        let archive = root.join("shaders.rpf");
        let start =
            !crate::state::gta6_resource::effects_known(&self.gta6.bodies) && archive.is_file();
        let started =
            start.then(|| EffectsRead::every_container(self.gta6.clone(), &archive, 1 << 30));
        *read = Some((root.clone(), started));
    }

    /// Say in the job list how each effects read that ended went.
    pub(in crate::state) fn poll_effects_reads(&mut self) {
        self.start_install_effects();
        let mut ended: Vec<EffectsEnded> = (self.documents.iter())
            .filter_map(|doc| match &doc.payload {
                DocPayload::Rpf9(scan) => scan.effects_ended(),
                _ => None,
            })
            .collect();
        // ⚠ Only by the state whose folder it was started for: another state of the process would
        // say the end in its own job list, and the one that asked would wait for it for ever.
        let root = crate::state::gta_vi::install(&self.prefs).map(|(_, root)| root);
        if let Some((_, read)) =
            (install_read(&self.gta6.drawable).as_mut()).filter(|(of, _)| root == Some(of))
        {
            if let Some(end) = read.as_ref().and_then(EffectsRead::ended) {
                ended.push(end);
                *read = None;
            }
        }
        for ended in ended {
            let (outcome, said) = match ended {
                EffectsEnded::Read(count) => (
                    Outcome::Done(Then::Nothing),
                    tr_n!(
                        "{count} effect read: GTA VI drawables name their shaders by it",
                        "{count} effects read: GTA VI drawables name their shaders by them",
                        count
                    ),
                ),
                EffectsEnded::Stopped => (
                    Outcome::Stopped(Then::Nothing),
                    tr!("Stopped before it finished").to_string(),
                ),
                EffectsEnded::Failed(why) => (
                    Outcome::Failed,
                    tr!("The effects were not read: {why}", why = why),
                ),
            };
            self.jobs.record(JobKind::EffectsRead, outcome, said);
        }
        crate::state::gta6_shaders::poll(&self.gta6.drawable, &mut self.jobs);
    }
}
