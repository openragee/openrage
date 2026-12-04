//! The search index of the active install: loaded, built, updated and asked on workers, so neither
//! a whole-install build nor a large index stalls a frame.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

use or_io::container::rpf::crypto::RpfCryptoProvider;
use or_io::container::rpf::RpfVersion;
use or_title::install::search_index::{
    self, BuildOptions, BuildProgress, Hit, Kind, Query, SearchIndex, Summary,
};

use super::jobs::{JobKind, RunningJob};
use super::memory::vec_bytes;
use super::navigation::Arrival;
use super::Selection;

/// How many hits one query hands the panel.
const MOST_HITS: usize = 2_000;

struct Build {
    rx: Receiver<Result<Summary, String>>,
    progress: Arc<BuildProgress>,
    stop: Arc<AtomicBool>,
}

/// The index of the active install, the query asked of it and what it answered.
pub struct IndexSession {
    /// Whether the panel shows the index rather than the scan.
    pub shown: bool,
    pub text: String,
    /// Which of [`Kind::ALL`] a query asks for; none ticked asks for every kind.
    pub kinds: [bool; 5],
    pub lang: String,
    /// Whether a build writes binary metadata as XML and indexes it.
    pub metadata: bool,
    pub hits: Vec<Hit>,
    pub error: Option<String>,
    pub selection: Selection,
    /// The install the index is of.
    pub root: Option<PathBuf>,
    pub index: Option<Arc<SearchIndex>>,
    /// What the last build did, as a sentence.
    pub built: Option<String>,
    loading: Option<Receiver<Result<SearchIndex, String>>>,
    build: Option<Build>,
    asking: Option<Receiver<Result<Vec<Hit>, String>>>,
}

impl Default for IndexSession {
    fn default() -> Self {
        Self {
            shown: false,
            text: String::new(),
            kinds: [true; 5],
            lang: String::new(),
            metadata: false,
            hits: Vec::new(),
            error: None,
            selection: Selection::default(),
            root: None,
            index: None,
            built: None,
            loading: None,
            build: None,
            asking: None,
        }
    }
}

/// Where the index of the install at `root` is kept; `None` with no configuration folder.
pub fn index_file(root: &Path) -> Option<PathBuf> {
    super::prefs::config_root().map(|config| search_index::index_path(&config, root))
}

