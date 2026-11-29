//! What a file of a GTA VI tree uses and which files use it, for the Inspector: the install's
//! reference index is read once on a worker, as a listed job, the first time either list is
//! opened, and kept under the configuration folder, where an archive unchanged since is taken
//! without reading it again; each answer after that is a lookup.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

use or_depends::gta6_refs::kept::{self, Kept};
use or_depends::gta6_refs::read::read_install;
use or_depends::gta6_refs::{Expect, Index, Key, Stated};
use or_job::{Cancel, Progress};

use crate::state::dependencies::{Answer, Listed};
use crate::state::document::{DocumentId, RpfNodeId};
use crate::state::jobs::{file_name, JobKind, Outcome, RunningJob, Then};
use crate::state::{AppState, DocPayload, RpfNodeBacking};

/// How many files a list shows before it says how many more there are.
const MOST_LISTED: usize = 200;

/// A read on a worker; dropping it tells the worker to stop.
struct Reading {
    cancel: Cancel,
    progress: Progress,
    receiver: Receiver<Result<(Index, String), String>>,
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.cancel.set();
    }
}

enum Stage {
    Reading(Reading),
    /// `Err` says why there is no index.
    Read(Result<Arc<Index>, String>),
}

/// The reference index of the GTA VI install last asked about.
#[derive(Default)]
pub(crate) struct Gta6Refs {
    root: Option<PathBuf>,
    stage: Option<Stage>,
    /// The install each document's file is under, found once a document.
    roots: HashMap<PathBuf, Option<PathBuf>>,
    /// The last answer drawn, by whether it is Used by and the file's path: the Inspector asks each frame.
    shown: Option<((bool, String), Answer)>,
}

impl Gta6Refs {
    /// The read running, as the job list draws it.
    pub(crate) fn job(&self) -> Option<RunningJob> {
        let Some(Stage::Reading(reading)) = &self.stage else {
            return None;
        };
        let install = self.root.as_deref().map_or_else(String::new, file_name);
        Some(RunningJob {
            kind: JobKind::Dependencies,
            doing: tr!(
                "Reading what the files of {install} state of each other, for Uses and Used by",
                install = install
            ),
            fraction: None,
            detail: reading.progress.snapshot().item,
            stopping: false,
        })
    }

    /// Stop the read running; `true` when one ran. It is not started again until Read again is pressed.
    pub(crate) fn cancel(&mut self) -> bool {
        if !matches!(self.stage, Some(Stage::Reading(_))) {
            return false;
        }
        let stopped = tr!("Stopped: Read again reads the install").to_string();
        self.stage = Some(Stage::Read(Err(stopped)));
        self.shown = None;
        true
    }

    /// Drop the index, so the next list opened reads the install again.
    pub(crate) fn forget(&mut self) {
        self.stage = None;
        self.shown = None;
    }

    /// The index of `root`; the read is started where none is held.
    fn index(&mut self, root: &Path) -> Result<Arc<Index>, Answer> {
        if self.root.as_deref() != Some(root) {
            self.root = Some(root.to_path_buf());
            self.forget();
        }
        match &self.stage {
            Some(Stage::Read(Ok(index))) => Ok(Arc::clone(index)),
            Some(Stage::Read(Err(why))) => Err(Answer::Cannot(why.clone())),
            Some(Stage::Reading(_)) => Err(Answer::Looking),
            None => {
                self.stage = Some(Stage::Reading(start(root.to_path_buf())));
                Err(Answer::Looking)
            }
        }
    }

    /// Where a finished read lands, and what the job list says of it.
    fn poll(&mut self) -> Option<(Outcome, String)> {
        let Some(Stage::Reading(reading)) = &self.stage else {
            return None;
        };
        let read = match reading.receiver.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Ok(read) => read,
            Err(TryRecvError::Disconnected) => {
                Err(tr!("The read stopped on an internal error").to_string())
            }
        };
        self.shown = None;
        let (stage, ended) = match read {
            Ok((index, said)) => (Ok(Arc::new(index)), (Outcome::Done(Then::Nothing), said)),
            Err(why) => (Err(why.clone()), (Outcome::Failed, why)),
        };
        self.stage = Some(Stage::Read(stage));
        Some(ended)
    }
}

/// The read of the install at `root` on a worker.
fn start(root: PathBuf) -> Reading {
    let (cancel, progress) = (Cancel::new(), Progress::new());
    let (tx, receiver) = channel();
    let (worker_cancel, worker_progress) = (cancel.clone(), progress.clone());
    std::thread::spawn(move || {
        let _ = tx.send(read(&root, &worker_cancel, &worker_progress));
    });
    Reading {
        cancel,
        progress,
        receiver,
    }
}

