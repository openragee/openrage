//! `rpf9 export`: every file of an archive or of an install written out as people open it, or as
//! the archive stores it, into a folder whose paths mirror the archives', one body read at a time.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use or_interchange::gltf::{self, Container};
use or_interchange::Scene;
use or_io::container::rpf::gta6_chunk_table::{entry_chunks, Chunk};
use or_io::container::rpf::gta6_kinds::entry_kinds;
use or_io::container::rpf::{
    open_at, read_rpf9_body, Gta6Entry, Gta6Mount, GtaViKeys, NameResolver, Rpf9BodyKind,
    Rpf9Content, Rpf9Resource, Rpf9Role, Rpf9ScanFind, Rpf9ZlibRun, RPF9_SLOT,
};
use or_io::gta6::text::{TextItem, TextTable};
use or_job::{Cancel, Progress, FAILURES_KEPT};

use super::find::{self, Kind, Query};
use super::{
    build_archives, load_keys, load_resolver, safe_out_name, sanitize_component, take_common,
    usage, Common, CENSUS_MAX_DEPTH,
};

/// The most one body inflates to before it is refused: a body is held whole while it converts.
const LIMIT: u64 = 1 << 30;

/// The most body bytes a run holds at once with no `--memory`, whatever the machine holds.
const MEMORY_CEILING: u64 = 4 << 30;

/// The most one deflated chunk inflates to; the archive reader refuses a larger one the same way.
const PART_MAX: u32 = 32 << 20;

/// The class byte of a 24-byte row that holds a headerless resource.
const RESOURCE_CLASS: u8 = 0x0B;

/// What an export writes, and where.
#[derive(Debug, Clone, Default)]
pub struct BulkExport {
    pub out: PathBuf,
    /// Kind labels or class bytes as `rpf9 find --kind` takes them; none keeps every kind.
    pub kinds: Vec<String>,
    /// Each file converted to what people open it with; `false` writes each as the archive stores it.
    pub open: bool,
    /// Textures as DDS rather than PNG.
    pub dds: bool,
    /// The files read and written side by side.
    pub jobs: usize,
    /// The most body bytes held at once, a larger body read alone; `None` is [`default_memory`].
    pub memory: Option<u64>,
    /// A file already there is written again; else it is skipped.
    pub overwrite: bool,
    /// Nothing is read past the tables and nothing is written.
    pub dry_run: bool,
}

/// The archive at `base` of `file` an export walks, whole or only its row `entry`, written under `label`, kept to what lies under `under`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkRoot {
    pub file: PathBuf,
    pub base: u64,
    pub entry: Option<u32>,
    pub label: String,
    pub under: Option<String>,
}

/// How many files of one kind were converted, written as stored, refused, skipped as there, or would be written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    pub converted: u64,
    pub native: u64,
    pub failed: u64,
    pub skipped: u64,
    pub planned: u64,
}

/// What an export did: counts by kind, the first failures, tables refused, body bytes written, and whether it stopped.
#[derive(Debug, Clone, Default)]
pub struct BulkSummary {
    pub kinds: BTreeMap<String, Tally>,
    pub failures: Vec<String>,
    pub refused: u64,
    pub bytes: u64,
    pub cancelled: bool,
}

impl BulkSummary {
    /// The counts of every kind added together.
    pub fn total(&self) -> Tally {
        let mut total = Tally::default();
        for t in self.kinds.values() {
            total.converted += t.converted;
            total.native += t.native;
            total.failed += t.failed;
            total.skipped += t.skipped;
            total.planned += t.planned;
        }
        total
    }

    fn failed(&mut self, why: String) {
        if self.failures.len() < FAILURES_KEPT {
            self.failures.push(why);
        }
    }
}

pub(super) fn run_cli(args: &[String]) -> ExitCode {
    let mut common = Common::default();
    let mut root: Option<&str> = None;
    let mut under: Option<String> = None;
    let mut out: Option<PathBuf> = None;
    let mut ask = BulkExport {
        open: true,
        jobs: or_job::workers(),
        ..BulkExport::default()
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match take_common(&mut common, arg, &mut it) {
            Ok(true) => continue,
            Err(code) => return code,
            Ok(false) => {}
        }
        match arg.as_str() {
            "--out" => match it.next() {
                Some(v) => out = Some(PathBuf::from(v)),
                None => return usage("--out needs a folder"),
            },
            "--kind" => match it.next() {
                Some(v) => ask.kinds.push(v.clone()),
                None => return usage("--kind needs a kind label or a class byte"),
            },
            "--under" => match it.next() {
                Some(v) => under = Some(v.clone()),
                None => return usage("--under needs a path"),
            },
            "--as" => match it.next().map(String::as_str) {
                Some("open") => ask.open = true,
                Some("native") => ask.open = false,
                _ => return usage("--as takes native or open"),
            },
            "--jobs" => match it.next().and_then(|v| v.parse::<usize>().ok()) {
                Some(n) if n > 0 => ask.jobs = n,
                _ => return usage("--jobs needs a number of 1 or more"),
            },
            "--memory" => match it.next().and_then(|v| v.parse::<u64>().ok()) {
                Some(mib) if mib > 0 => ask.memory = Some(mib.saturating_mul(1 << 20)),
                _ => return usage("--memory needs a number of MiB of 1 or more"),
            },
            "--dds" => ask.dds = true,
            "--overwrite" => ask.overwrite = true,
            "--dry-run" => ask.dry_run = true,
            other if other.starts_with("--") => return usage(&format!("unknown option {other}")),
            other => {
                if root.replace(other).is_some() {
                    return usage("give one archive or install folder");
                }
            }
        }
    }
    let Some(root) = root else {
        return usage("give an archive or an install folder to export");
    };
    let Some(out) = out else {
        return usage("--out names the folder the files are written into");
    };
    let source = Path::new(root);
    if (source.is_dir() && lies_in(&out, source)) || in_a_game_folder(&out) {
        eprintln!(
            "Error: {} is in the game folder; the export is written only outside it",
            out.display()
        );
        return ExitCode::from(2);
    }
    ask.out = out;
    let roots = match roots_of(Path::new(root), under.as_deref()) {
        Ok(roots) => roots,
        Err(e) => {
            eprintln!("Error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let keys = match load_keys(common.keys_path.as_deref(), common.exe_path.as_deref()) {
        Ok(keys) => keys,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let resolver = load_resolver(common.names_dir.as_deref());
    let cancel = crate::jobs::on_interrupt();
    let progress = Progress::new();
    match run(&roots, &ask, &keys, &resolver, &cancel, &progress) {
        Ok(summary) => {
            print_summary(&summary, &ask);
            match summary.cancelled || summary.total().failed > 0 || summary.refused > 0 {
                true => ExitCode::FAILURE,
                false => ExitCode::SUCCESS,
            }
        }
        Err(e) => usage(&e),
    }
}

/// Whether `path`, made yet or not, lies in `folder` once both are resolved.
pub(crate) fn lies_in(path: &Path, folder: &Path) -> bool {
    let Ok(folder) = folder.canonicalize() else {
        return false;
    };
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    (path.ancestors())
        .find_map(|a| a.canonicalize().ok())
        .is_some_and(|a| a.starts_with(&folder))
}

/// Whether `path`, made yet or not, lies in a folder that holds a game OpenRage knows.
pub(crate) fn in_a_game_folder(path: &Path) -> bool {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    (path.ancestors()).any(|a| a.is_dir() && or_title::Game::detect_from_root(a).is_some())
}

/// Each archive `root` is, or each archive of the install folder `root`, labelled by its path
/// under the folder, every file kept that lies under `under`.
pub(super) fn roots_of(root: &Path, under: Option<&str>) -> Result<Vec<BulkRoot>, String> {
    let alone = root.is_file();
    let archives = if alone {
        vec![root.to_path_buf()]
    } else {
        build_archives(root)
    };
    if archives.is_empty() {
        return Err(format!("no .rpf under {}", root.display()));
    }
    let label = |path: &Path| -> String {
        let shown = match alone {
            true => Path::new(path.file_name().unwrap_or_default()),
            false => path.strip_prefix(root).unwrap_or(path),
        };
        (shown.components())
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/")
    };
    Ok((archives.iter())
        .map(|path| BulkRoot {
            file: path.clone(),
            base: 0,
            entry: None,
            label: label(path),
            under: under.map(str::to_owned),
        })
        .collect())
}

/// Every file of `roots` that `ask` keeps written under `ask.out` until `cancel` is set; `Err` only for a kind no row has.
pub fn run(
    roots: &[BulkRoot],
    ask: &BulkExport,
    keys: &GtaViKeys,
    resolver: &NameResolver,
    cancel: &Cancel,
    progress: &Progress,
) -> Result<BulkSummary, String> {
    let budget = Budget::new(ask.memory.unwrap_or_else(default_memory));
    run_within(roots, ask, keys, resolver, cancel, progress, &budget)
}

/// The body bytes a run holds at once where no `--memory` says: a quarter of physical memory, at
/// most [`MEMORY_CEILING`], and [`LIMIT`] where the machine's memory cannot be asked.
pub fn default_memory() -> u64 {
    (crate::gta6_rdna_limits::physical_mb())
        .map_or(LIMIT, |mb| mb.saturating_mul(1 << 20) / 4)
        .min(MEMORY_CEILING)
}

/// [`run`] with the bodies it reads held within `budget`.
fn run_within(
    roots: &[BulkRoot],
    ask: &BulkExport,
    keys: &GtaViKeys,
    resolver: &NameResolver,
    cancel: &Cancel,
    progress: &Progress,
    budget: &Budget,
) -> Result<BulkSummary, String> {
    let kinds = (ask.kinds.iter())
        .map(|k| find::parse_kind(k))
        .collect::<Result<Vec<Kind>, String>>()?;
    if kinds.contains(&Kind::Archive) {
        return Err(
            "an export walks into every nested archive: --kind names the kind of the files it writes"
                .to_string(),
        );
    }
    let mut walk = Walk {
        ctx: Ctx {
            ask,
            keys,
            progress,
            done: AtomicU64::new(0),
            total: AtomicU64::new(0),
            budget,
            files: Mutex::new(Vec::new()),
        },
        kinds,
        resolver,
        cancel,
        summary: BulkSummary::default(),
    };
    for root in roots {
        if cancel.is_set() {
            walk.summary.cancelled = true;
            break;
        }
        walk.root(root);
    }
    Ok(walk.summary)
}

/// What a worker reads with, shared by every worker of a run.
struct Ctx<'a> {
    ask: &'a BulkExport,
    keys: &'a GtaViKeys,
    progress: &'a Progress,
    done: AtomicU64,
    total: AtomicU64,
    budget: &'a Budget,
    /// Handles on the root being walked, each taken by one worker at a time and put back.
    files: Mutex<Vec<File>>,
}

/// One file to write: its row, its kind and its path under the folder.
struct Leaf {
    entry: Gta6Entry,
    kind: String,
    path: String,
}

/// What became of one file, with the bytes of its body where one was written.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Converted(u64),
    Native(u64),
    Skipped,
    Planned,
    Failed(String),
}

/// A run over its roots, one archive's table at a time.
struct Walk<'a> {
    ctx: Ctx<'a>,
    kinds: Vec<Kind>,
    resolver: &'a NameResolver,
    cancel: &'a Cancel,
    summary: BulkSummary,
}