impl IndexSession {
    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }

    pub fn is_building(&self) -> bool {
        self.build.is_some()
    }

    pub fn is_asking(&self) -> bool {
        self.asking.is_some()
    }

    /// Follow the active install: another one drops what was held and loads its index, if one was built.
    pub fn follow(&mut self, root: Option<&Path>) {
        if self.root.as_deref() == root {
            return;
        }
        self.stop_build();
        *self = Self {
            shown: self.shown,
            text: std::mem::take(&mut self.text),
            kinds: self.kinds,
            lang: std::mem::take(&mut self.lang),
            metadata: self.metadata,
            root: root.map(Path::to_path_buf),
            ..Self::default()
        };
        if let Some(root) = root {
            self.load(root);
        }
    }

    fn load(&mut self, root: &Path) {
        let Some(path) = index_file(root).filter(|path| path.is_file()) else {
            return;
        };
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(SearchIndex::open(&path).map_err(|e| e.to_string()));
        });
        self.loading = Some(rx);
    }

    /// Build the index of the followed install on a worker; `update` carries every file on disk
    /// whose size and time are those the index holds, without opening it.
    pub(crate) fn start_build(
        &mut self,
        provider: Arc<dyn RpfCryptoProvider>,
        rpf9: super::rpf::Rpf9Session,
        update: bool,
    ) {
        if self.is_building() {
            return;
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        let Some(out) = index_file(&root) else {
            self.error =
                Some(tr!("There is no configuration folder to keep the index in.").to_string());
            return;
        };
        let options = BuildOptions {
            metadata: self.metadata,
        };
        // An index built with the other metadata choice is built again whole.
        let previous =
            (self.index.clone()).filter(|index| update && index.info.metadata == options.metadata);
        let progress = Arc::new(BuildProgress::default());
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let (counts, stopped) = (Arc::clone(&progress), Arc::clone(&stop));
        std::thread::spawn(move || {
            // A GTA VI install's archives open only with the keys of its own build.
            let provider = gta6_provider(&rpf9, &root).unwrap_or(provider);
            let done = search_index::build(
                &root,
                &out,
                provider,
                options,
                previous.as_deref(),
                &counts,
                &stopped,
            );
            let _ = tx.send(done.map_err(|e| e.to_string()));
        });
        self.error = None;
        self.build = Some(Build { rx, progress, stop });
    }

    /// Ask a build in flight to stop; the last index stays as it was.
    pub fn stop_build(&mut self) {
        if let Some(build) = &self.build {
            build.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Ask the loaded index the query the session holds, on a worker.
    pub fn ask(&mut self) {
        let Some(index) = self.index.clone() else {
            return;
        };
        let text = self.text.trim().to_owned();
        if text.is_empty() {
            self.hits.clear();
            return;
        }
        let kinds: Vec<Kind> = (Kind::ALL.into_iter().zip(self.kinds))
            .filter(|(_, on)| *on)
            .map(|(kind, _)| kind)
            .collect();
        let lang = self.lang.trim().to_owned();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let query = Query {
                text: &text,
                kinds: &kinds,
                lang: (!lang.is_empty()).then_some(lang.as_str()),
                limit: MOST_HITS,
            };
            let _ = tx.send(index.search(&query).map_err(|e| e.to_string()));
        });
        self.error = None;
        self.asking = Some(rx);
    }

    /// Take what the workers have finished since the last frame.
    pub fn poll(&mut self) {
        match self.loading.as_ref().map(Receiver::try_recv) {
            Some(Ok(Ok(index))) => {
                self.index = Some(Arc::new(index));
                self.loading = None;
            }
            Some(Ok(Err(e))) => {
                self.error = Some(e);
                self.loading = None;
            }
            Some(Err(TryRecvError::Disconnected)) => self.loading = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        match self.build.as_ref().map(|build| build.rx.try_recv()) {
            Some(Ok(Ok(summary))) => {
                self.built = Some(said(&summary));
                self.build = None;
                if let Some(root) = self.root.clone() {
                    self.load(&root);
                }
            }
            Some(Ok(Err(e))) => {
                self.error = Some(e);
                self.build = None;
            }
            Some(Err(TryRecvError::Disconnected)) => self.build = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        match self.asking.as_ref().map(Receiver::try_recv) {
            Some(Ok(Ok(hits))) => {
                self.hits = hits;
                self.selection = Selection::default();
                self.asking = None;
            }
            Some(Ok(Err(e))) => {
                self.error = Some(e);
                self.asking = None;
            }
            Some(Err(TryRecvError::Disconnected)) => self.asking = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
    }

    /// Files done, files in all and records written by the build in flight.
    pub fn progress(&self) -> Option<(usize, usize, usize)> {
        let progress = &self.build.as_ref()?.progress;
        Some((
            progress.done.load(Ordering::Relaxed),
            progress.total.load(Ordering::Relaxed),
            progress.records.load(Ordering::Relaxed),
        ))
    }

    /// The build in flight, as the job list draws it.
    pub fn job(&self) -> Option<RunningJob> {
        let (done, total, records) = self.progress()?;
        let stopping = (self.build.as_ref()).is_some_and(|b| b.stop.load(Ordering::Relaxed));
        Some(RunningJob {
            kind: JobKind::Search,
            doing: tr!("Indexing the install").to_string(),
            fraction: (total > 0).then(|| (done as f32 / total as f32).min(1.0)),
            detail: tr!(
                "{done} of {total} file(s), {records} record(s)",
                done = done,
                total = total,
                records = records
            ),
            stopping,
        })
    }

    /// The hits held, each with its strings.
    pub fn held_bytes(&self) -> usize {
        let hits: usize = (self.hits.iter())
            .map(|hit| {
                hit.archive.capacity()
                    + hit.container.capacity()
                    + hit.path.capacity()
                    + hit.snippet.capacity()
                    + vec_bytes(&hit.offsets)
            })
            .sum();
        vec_bytes(&self.hits) + hits + self.text.capacity()
    }
}

/// What a finished build did, in one sentence.
fn said(summary: &Summary) -> String {
    tr!(
        "{records} record(s) from {sources} file(s), {carried} carried unchanged",
        records = summary.records,
        sources = summary.sources,
        carried = summary.carried
    )
}

/// The GTA VI session the first RPF9 archive below `root` opens with; `None` where there is none
/// or no key is held. It waits for the names, so only the build's worker asks.
fn gta6_provider(
    rpf9: &super::rpf::Rpf9Session,
    root: &Path,
) -> Option<Arc<dyn RpfCryptoProvider>> {
    let archives = or_title::install::gta6_files::list(root).archive_paths();
    let first = archives.into_iter().find(|path| is_rpf9(path))?;
    super::rpf_archive_open::gta6_crypto(rpf9, &first)
}

fn is_rpf9(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 4];
    let read = std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut head));
    read.is_ok() && RpfVersion::detect(head) == Some(RpfVersion::Rpf9)
}

impl super::AppState {
    /// Build or update the index of the active install.
    pub fn build_search_index(&mut self, update: bool) {
        let provider = self.keys.provider();
        let rpf9 = self.gta6.rpf9.clone();
        self.find.session.index.start_build(provider, rpf9, update);
    }

    /// Go to the index hit at `row` in the install it was found in, then do what `then` says.
    pub fn go_to_index_hit(&mut self, row: usize, then: Arrival) {
        let index = &self.find.session.index;
        let (Some(root), Some(hit)) = (index.root.clone(), index.hits.get(row)) else {
            return;
        };
        let inner = hit.tree_path();
        self.walk_to(&root, vec![inner], then);
    }
}