/// Where the index of the install at `root` is kept; `None` with no configuration folder.
fn kept_file(root: &Path) -> Option<PathBuf> {
    let name = or_io::gta6::hash::name_hash64(root.to_string_lossy().as_bytes());
    let folder = crate::state::prefs::config_root()?.join("gta6_refs");
    Some(folder.join(format!("{name:016x}.refs")))
}

/// Read the install at `root` with the app's keys and names, taking what is kept where it is unchanged, and keep what was read.
fn read(root: &Path, cancel: &Cancel, progress: &Progress) -> Result<(Index, String), String> {
    progress.now_on(tr!("Loading the keys and the names"));
    let keys = crate::state::rpf9_scan::rpf9_table::keys()?;
    let names = crate::state::rpf9_scan::rpf9_table::resolver();
    let file = kept_file(root);
    let kept = match file.as_deref().map(kept::load) {
        Some(Ok(kept)) => kept,
        Some(Err(e)) => {
            tracing::info!("the kept reference index does not read, so it is read again: {e}");
            Kept::default()
        }
        None => Kept::default(),
    };
    let stop = || cancel.is_set();
    let mut heard = |line: &str| {
        progress.now_on(line);
    };
    let (read, report) =
        read_install(root, &keys, &names, &kept, &stop, &mut heard).map_err(|e| e.to_string())?;
    for refused in &report.refused {
        tracing::info!("not read for Uses and Used by: {refused}");
    }
    if let Some(file) = &file {
        if let Err(e) = kept::save(file, &read) {
            tracing::warn!("{}: the reference index is not kept: {e}", file.display());
        }
    }
    let said = tr!(
        "Uses and Used by answer for {install}: {archives} archives and packs, {kept} unchanged since they were kept, {refused} not opened",
        install = file_name(root),
        archives = report.archives,
        kept = report.kept,
        refused = report.refused.len()
    );
    Ok((Index::new(read.facts()), said))
}

/// The kind a name is expected to be, in the interface's language.
fn expected(expect: Expect) -> &'static str {
    match expect {
        Expect::Texture => tr!("texture"),
        Expect::TextureDictionary => tr!("texture dictionary"),
        Expect::Drawable => tr!("drawable"),
        Expect::Fragment => tr!("fragment"),
        Expect::DrawableDictionary => tr!("drawable dictionary"),
        Expect::Archetype => tr!("archetype"),
        Expect::Map => tr!("map data"),
        Expect::ClipDictionary => tr!("clip dictionary"),
        Expect::PhysicsDictionary => tr!("physics dictionary"),
        Expect::Member => tr!("member"),
        Expect::AnimationSet => tr!("animation set"),
        Expect::Bone => tr!("bone"),
        Expect::Skeleton => tr!("skeleton"),
        Expect::Model => tr!("model"),
        Expect::Sound => tr!("sound"),
        Expect::PedAsset => tr!("ped asset"),
        Expect::ExpressionSet => tr!("expression set"),
        Expect::Handling => tr!("handling"),
        Expect::ParticleAsset => tr!("particle asset"),
    }
}

/// How a name held nowhere is listed: a skeleton by the bones it would hold, any other by its key.
fn held_nowhere(stated: Stated) -> String {
    match (stated.expect, stated.key) {
        (Expect::Skeleton, Key::H32(bones)) => tr_n!(
            "no skeleton holds the {count} bone it names",
            "no skeleton holds all {count} bones it names",
            bones
        ),
        (expect, key) => format!("{} {key}", expected(expect)),
    }
}

impl AppState {
    /// Whether `row` of `doc` is a file of a GTA VI archive.
    pub(crate) fn is_gta6_file(&self, doc: DocumentId, row: RpfNodeId) -> bool {
        let Some(DocPayload::Rpf(rpf)) = self.document(doc).map(|d| &d.payload) else {
            return false;
        };
        let Some(RpfNodeBacking::ArchiveFile {
            archive_id,
            entry_index,
            ..
        }) = rpf.session.node(row).map(|node| &node.backing)
        else {
            return false;
        };
        let slot = rpf.session.archive(*archive_id);
        slot.is_some_and(|slot| slot.archive.rpf9_row(*entry_index).is_some())
    }