impl Walk<'_> {
    fn root(&mut self, root: &BulkRoot) {
        // The handles kept are on the last root's file.
        locked(&self.ctx.files).clear();
        let mut file = match File::open(&root.file) {
            Ok(file) => file,
            Err(e) => return self.refused(format!("{}: {e}", root.file.display())),
        };
        let mut mount = match open_at(&mut file, root.base, self.ctx.keys) {
            Ok(archive) => Gta6Mount {
                base: root.base,
                archive,
            },
            Err(e) => return self.refused(format!("{}: {e}", root.label)),
        };
        mount.archive.resolve_names(self.resolver);
        if let Some(index) = root.entry {
            if !mount.archive.entries.iter().any(|e| e.index == index) {
                return self.refused(format!("{}: no row {index} in its table", root.label));
            }
        }
        let place = Place {
            source: &root.file,
            rel: &root.label,
            under: root.under.as_deref(),
            only: root.entry,
            depth: 0,
        };
        self.mount(&mut file, &mount, &place);
    }

    /// A table that did not open, counted and said.
    fn refused(&mut self, why: String) {
        tracing::warn!("{why}");
        self.summary.refused += 1;
        self.summary.failed(why);
    }

    fn mount(&mut self, file: &mut File, mount: &Gta6Mount, place: &Place<'_>) {
        let kinds = entry_kinds(&mount.archive);
        let (mut leaves, mut nested) = (Vec::new(), Vec::new());
        // Rows of one name are numbered as the Files tree numbers them, so neither writes over the other.
        let mut seen = HashSet::new();
        for (entry, kind) in mount.archive.entries.iter().zip(kinds) {
            let mut path = format!("{}/{}", place.rel, entry_name(entry, &kind));
            if !seen.insert(path.to_lowercase()) {
                path = numbered(&path, entry.index);
                seen.insert(path.to_lowercase());
            }
            if place.only.is_some_and(|only| only != entry.index) {
                continue;
            }
            let is_archive = match mount.entry_begins_archive(&mut *file, entry) {
                Ok(is_archive) => is_archive,
                Err(e) => {
                    self.refused(format!("{path} (row {}): {e}", entry.index));
                    continue;
                }
            };
            if is_archive {
                nested.push((entry.clone(), path));
            } else if self.keeps(entry, &kind, &path, place.under) {
                leaves.push(Leaf {
                    entry: entry.clone(),
                    kind: kind.into_owned(),
                    path,
                });
            }
        }
        self.leaves(place.source, mount, leaves);
        for (entry, path) in nested {
            if self.cancel.is_set() {
                self.summary.cancelled = true;
                return;
            }
            if place
                .under
                .is_some_and(|u| !is_under(&path, u) && !is_under(u, &path))
            {
                continue;
            }
            if place.depth >= CENSUS_MAX_DEPTH {
                self.refused(format!(
                    "{path}: nested deeper than {CENSUS_MAX_DEPTH} archives"
                ));
                continue;
            }
            match mount.open_nested(&mut *file, &entry, self.ctx.keys) {
                Ok(mut child) => {
                    child.archive.resolve_names(self.resolver);
                    let inner = Place {
                        source: place.source,
                        rel: &path,
                        under: place.under,
                        only: None,
                        depth: place.depth + 1,
                    };
                    self.mount(file, &child, &inner);
                }
                Err(e) => self.refused(format!("{path} (row {}): {e}", entry.index)),
            }
        }
    }

    /// Whether the file `entry` of kind `kind` at `path` is one the run writes.
    fn keeps(&self, entry: &Gta6Entry, kind: &str, path: &str, under: Option<&str>) -> bool {
        let of_kind = self.kinds.is_empty()
            || self.kinds.iter().any(|k| {
                let query = Query {
                    kind: Some(*k),
                    ..Query::default()
                };
                find::matches(&query, entry, kind, false)
            });
        of_kind && under.is_none_or(|u| is_under(path, u))
    }

    /// Each of `leaves` read out of `source` and written, side by side, and counted.
    fn leaves(&mut self, source: &Path, mount: &Gta6Mount, leaves: Vec<Leaf>) {
        if leaves.is_empty() {
            return;
        }
        if self.cancel.is_set() {
            self.summary.cancelled = true;
            return;
        }
        (self.ctx.total).fetch_add(leaves.len() as u64, Ordering::Relaxed);
        let (jobs, cancel) = (self.ctx.ask.jobs.max(1), self.cancel);
        let ctx = &self.ctx;
        let outcomes =
            or_job::side_by_side(&leaves, jobs, cancel, |leaf| ctx.leaf(source, mount, leaf));
        for (leaf, outcome) in leaves.iter().zip(outcomes) {
            let Some(outcome) = outcome else {
                self.summary.cancelled = true;
                continue;
            };
            let tally = self.summary.kinds.entry(leaf.kind.clone()).or_default();
            match outcome {
                Outcome::Converted(bytes) => {
                    tally.converted += 1;
                    self.summary.bytes += bytes;
                }
                Outcome::Native(bytes) => {
                    tally.native += 1;
                    self.summary.bytes += bytes;
                }
                Outcome::Skipped => tally.skipped += 1,
                Outcome::Planned => tally.planned += 1,
                Outcome::Failed(why) => {
                    tally.failed += 1;
                    self.summary.failed(why);
                }
            }
        }
    }
}

/// Where in the run a table is: the file it is read from, its path under the folder, the path
/// its files must lie under, the one row to take of it, and how many archives deep it is.
struct Place<'a> {
    source: &'a Path,
    rel: &'a str,
    under: Option<&'a str>,
    only: Option<u32>,
    depth: usize,
}

impl Ctx<'_> {
    fn leaf(&self, source: &Path, mount: &Gta6Mount, leaf: &Leaf) -> Outcome {
        self.progress.now_on(leaf.path.clone());
        let outcome = self.outcome(source, mount, leaf);
        if let Outcome::Failed(why) = &outcome {
            tracing::warn!("{why}");
        }
        let done = self.done.fetch_add(1, Ordering::Relaxed) + 1;
        (self.progress).reached(done, self.total.load(Ordering::Relaxed));
        outcome
    }

    fn outcome(&self, source: &Path, mount: &Gta6Mount, leaf: &Leaf) -> Outcome {
        let target = out_path(&self.ask.out, &leaf.path);
        if !self.ask.overwrite && already(&target) {
            return Outcome::Skipped;
        }
        if self.ask.dry_run {
            return Outcome::Planned;
        }
        let row = |why: String| format!("{} (row {}): {why}", leaf.path, leaf.entry.index);
        let kept = locked(&self.files).pop();
        let mut file = match kept.map_or_else(|| File::open(source), Ok) {
            Ok(file) => file,
            Err(e) => return Outcome::Failed(row(format!("{}: {e}", source.display()))),
        };
        let outcome = self.written(&mut file, mount, leaf, &target);
        locked(&self.files).push(file);
        outcome
    }

    /// `leaf` read out of `file` and written at `target`: a plain row part by part, any other
    /// body whole, each once the budget holds it.
    fn written(&self, file: &mut File, mount: &Gta6Mount, leaf: &Leaf, target: &Path) -> Outcome {
        let row = |why: String| format!("{} (row {}): {why}", leaf.path, leaf.entry.index);
        if let Some(chunks) = plain_chunks(mount, &leaf.entry) {
            // Given back before the whole-body hold below, or a worker waits on its own bytes.
            let held = self.budget.take(part_cost(&chunks));
            let streamed = streamed(file, mount, &leaf.entry, &chunks, target, self.ask);
            drop(held);
            match streamed {
                Ok(Some(len)) => return Outcome::Native(len),
                Ok(None) => {}
                Err(why) => return Outcome::Failed(row(why)),
            }
        }
        let _held = self.budget.take(leaf.entry.real.unwrap_or(LIMIT));
        let body = match read_body(file, mount, &leaf.entry, self.keys) {
            Ok(body) => body,
            Err(why) => return Outcome::Failed(row(why)),
        };
        let len = body.bytes.len() as u64;
        if self.ask.open {
            match convert(&body, target, self.ask) {
                Ok(true) => return Outcome::Converted(len),
                Ok(false) => {}
                Err(why) => tracing::warn!(
                    "{}",
                    row(format!("written as the archive stores it, as {why}"))
                ),
            }
        }
        let written = staged(target, self.ask.overwrite, false, |stage| {
            write(stage, &body.bytes)
        });
        match written {
            Ok(()) => Outcome::Native(len),
            Err(why) => Outcome::Failed(row(why)),
        }
    }
}

/// A body as a read gives it, with the scan's find where it is a headerless resource.
struct Body {
    find: Option<Rpf9ScanFind>,
    bytes: Vec<u8>,
}

/// `entry`'s body: deciphered where enciphered, a headerless resource's two sections as a scan
/// reads them, any other body through its row's chunk table.
fn read_body(
    file: &mut File,
    mount: &Gta6Mount,
    entry: &Gta6Entry,
    keys: &GtaViKeys,
) -> Result<Body, String> {
    fn bytes<E: std::fmt::Display>(read: Result<Vec<u8>, E>) -> Result<Body, String> {
        read.map(|bytes| Body { find: None, bytes })
            .map_err(|e| e.to_string())
    }
    if entry.cipher.is_some() {
        return bytes(mount.read_entry_decrypted(&mut *file, entry, keys));
    }
    let start = (mount.absolute_start(entry)).ok_or("the row states no start")?;
    // A 20-byte row, past its zero slot, and a 24-byte row of class resource hold a resource.
    if entry.stored.is_none() || entry.class == Some(RESOURCE_CLASS) {
        let at = start + if entry.stored.is_none() { RPF9_SLOT } else { 0 };
        if let Ok((find, read)) = read_rpf9_body(&mut *file, at, LIMIT) {
            if is_resource(&find) {
                return Ok(Body {
                    find: Some(find),
                    bytes: read,
                });
            }
        }
    }
    bytes(mount.read_entry(&mut *file, entry))
}

/// Whether `find` is a headerless resource, whose read is its two sections.
fn is_resource(find: &Rpf9ScanFind) -> bool {
    matches!(
        find.kind,
        Rpf9BodyKind::Zlib(Rpf9ZlibRun {
            resource: Some(_),
            ..
        })
    )
}

/// The chunks of `entry` where it is a plain row read part by part: clear, sized, of no class a
/// resource takes, and read by its chunk table, as [`read_body`] reads such a row whole.
fn plain_chunks(mount: &Gta6Mount, entry: &Gta6Entry) -> Option<Vec<Chunk>> {
    let plain = entry.cipher.is_none()
        && entry.class != Some(RESOURCE_CLASS)
        && entry.stored.is_some()
        && entry.real.is_some();
    if !plain {
        return None;
    }
    // A malformed table is left to the whole read, which refuses it by name.
    entry_chunks(&mount.archive, entry.index as usize)
        .ok()
        .flatten()
}

/// The bytes the largest chunk of `chunks` holds while it is read: its stored and inflated bytes.
fn part_cost(chunks: &[Chunk]) -> u64 {
    (chunks.iter())
        .map(|c| u64::from(c.stored) + u64::from(c.inflated))
        .max()
        .unwrap_or(0)
}