    /// The files whose names the GTA VI file at `row` of `doc` states, each with what it is to the file; the install is read first, as a job, where it is not held.
    pub(crate) fn gta6_uses(&mut self, doc: DocumentId, row: RpfNodeId) -> Answer {
        self.gta6_answer(doc, row, false)
    }

    /// The files that state a name the GTA VI file at `row` of `doc` holds.
    pub(crate) fn gta6_used_by(&mut self, doc: DocumentId, row: RpfNodeId) -> Answer {
        self.gta6_answer(doc, row, true)
    }

    /// Drop the index of the GTA VI install, which the next list opened reads again.
    pub(crate) fn gta6_refs_read_again(&mut self) {
        self.dependencies.gta6.forget();
    }

    fn gta6_answer(&mut self, doc: DocumentId, row: RpfNodeId, used_by: bool) -> Answer {
        let Some((root, path)) = self.gta6_place(doc, row) else {
            return Answer::Cannot(tr!("This file is in no GTA VI install folder").to_string());
        };
        let refs = &mut self.dependencies.gta6;
        let index = match refs.index(&root) {
            Ok(index) => index,
            Err(answer) => return answer,
        };
        let asked = (used_by, path);
        if let Some((shown, answer)) = &refs.shown {
            if *shown == asked {
                return answer.clone();
            }
        }
        let files = match index.at(&asked.1) {
            Some(id) if used_by => users(&index, id),
            Some(id) => uses(&index, id),
            None => Vec::new(),
        };
        let answer = Answer::Listed {
            install: root,
            files: files.into(),
        };
        refs.shown = Some((asked, answer.clone()));
        answer
    }

    /// The GTA VI install `row` of `doc` is under, and the row's path under it.
    fn gta6_place(&mut self, doc: DocumentId, row: RpfNodeId) -> Option<(PathBuf, String)> {
        if !self.is_gta6_file(doc, row) {
            return None;
        }
        let document = self.document(doc)?;
        let DocPayload::Rpf(rpf) = &document.payload else {
            return None;
        };
        let inner = rpf.session.path_of(row)?;
        let path = document.path.clone()?;
        let roots = &mut self.dependencies.gta6.roots;
        let root = roots
            .entry(path.clone())
            .or_insert_with(|| install_of(&path))
            .clone()?;
        let below = path.strip_prefix(&root).ok()?;
        let mut at = below.to_string_lossy().replace('\\', "/");
        if !at.is_empty() {
            at.push('/');
        }
        at.push_str(&inner);
        Some((root, at))
    }

    /// Where a finished read of the GTA VI install lands.
    pub(in crate::state) fn poll_gta6_refs(&mut self) {
        if let Some((outcome, said)) = self.dependencies.gta6.poll() {
            self.jobs.record(JobKind::Dependencies, outcome, said);
        }
    }
}

/// The GTA VI install folder `path` is or is under; `None` where it is under none.
fn install_of(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|dir| {
            let game = || or_title::Game::detect_from_root(dir);
            dir.is_dir() && game().is_some_and(crate::state::gta_vi::read_by_scan)
        })
        .map(Path::to_path_buf)
}

/// What file `id` states, each name with each file that holds it, and each held nowhere marked.
fn uses(index: &Index, id: usize) -> Vec<Listed> {
    let mut listed = Vec::new();
    let all = index.uses(id);
    for used in &all {
        let what = expected(used.stated.expect);
        if used.found.is_empty() {
            listed.push(Listed {
                name: held_nowhere(used.stated),
                note: tr!("not in the install").to_string(),
                at: None,
            });
        }
        for &holder in &used.found {
            let Some(file) = index.file(holder) else {
                continue;
            };
            let (note, at) = if holder == id {
                (tr!("{what}, inside it", what = what), None)
            } else {
                (what.to_string(), Some(file.opens_at()))
            };
            listed.push(Listed {
                name: file.place.leaf().to_string(),
                note,
                at,
            });
        }
        if listed.len() >= MOST_LISTED {
            break;
        }
    }
    cut(listed, all.iter().map(|used| used.found.len().max(1)).sum())
}

/// The files that state a name file `id` holds.
fn users(index: &Index, id: usize) -> Vec<Listed> {
    let all = index.used_by(id);
    let listed = (all.iter().take(MOST_LISTED))
        .filter_map(|&user| index.file(user))
        .map(|file| Listed {
            name: file.place.leaf().to_string(),
            note: file.kind.clone(),
            at: Some(file.opens_at()),
        })
        .collect();
    cut(listed, all.len())
}