/// Whether a body that begins with `head` is one [`convert`] takes by its magic.
fn converts(head: &[u8]) -> bool {
    let magics: [&[u8]; 3] = [b"PSIN", b"RBF0", b"ADAT"];
    magics.iter().any(|m| head.starts_with(m))
}

/// `entry`'s body inflated chunk by chunk out of `file` into `target`, one chunk held at a time,
/// with the length written; `None`, writing nothing, where `ask.open` and its first chunk begins a
/// body a converter takes.
fn streamed(
    file: &mut File,
    mount: &Gta6Mount,
    entry: &Gta6Entry,
    chunks: &[Chunk],
    target: &Path,
    ask: &BulkExport,
) -> Result<Option<u64>, String> {
    let (Some(start), Some(stored), Some(real)) =
        (mount.absolute_start(entry), entry.stored, entry.real)
    else {
        return Err("the row states no start or no size".into());
    };
    let end = file.metadata().map_err(|e| e.to_string())?.len();
    if start.checked_add(stored).is_none_or(|e| e > end) {
        return Err("has a stored extent that runs past the source".into());
    }
    let mut parts = Parts {
        file,
        start,
        stored,
        pos: 0,
    };
    let mut chunks = chunks.iter().enumerate();
    let head = match chunks.next() {
        Some((i, chunk)) => parts.chunk(i, chunk)?,
        None => Vec::new(),
    };
    if ask.open && converts(&head) {
        return Ok(None);
    }
    let mut len = head.len() as u64;
    staged(target, ask.overwrite, false, |stage| {
        let failed = |e: std::io::Error| format!("{}: {e}", stage.display());
        let mut out = BufWriter::new(File::create(stage).map_err(failed)?);
        out.write_all(&head).map_err(failed)?;
        for (i, chunk) in chunks {
            let part = parts.chunk(i, chunk)?;
            out.write_all(&part).map_err(failed)?;
            len += part.len() as u64;
        }
        out.flush().map_err(failed)?;
        match len == real {
            true => Ok(()),
            false => Err(format!(
                "inflated to {len} bytes, not the {real} its row states"
            )),
        }
    })?;
    Ok(Some(len))
}

/// A row's stored bytes walked chunk by chunk, each from a 16-byte boundary.
struct Parts<'a> {
    file: &'a mut File,
    start: u64,
    stored: u64,
    pos: u64,
}

impl Parts<'_> {
    /// Chunk `i`, `chunk` of the table, read where the walk is and inflated where it is deflated.
    fn chunk(&mut self, i: usize, chunk: &Chunk) -> Result<Vec<u8>, String> {
        let len = u64::from(chunk.stored);
        if self.pos + len > self.stored {
            return Err(format!("chunk {i} runs past its stored body"));
        }
        let mut bytes = vec![0u8; len as usize];
        (self.file.seek(SeekFrom::Start(self.start + self.pos)))
            .and_then(|_| self.file.read_exact(&mut bytes))
            .map_err(|e| format!("chunk {i}: {e}"))?;
        self.pos = (self.pos + len).next_multiple_of(16);
        if !chunk.zlib {
            return Ok(bytes);
        }
        let inflated = match chunk.inflated <= PART_MAX {
            true => inflate(&bytes, true, chunk.inflated)
                .or_else(|| inflate(&bytes, false, chunk.inflated)),
            false => None,
        };
        inflated.ok_or_else(|| {
            format!(
                "chunk {i} does not inflate within {len} bytes to the {} its table states",
                chunk.inflated
            )
        })
    }
}

/// `data` inflated, with a zlib header where `zlib`, to exactly `want` bytes at the stream's end.
fn inflate(data: &[u8], zlib: bool, want: u32) -> Option<Vec<u8>> {
    use flate2::{Decompress, FlushDecompress, Status};
    // One byte to spare, so a stream that runs on past `want` is seen and refused.
    let mut out = Vec::with_capacity(want as usize + 1);
    let status = (Decompress::new(zlib))
        .decompress_vec(data, &mut out, FlushDecompress::Finish)
        .ok()?;
    let whole = status == Status::StreamEnd && out.len() == want as usize;
    whole.then_some(out)
}

/// Body bytes in flight across a run's workers: a worker waits before it reads until its body
/// fits, and a body larger than the whole is read alone.
struct Budget {
    cap: u64,
    held: Mutex<Held>,
    freed: Condvar,
}

/// The bytes and bodies held now, and the most bodies held at once.
#[derive(Default)]
struct Held {
    bytes: u64,
    bodies: usize,
    peak: usize,
}

/// Whether a body of `size` bytes may be read while others hold `held` bytes of `cap`.
fn admits(cap: u64, held: u64, size: u64) -> bool {
    held.saturating_add(size.min(cap)) <= cap
}

impl Budget {
    fn new(cap: u64) -> Self {
        Self {
            cap,
            held: Mutex::new(Held::default()),
            freed: Condvar::new(),
        }
    }

    /// `size` bytes held once they fit, until the hold is dropped.
    fn take(&self, size: u64) -> Hold<'_> {
        let cost = size.min(self.cap);
        let mut held = locked(&self.held);
        while !admits(self.cap, held.bytes, cost) {
            let woke = self.freed.wait(held);
            held = woke.unwrap_or_else(PoisonError::into_inner);
        }
        held.bytes += cost;
        held.bodies += 1;
        held.peak = held.peak.max(held.bodies);
        Hold { budget: self, cost }
    }

    #[cfg(test)]
    fn peak(&self) -> usize {
        locked(&self.held).peak
    }
}

/// `mutex` locked, one a panic poisoned taken as the panic left it.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Bytes of a [`Budget`] held by one worker, given back when dropped.
struct Hold<'a> {
    budget: &'a Budget,
    cost: u64,
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        let mut held = locked(&self.budget.held);
        held.bytes -= self.cost;
        held.bodies -= 1;
        drop(held);
        self.budget.freed.notify_all();
    }
}

/// `body` written as what people open it with at `target` or beside it: `true` once written,
/// `false` for a body no converter takes, which is then written as the archive stores it.
fn convert(body: &Body, target: &Path, ask: &BulkExport) -> Result<bool, String> {
    let stem = stem_of(target);
    if let Some(Rpf9ScanFind {
        kind: Rpf9BodyKind::Zlib(run),
        ..
    }) = &body.find
    {
        if let Some(resource) = run.resource {
            return resource_converted(run, &resource, &body.bytes, target, ask, &stem);
        }
    }
    let bytes = &body.bytes;
    if bytes.starts_with(b"PSIN") || bytes.starts_with(b"RBF0") {
        let instance = crate::meta::read_instance(bytes, or_io::meta::ErrorMode::Lenient)?.0;
        let xml = or_io::meta::write_meta(&instance).map_err(|e| e.to_string())?;
        let at = with_extension(target, "xml");
        staged(&at, ask.overwrite, false, |stage| {
            write(stage, xml.as_bytes())
        })?;
        return Ok(true);
    }
    if bytes.starts_with(b"ADAT") {
        staged(target, ask.overwrite, true, |folder| audio(bytes, folder))?;
        return Ok(true);
    }
    Ok(false)
}

/// The headerless resource `resource` of `run` in `bytes` written as people open it: a text
/// table as JSON, an RBM document as XML, a drawable as glTF with its embedded textures beside it,
/// a dictionary's textures as pictures and its drawables as glTF, each in a folder of its name.
fn resource_converted(
    run: &Rpf9ZlibRun,
    resource: &Rpf9Resource,
    bytes: &[u8],
    target: &Path,
    ask: &BulkExport,
    stem: &str,
) -> Result<bool, String> {
    use or_io::gta6::headerless::{read, Entry, Resource};
    let (virtual_section, physical) = resource.sections(bytes);
    if run.content == Rpf9Content::TextTable {
        if let Ok((table, _)) = or_io::gta6::text::read(virtual_section) {
            let json =
                serde_json::to_string_pretty(&text_json(&table)).map_err(|e| e.to_string())?;
            let at = with_extension(target, "json");
            staged(&at, ask.overwrite, false, |stage| {
                write(stage, json.as_bytes())
            })?;
            return Ok(true);
        }
    }
    if matches!(
        run.content,
        Rpf9Content::ResourceShaped | Rpf9Content::TextTable
    ) && bytes.get(0x10..0x14) == Some(b"0DRP")
    {
        // The names of GTA VI's snapshot are installed by the first ask for the schema.
        crate::meta::schema();
        let instance = or_io::meta::binary::rbm::gta6::open(virtual_section, physical)
            .map_err(|e| format!("GTA VI's RBM reader does not read this body: {e}"))?
            .0;
        let xml = or_io::meta::write_meta(&instance).map_err(|e| e.to_string())?;
        let at = with_extension(target, "xml");
        staged(&at, ask.overwrite, false, |stage| {
            write(stage, xml.as_bytes())
        })?;
        return Ok(true);
    }
    let Some(signature) = run.signature else {
        return Ok(false);
    };
    match signature.role() {
        Some(Rpf9Role::Drawable | Rpf9Role::DrawableWithBound) => {
            let packs: &[or_io::gta6::ttpf::TexturePack] = &[];
            let scene = crate::gta6_export::export_textured(
                resource,
                bytes,
                signature,
                None,
                false,
                None,
                stem,
                Some(packs),
            )?;
            staged(target, ask.overwrite, true, |folder| {
                write_gltf(folder, stem, &scene)
            })?;
            Ok(true)
        }
        Some(Rpf9Role::Dictionary) => {
            let opened = read(signature, virtual_section, Some(physical));
            let Resource::Dictionary(dict) = opened.map_err(|e| e.to_string())? else {
                return Ok(false);
            };
            let textures = (dict.entries.iter()).any(|(_, e)| matches!(e, Ok(Entry::Texture(_))));
            let members: Vec<(u32, String)> = (dict.entries.iter())
                .filter_map(|(code, e)| match e {
                    Ok(Entry::Drawable(d)) => Some((*code, d.name.clone())),
                    _ => None,
                })
                .collect();
            if !textures && members.is_empty() {
                return Ok(false);
            }
            staged(target, ask.overwrite, true, |folder| {
                if textures {
                    crate::ttpf::export_dictionary(dict, folder, ask.dds)?;
                }
                for (code, member) in member_stems(&members) {
                    let scene = crate::gta6_export::export_textured(
                        resource,
                        bytes,
                        signature,
                        Some(code),
                        false,
                        None,
                        &member,
                        None,
                    )?;
                    write_gltf(folder, &member, &scene)?;
                }
                Ok(())
            })?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Each drawable of a dictionary by the stem its files take: its name to the first dot, kept to
/// the characters every file system takes, its code after a name another member took.
fn member_stems(members: &[(u32, String)]) -> Vec<(u32, String)> {
    let mut taken = HashSet::new();
    (members.iter())
        .map(|(code, name)| {
            let base: String = (name.split('.').next().unwrap_or_default().chars())
                .map(|c| match c.is_ascii_alphanumeric() || "_-".contains(c) {
                    true => c,
                    false => '_',
                })
                .collect();
            let base = match base.is_empty() {
                true => format!("{code:08X}"),
                false => base,
            };
            let stem = match taken.insert(base.to_ascii_lowercase()) {
                true => base,
                false => format!("{base}_{code:08X}"),
            };
            (*code, stem)
        })
        .collect()
}

/// `scene` as `<stem>.gltf` in `folder`, its buffer and pictures beside it.
fn write_gltf(folder: &Path, stem: &str, scene: &Scene) -> Result<(), String> {
    let files = gltf::write(scene, stem, Container::Separate);
    write(&folder.join(format!("{stem}.gltf")), &files.primary)?;
    for (name, bytes) in &files.sidecars {
        write(&folder.join(name), bytes)?;
    }
    Ok(())
}

/// Each stream of the audio container `bytes` as a WAV in `folder`, named by its id; refused
/// where no stream decodes.
fn audio(bytes: &[u8], folder: &Path) -> Result<(), String> {
    use or_io::awc::{AwcFile, AwcKey};
    let key = AwcKey::default();
    let awc = AwcFile::parse(bytes, key).map_err(|e| e.to_string())?;
    let decoders = or_media::Decoders::default();
    let (mut written, mut refused) = (0usize, Vec::new());
    for (at, stream) in awc.streams.iter().enumerate() {
        match wave(&awc, key, at, &decoders) {
            Ok(wave) => {
                write(&folder.join(format!("{:08X}.wav", stream.id)), &wave)?;
                written += 1;
            }
            Err(why) => refused.push(format!("{:08X}: {why}", stream.id)),
        }
    }
    if written == 0 {
        return Err(format!(
            "no stream of this container decodes: {}",
            refused.join("; ")
        ));
    }
    if !refused.is_empty() {
        tracing::warn!(
            "{}: streams that do not decode are left out: {}",
            folder.display(),
            refused.join("; ")
        );
    }
    Ok(())
}

/// One stream decoded through `or-media`'s table, as the bytes of a WAV.
fn wave(
    awc: &or_io::awc::AwcFile,
    key: or_io::awc::AwcKey,
    stream: usize,
    table: &or_media::Decoders,
) -> Result<Vec<u8>, String> {
    let source = or_media::awc::open(awc, key, stream).map_err(|e| e.to_string())?;
    let info = source.info().audio.ok_or("there is no sound in this")?;
    let samples = source
        .audio(table)
        .and_then(|mut audio| audio.read_all_i16())
        .map_err(|e| e.to_string())?;
    let pcm: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    Ok(or_io::awc::wav::wav_from_pcm16(
        &pcm,
        info.sample_rate,
        info.channels,
    ))
}

/// A text table as JSON: each label's hash as `0x` and eight digits, to its text or to its forms.
fn text_json(table: &TextTable) -> serde_json::Value {
    let mut texts = serde_json::Map::new();
    for e in &table.entries {
        let value = match &e.item {
            TextItem::Text(text) => serde_json::json!(text),
            TextItem::Variants(v) => serde_json::Value::Array(
                (v.forms.iter())
                    .map(|f| {
                        serde_json::json!({
                            "text": f.text,
                            "gender": f.gender,
                            "plurality": f.plurality,
                            "case": f.case,
                        })
                    })
                    .collect(),
            ),
        };
        texts.insert(format!("0x{:08X}", e.key), value);
    }
    serde_json::Value::Object(texts)
}

/// The path under the folder of `entry` of kind `kind`: its name, or with none `hash_`, its hash
/// and its kind as an extension.
fn entry_name(entry: &Gta6Entry, kind: &str) -> String {
    match entry.name {
        Some(_) => safe_out_name(entry),
        None => format!("hash_{:016x}.{}", entry.name64, kind_extension(kind)),
    }
}

/// `path` with `#` and `index` after its last part's stem, before its extension.
fn numbered(path: &str, index: u32) -> String {
    let leaf = path.rfind('/').map_or(0, |at| at + 1);
    match path[leaf..].rfind('.') {
        Some(dot) if dot > 0 => {
            let dot = leaf + dot;
            format!("{}#{index}{}", &path[..dot], &path[dot..])
        }
        _ => format!("{path}#{index}"),
    }
}

/// The extension a file of no name is written with: its kind's label in lower case, `_` for any
/// other character; a plain file's is `bin` and an archive's `rpf`.
fn kind_extension(kind: &str) -> String {
    match kind {
        "file" => "bin".to_string(),
        "archive" => "rpf".to_string(),
        other => (other.chars())
            .map(|c| match c.is_ascii_alphanumeric() {
                true => c.to_ascii_lowercase(),
                false => '_',
            })
            .collect(),
    }
}

/// `out` and `rel`'s slash-separated parts, each kept to what a path component may hold.
fn out_path(out: &Path, rel: &str) -> PathBuf {
    let mut path = out.to_path_buf();
    for part in rel.split('/') {
        let part = sanitize_component(part);
        if !part.is_empty() && part != "." && part != ".." {
            path.push(part);
        }
    }
    path
}

/// Whether `path` is `prefix` or lies under it, slashes either way and case aside.
fn is_under(path: &str, prefix: &str) -> bool {
    let norm = |p: &str| p.replace('\\', "/").trim_matches('/').to_ascii_lowercase();
    let (path, prefix) = (norm(path), norm(prefix));
    prefix.is_empty() || path == prefix || path.starts_with(&format!("{prefix}/"))
}

/// `target` with `.ext` after its whole name.
fn with_extension(target: &Path, ext: &str) -> PathBuf {
    let mut name = target.as_os_str().to_owned();
    name.push(".");
    name.push(ext);
    PathBuf::from(name)
}

/// The stem a converted file takes: the target's name to its first dot.
fn stem_of(target: &Path) -> String {
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    match name.split('.').next() {
        Some(stem) if !stem.is_empty() => stem.to_string(),
        _ => "file".to_string(),
    }
}

/// Whether anything this run writes of `target` is already there: the file or folder, or its
/// XML or JSON.
fn already(target: &Path) -> bool {
    [
        target.to_path_buf(),
        with_extension(target, "xml"),
        with_extension(target, "json"),
    ]
    .iter()
    .any(|p| fs::symlink_metadata(p).is_ok())
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// The stages of one process, numbered so two files of one name never share one.
static STAGES: AtomicU64 = AtomicU64::new(0);

/// `fill` writes a file, or with `folder` the files of a folder, at a hidden stage beside
/// `target`, which is then renamed to it; a stage that fails is removed, so no file is left
/// half-written, and with `overwrite` what `target` holds is replaced.
fn staged(
    target: &Path,
    overwrite: bool,
    folder: bool,
    fill: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let (Some(parent), Some(name)) = (target.parent(), target.file_name()) else {
        return Err(format!("{} names no file", target.display()));
    };
    fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let n = STAGES.fetch_add(1, Ordering::Relaxed);
    let stage = parent.join(format!(".{}.{n}.part", name.to_string_lossy()));
    let made = match folder {
        true => fs::create_dir(&stage).map_err(|e| format!("{}: {e}", stage.display())),
        false => Ok(()),
    };
    let placed = made.and_then(|()| fill(&stage)).and_then(|()| {
        if overwrite {
            remove(target);
        }
        fs::rename(&stage, target).map_err(|e| format!("{}: {e}", target.display()))
    });
    if placed.is_err() {
        remove(&stage);
    }
    placed
}

/// The file or folder at `path` removed, where there is one.
fn remove(path: &Path) {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => {
            let _ = fs::remove_dir_all(path);
        }
        Ok(_) => {
            let _ = fs::remove_file(path);
        }
        Err(_) => {}
    }
}

fn print_summary(summary: &BulkSummary, ask: &BulkExport) {
    let out = ask.out.display();
    for (kind, t) in &summary.kinds {
        match ask.dry_run {
            true => println!(
                "  {kind:<24} {:>8} to write {:>8} skipped",
                t.planned, t.skipped
            ),
            false => println!(
                "  {kind:<24} {:>8} converted {:>8} native {:>6} failed {:>6} skipped",
                t.converted, t.native, t.failed, t.skipped
            ),
        }
    }
    let t = summary.total();
    match ask.dry_run {
        true => println!(
            "Would export {} file(s) into {out}, {} already there; nothing was written",
            t.planned, t.skipped
        ),
        false => println!(
            "Exported {} file(s) into {out}: {} converted, {} as stored; {} failed, {} skipped as already there",
            t.converted + t.native,
            t.converted,
            t.native,
            t.failed,
            t.skipped
        ),
    }
    if summary.refused > 0 {
        println!("{} table(s) did not open", summary.refused);
    }
    for why in &summary.failures {
        eprintln!("  {why}");
    }
    if summary.cancelled {
        println!("Stopped: the files already written are whole, and no other was begun");
    }
    println!("Nothing is written into an archive: every file is a copy read out of one.");
}

// Shared with the `rpf9` tests, which use parts of it this file does not.
#[cfg(test)]
#[allow(dead_code, clippy::duplicate_mod)]
#[path = "rpf9_fixture.rs"]
mod fixture;

#[cfg(test)]
mod tests {
    use super::fixture::{self, Body as Made};
    use super::*;
    use or_io::gta6::hash::name_hash64;
    use or_io::gta6::text::TextEntry;

    const NAMES: [&str; 4] = ["child.rpf", "inner/a.bin", "inner/b.dat", "top.bin"];
    const UNNAMED: &str = "zq/unnamed.bin";

    #[test]
    fn a_repeated_path_is_numbered_by_its_row_before_its_extension() {
        assert_eq!(numbered("a.rpf/props/x.#dr", 7), "a.rpf/props/x#7.#dr");
        assert_eq!(numbered("a.rpf/props/x", 3), "a.rpf/props/x#3");
        assert_eq!(numbered("a.rpf/props/.hidden", 2), "a.rpf/props/.hidden#2");
    }

    fn resolver() -> NameResolver {
        let mut resolver = NameResolver::new();
        for name in NAMES {
            resolver.insert(name_hash64(name.as_bytes()), name);
        }
        resolver
    }

    /// A parent holding a nested archive of two files, a file of its own and one no name resolves.
    fn sample(dir: &Path) -> PathBuf {
        let child = fixture::archive(&[
            ("inner/a.bin", Made::Zlib(b"zq_plain_body ".repeat(8))),
            ("inner/b.dat", Made::Raw(vec![0x42; 40])),
        ]);
        let parent = fixture::archive(&[
            ("child.rpf", Made::Nested(child)),
            ("top.bin", Made::Raw(vec![0x07; 24])),
            (UNNAMED, Made::Raw(vec![0x09; 16])),
        ]);
        let path = dir.join("parent.rpf");
        std::fs::write(&path, parent).expect("the archive is written");
        path
    }

    fn ask(out: &Path) -> BulkExport {
        BulkExport {
            out: out.to_path_buf(),
            open: true,
            jobs: 2,
            ..BulkExport::default()
        }
    }

    fn exported(archive: &Path, ask: &BulkExport, cancel: &Cancel) -> BulkSummary {
        let roots = roots_of(archive, None).expect("one root");
        let keys = fixture::keys();
        run(&roots, ask, &keys, &resolver(), cancel, &Progress::new()).expect("the export runs")
    }

    /// Every file under `dir`, relative and with forward slashes, in order.
    fn files_under(dir: &Path) -> Vec<String> {
        let mut found = Vec::new();
        let mut left = vec![dir.to_path_buf()];
        while let Some(at) = left.pop() {
            for entry in std::fs::read_dir(&at).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    left.push(path);
                    continue;
                }
                let rel = path.strip_prefix(dir).expect("under the folder");
                found.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
        found.sort();
        found
    }

    #[test]
    fn an_export_mirrors_the_archive_paths_and_counts_each_kind() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let archive = sample(dir.path());
        let out = dir.path().join("out");
        let summary = exported(&archive, &ask(&out), &Cancel::new());
        let unnamed = format!(
            "parent.rpf/hash_{:016x}.bin",
            name_hash64(UNNAMED.as_bytes())
        );
        let mut expected = vec![
            "parent.rpf/child.rpf/inner/a.bin".to_string(),
            "parent.rpf/child.rpf/inner/b.dat".to_string(),
            "parent.rpf/top.bin".to_string(),
            unnamed,
        ];
        expected.sort();
        assert_eq!(files_under(&out), expected, "no stage is left beside them");
        let file = summary.kinds.get("file").copied().expect("the plain files");
        assert_eq!(
            (file.converted, file.native, file.failed, file.skipped),
            (0, 4, 0, 0)
        );
        assert!(!summary.cancelled && summary.refused == 0);
        let body = std::fs::read(out.join("parent.rpf/child.rpf/inner/a.bin")).expect("written");
        assert_eq!(body, b"zq_plain_body ".repeat(8), "the body inflated");
        let top = std::fs::read(out.join("parent.rpf/top.bin")).expect("written");
        assert_eq!(top, vec![0x07; 24]);
    }

    #[test]
    fn a_second_run_skips_what_is_there_and_one_that_overwrites_writes_it_again() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let archive = sample(dir.path());
        let out = dir.path().join("out");
        exported(&archive, &ask(&out), &Cancel::new());
        let top = out.join("parent.rpf/top.bin");
        std::fs::write(&top, b"changed").expect("a file changed");
        let again = exported(&archive, &ask(&out), &Cancel::new());
        assert_eq!(again.total().skipped, 4);
        assert_eq!(std::fs::read(&top).expect("kept"), b"changed");
        let overwrite = BulkExport {
            overwrite: true,
            ..ask(&out)
        };
        let replaced = exported(&archive, &overwrite, &Cancel::new());
        assert_eq!((replaced.total().native, replaced.total().skipped), (4, 0));
        assert_eq!(std::fs::read(&top).expect("written"), vec![0x07; 24]);
    }

    #[test]
    fn a_dry_run_counts_what_it_would_write_and_writes_nothing() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let archive = sample(dir.path());
        let out = dir.path().join("out");
        let dry = BulkExport {
            dry_run: true,
            ..ask(&out)
        };
        let summary = exported(&archive, &dry, &Cancel::new());
        assert_eq!(summary.total().planned, 4);
        assert_eq!(summary.total().native, 0);
        assert!(!out.exists(), "nothing was written");
    }

    #[test]
    fn a_stop_before_the_first_file_writes_none_and_says_it_stopped() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let archive = sample(dir.path());
        let out = dir.path().join("out");
        let cancel = Cancel::new();
        cancel.set();
        let summary = exported(&archive, &ask(&out), &cancel);
        assert!(summary.cancelled);
        assert_eq!(summary.total(), Tally::default());
        assert!(files_under(&out).is_empty(), "no file, whole or half");
    }

    #[test]
    fn a_stage_that_fails_leaves_neither_its_part_nor_its_file() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let target = dir.path().join("set").join("textures");
        let failed = staged(&target, false, true, |folder| {
            write(&folder.join("half.png"), b"\x89PNG")?;
            Err("made up for the test".to_string())
        });
        assert!(failed.is_err());
        assert!(!target.exists());
        assert!(files_under(dir.path()).is_empty(), "the stage is gone");
        staged(&target, false, true, |folder| {
            write(&folder.join("a.png"), b"a")
        })
        .expect("a stage that fills is placed");
        assert_eq!(files_under(dir.path()), ["set/textures/a.png"]);
    }

    #[test]
    fn kind_and_under_keep_only_the_files_they_name() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let archive = sample(dir.path());
        let keys = fixture::keys();
        let run_with = |kinds: &[&str], under: Option<&str>, out: &Path| {
            let roots = roots_of(&archive, under).expect("one root");
            let ask = BulkExport {
                kinds: kinds.iter().map(|k| k.to_string()).collect(),
                ..ask(out)
            };
            run(
                &roots,
                &ask,
                &keys,
                &resolver(),
                &Cancel::new(),
                &Progress::new(),
            )
        };
        let under = dir.path().join("under");
        let summary = run_with(&[], Some("parent.rpf/child.rpf"), &under).expect("it runs");
        assert_eq!(summary.total().native, 2);
        assert_eq!(
            files_under(&under),
            [
                "parent.rpf/child.rpf/inner/a.bin",
                "parent.rpf/child.rpf/inner/b.dat"
            ]
        );
        let none = dir.path().join("none");
        let summary = run_with(&["drawable"], None, &none).expect("it runs");
        assert_eq!(summary.total(), Tally::default());
        assert!(!none.exists());
        let all = dir.path().join("all");
        assert_eq!(
            run_with(&["file"], None, &all)
                .expect("it runs")
                .total()
                .native,
            4
        );
        assert!(run_with(&["archive"], None, &all).is_err());
        assert!(run_with(&["drawables"], None, &all).is_err());
    }

    #[test]
    fn a_text_table_is_json_of_its_labels_to_their_texts() {
        let table = TextTable {
            groups: 1,
            entries: vec![TextEntry {
                key: 0x00AB_1234,
                group: 0,
                slot: 0,
                item: TextItem::Text("zq hello".to_string()),
            }],
        };
        let json = text_json(&table);
        assert_eq!(json["0x00AB1234"], "zq hello");
    }

    #[test]
    fn a_file_of_no_name_takes_its_kind_as_extension() {
        assert_eq!(kind_extension("texture dictionary"), "texture_dictionary");
        assert_eq!(kind_extension("file"), "bin");
        assert_eq!(kind_extension("class 0x0e"), "class_0x0e");
        assert!(is_under("A/b/C.bin", "a/B"));
        assert!(!is_under("a/bc", "a/b"));
        assert_eq!(stem_of(Path::new("x/prop.#dr")), "prop");
        let stems = member_stems(&[
            (1, "zq.#dr".into()),
            (2, "ZQ.#dr".into()),
            (3, String::new()),
        ]);
        let stems: Vec<&str> = stems.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(stems, ["zq", "ZQ_00000002", "00000003"]);
    }

    #[test]
    fn a_body_waits_until_it_fits_and_one_above_the_whole_goes_alone() {
        assert!(admits(100, 0, 500), "alone it is read");
        assert!(!admits(100, 1, 500), "beside another it waits");
        assert!(!admits(100, 64, 64));
        assert!(admits(100, 36, 64));
        assert!(admits(u64::MAX, u64::MAX - 1, 5), "no overflow");
    }

    #[test]
    fn a_budget_below_two_bodies_never_holds_two() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let names: Vec<String> = (0..8).map(|i| format!("zq/b{i}.bin")).collect();
        let entries: Vec<(&str, Made)> = (names.iter().enumerate())
            .map(|(i, name)| (name.as_str(), Made::Raw(vec![i as u8; 64])))
            .collect();
        let archive = dir.path().join("many.rpf");
        let bytes = fixture::archive(&entries);
        std::fs::write(&archive, bytes).expect("written");
        let roots = roots_of(&archive, None).expect("one root");
        let ask = BulkExport {
            jobs: 4,
            ..ask(&dir.path().join("out"))
        };
        let (keys, budget) = (fixture::keys(), Budget::new(100));
        let summary = run_within(
            &roots,
            &ask,
            &keys,
            &NameResolver::new(),
            &Cancel::new(),
            &Progress::new(),
            &budget,
        )
        .expect("the export runs");
        assert_eq!(summary.total().native, 8, "{summary:?}");
        assert_eq!(budget.peak(), 1, "never two bodies of 64 under 100");
        let roomy = Budget::new(1 << 20);
        let again = BulkExport {
            overwrite: true,
            ..ask
        };
        let summary = run_within(
            &roots,
            &again,
            &keys,
            &NameResolver::new(),
            &Cancel::new(),
            &Progress::new(),
            &roomy,
        )
        .expect("the export runs");
        assert_eq!(summary.total().native, 8);
        assert!(roomy.peak() >= 1);
    }

    /// An archive of one chunk-tabled row of `pieces`, as stored in `dir`, opened.
    fn chunked(dir: &Path, pieces: Vec<(Vec<u8>, bool)>) -> (PathBuf, File, Gta6Mount) {
        let path = dir.join("chunked.rpf");
        let bytes = fixture::archive(&[("top.bin", Made::Chunked(pieces))]);
        std::fs::write(&path, bytes).expect("written");
        let (mut file, keys) = (File::open(&path).expect("opened"), fixture::keys());
        let mount = Gta6Mount::open_root(&mut file, &keys).expect("opens");
        (path, file, mount)
    }

    fn three_chunks() -> Vec<(Vec<u8>, bool)> {
        vec![
            (b"zq_first ".repeat(4000), true),
            (vec![0x5A; 1000], false),
            (b"zq_last ".repeat(700), true),
        ]
    }

    #[test]
    fn a_streamed_row_is_byte_identical_to_a_whole_read() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let whole: Vec<u8> = three_chunks().into_iter().flat_map(|(b, _)| b).collect();
        let (path, mut file, mount) = chunked(dir.path(), three_chunks());
        let entry = mount.archive.entries[0].clone();
        let chunks = plain_chunks(&mount, &entry).expect("chunks");
        assert_eq!(chunks.len(), 3);
        assert_eq!(part_cost(&chunks), 36_000 + u64::from(chunks[0].stored));
        let out = dir.path().join("out");
        let target = out.join("top.bin");
        let len = streamed(&mut file, &mount, &entry, &chunks, &target, &ask(&out))
            .expect("it streams")
            .expect("no converter takes it");
        let read = mount.read_entry(&mut file, &entry).expect("read");
        assert_eq!(read, whole);
        assert_eq!(std::fs::read(&target).expect("written"), read);
        assert_eq!(len, whole.len() as u64);
        let all = dir.path().join("all");
        let summary = exported(&path, &ask(&all), &Cancel::new());
        assert_eq!(summary.total().native, 1, "{summary:?}");
        let written = std::fs::read(all.join("chunked.rpf/top.bin"));
        assert_eq!(written.expect("exported"), whole);
    }

    #[test]
    fn a_row_a_converter_takes_is_not_streamed_when_opened() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let (_, mut file, mount) = chunked(dir.path(), vec![(fixture::pso("zq"), true)]);
        let entry = mount.archive.entries[0].clone();
        let chunks = plain_chunks(&mount, &entry).expect("chunks");
        let out = dir.path().join("out");
        let target = out.join("top.bin");
        let opened = streamed(&mut file, &mount, &entry, &chunks, &target, &ask(&out));
        assert_eq!(opened, Ok(None));
        assert!(!target.exists());
        let native = BulkExport {
            open: false,
            ..ask(&out)
        };
        let len = streamed(&mut file, &mount, &entry, &chunks, &target, &native);
        assert_eq!(len, Ok(Some(fixture::pso("zq").len() as u64)));
    }

    #[test]
    fn a_converted_row_under_a_budget_of_one_byte_ends() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let (path, file, _) = chunked(dir.path(), vec![(fixture::pso("zq"), true)]);
        drop(file);
        let roots = roots_of(&path, None).expect("one root");
        let (keys, budget) = (fixture::keys(), Budget::new(1));
        let ask = BulkExport {
            jobs: 1,
            ..ask(&dir.path().join("out"))
        };
        let summary = run_within(
            &roots,
            &ask,
            &keys,
            &NameResolver::new(),
            &Cancel::new(),
            &Progress::new(),
            &budget,
        )
        .expect("the export runs");
        let total = summary.total();
        assert_eq!(total.converted + total.native, 1, "{summary:?}");
    }

    #[test]
    fn a_stream_that_fails_part_way_leaves_no_file() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let (path, file, mount) = chunked(dir.path(), three_chunks());
        drop(file);
        let entry = mount.archive.entries[0].clone();
        let chunks = plain_chunks(&mount, &entry).expect("chunks");
        let start = mount.absolute_start(&entry).expect("a start") as usize;
        let at = start
            + (chunks[0].stored as usize).next_multiple_of(16)
            + (chunks[1].stored as usize).next_multiple_of(16);
        let mut bytes = std::fs::read(&path).expect("read back");
        bytes[at..at + chunks[2].stored as usize].fill(0xFF);
        std::fs::write(&path, bytes).expect("spoilt");
        let out = dir.path().join("out");
        let mut file = File::open(&path).expect("opened");
        let target = out.join("top.bin");
        let failed = streamed(&mut file, &mount, &entry, &chunks, &target, &ask(&out));
        assert!(failed.is_err(), "{failed:?}");
        assert!(files_under(&out).is_empty(), "no file, whole or half");
        let summary = exported(&path, &ask(&out), &Cancel::new());
        assert_eq!(summary.total().failed, 1, "{summary:?}");
        assert!(files_under(&out).is_empty());
    }

    #[test]
    fn the_usage_states_the_default_budget() {
        let usage = super::super::USAGE;
        let ceiling = format!("at most {} MiB", MEMORY_CEILING >> 20);
        let unasked = format!("({} where it cannot be asked)", LIMIT >> 20);
        assert!(usage.contains(&ceiling) && usage.contains(&unasked));
        assert!(default_memory() <= MEMORY_CEILING && default_memory() > 0);
    }

    /// Read-only over the build: a dry run of its smallest archive counts files and writes nothing.
    #[test]
    fn a_dry_run_over_the_build_counts_files_and_writes_nothing() {
        const WHAT: &str = "rpf9 export --dry-run over a build";
        let env = |var: &str| {
            std::env::var_os(var)
                .map(PathBuf::from)
                .filter(|p| p.exists())
        };
        let (Some(snapshot), Some(build)) = (
            env(or_io::container::rpf::GTA6_SNAPSHOT_ENV),
            env("OPENRAGE_GTA6_BUILD"),
        ) else {
            or_test_support::skip_install(
                WHAT,
                format_args!(
                    "set {} and OPENRAGE_GTA6_BUILD",
                    or_io::container::rpf::GTA6_SNAPSHOT_ENV
                ),
            );
            return;
        };
        let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
        let smallest = (build_archives(&build).into_iter())
            .min_by_key(|p| std::fs::metadata(p).map_or(u64::MAX, |m| m.len()));
        let Some(archive) = smallest else {
            or_test_support::skip_install(WHAT, format_args!("no archive in the build"));
            return;
        };
        let out = tempfile::tempdir().expect("a scratch folder");
        let dry = BulkExport {
            dry_run: true,
            ..ask(&out.path().join("out"))
        };
        let roots = roots_of(&archive, None).expect("one root");
        let summary = run(
            &roots,
            &dry,
            &keys,
            &NameResolver::new(),
            &Cancel::new(),
            &Progress::new(),
        )
        .expect("the dry run runs");
        assert!(summary.total().planned > 0, "{summary:?}");
        assert!(!out.path().join("out").exists(), "nothing was written");
    }
}