/// `listed` held to [`MOST_LISTED`], with a line saying how many of `total` it leaves out.
fn cut(mut listed: Vec<Listed>, total: usize) -> Vec<Listed> {
    listed.truncate(MOST_LISTED);
    let more = total.saturating_sub(listed.len());
    if more > 0 {
        listed.push(Listed {
            name: tr!("and {more} more", more = more),
            note: tr!("the list shows the first {most}", most = MOST_LISTED),
            at: None,
        });
    }
    listed
}

#[cfg(test)]
mod tests {
    use or_depends::gta6_refs::{Facts, Place, FRAME_FILTER};

    use super::*;

    fn index() -> Index {
        let place = |inner: &str| Place {
            file: "levels.rpf".into(),
            inner: vec![inner.into()],
        };
        let texture = |key| Stated {
            expect: Expect::Texture,
            key: Key::H64(key),
        };
        Index::new(vec![
            Facts {
                place: place("a.#dr"),
                kind: "drawable".into(),
                provides: Vec::new(),
                states: vec![texture(1), texture(2)],
            },
            Facts {
                place: place("a.#td"),
                kind: "texture dictionary".into(),
                provides: vec![(Expect::Texture, Key::H64(1))],
                states: Vec::new(),
            },
        ])
    }

    #[test]
    fn a_held_texture_opens_its_dictionary_and_one_held_nowhere_cannot_open() {
        let listed = uses(&index(), 0);
        assert_eq!(listed.len(), 2, "{listed:?}");
        assert_eq!(listed[0].name, "a.#td");
        assert_eq!(listed[0].at.as_deref(), Some("levels.rpf/a.#td"));
        assert!(listed[1].at.is_none());
        assert!(listed[1].name.ends_with("0x0000000000000002"), "{listed:?}");
    }

    #[test]
    fn the_dictionary_lists_the_drawable_that_uses_it() {
        let listed = users(&index(), 1);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].at.as_deref(), Some("levels.rpf/a.#dr"));
        assert!(users(&index(), 0).is_empty());
    }

    #[test]
    fn a_filter_lists_the_skeleton_it_fits_and_opens_at_its_dictionary_from_the_skeleton() {
        let place = |inner: &[&str]| Place {
            file: "anim.rpf".into(),
            inner: inner.iter().map(|s| s.to_string()).collect(),
        };
        let bone = |hash| Stated {
            expect: Expect::Bone,
            key: Key::H32(hash),
        };
        let index = Index::new(vec![
            Facts {
                place: place(&["ped.#dr"]),
                kind: "drawable".into(),
                provides: vec![(Expect::Bone, Key::H32(1)), (Expect::Bone, Key::H32(2))],
                states: Vec::new(),
            },
            Facts {
                place: place(&["filters.#fd", "arm.iff"]),
                kind: FRAME_FILTER.into(),
                provides: Vec::new(),
                states: vec![bone(1), bone(2)],
            },
            Facts {
                place: place(&["filters.#fd", "tail.iff"]),
                kind: FRAME_FILTER.into(),
                provides: Vec::new(),
                states: vec![bone(1), bone(2)],
            },
            Facts {
                place: place(&["horse.#dr"]),
                kind: "drawable".into(),
                provides: vec![(Expect::Bone, Key::H32(1))],
                states: Vec::new(),
            },
        ]);
        let listed = uses(&index, 1);
        assert_eq!(listed.len(), 1, "{listed:?}");
        assert_eq!(listed[0].at.as_deref(), Some("anim.rpf/ped.#dr"));
        let using = users(&index, 0);
        assert_eq!(using.len(), 2, "{using:?}");
        assert_eq!(using[0].name, "arm.iff");
        assert_eq!(using[0].at.as_deref(), Some("anim.rpf/filters.#fd"));
        assert!(users(&index, 3).is_empty(), "the horse lacks bone 2");
        let nowhere = held_nowhere(Stated {
            expect: Expect::Skeleton,
            key: Key::H32(2),
        });
        assert!(nowhere.contains('2'), "{nowhere}");
    }

    #[test]
    fn a_list_past_its_most_says_how_many_it_leaves_out() {
        let one = |n: usize| Listed {
            name: n.to_string(),
            note: String::new(),
            at: None,
        };
        let listed = cut((0..MOST_LISTED + 5).map(one).collect(), MOST_LISTED + 5);
        assert_eq!(listed.len(), MOST_LISTED + 1);
        assert!(
            listed[MOST_LISTED].name.contains('5'),
            "{:?}",
            listed[MOST_LISTED]
        );
        assert_eq!(cut(vec![one(0)], 1).len(), 1);
    }
}
