//! GTA VI's keys and names as the app holds them, and why an archive opened from disk is listed by
//! its scan rather than its table: no key is held, or its table does not open with the one held.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use or_io::container::rpf::{open_at, GtaViKeys, NameResolver, RPF9_MAGIC};

use crate::state::jobs::file_name;
use crate::state::rpf::Rpf9Session;
use crate::state::DocPayload;

/// Whether the table of the archive at `path` opens with `keys`, else the sentence that says a scan lists it.
pub(crate) fn table_opens(path: &Path, keys: Result<&GtaViKeys, String>) -> Result<(), String> {
    // A table cut short is said so before any key is asked for.
    if let Some(short) = crate::state::gta_vi::rpf9_cut_short_at(path) {
        return Err(scanned(path, short));
    }
    let keys = keys.map_err(|why| scanned(path, why))?;
    let mut file = File::open(path).map_err(|e| scanned(path, e.to_string()))?;
    open_at(&mut file, 0, keys).map_err(|e| scanned(path, e.to_string()))?;
    Ok(())
}

/// The sentence that says a scan lists the archive at `path` without its table, and `why`.
fn scanned(path: &Path, why: String) -> String {
    tr!(
        "{file} is listed by a scan without its table: {why}",
        file = file_name(path),
        why = why
    )
}

/// Where the keys are loaded from: the executable that unmasks them and the snapshot the
/// environment names.
type KeySource = (Option<PathBuf>, Option<std::ffi::OsString>);
type HeldKeys = BTreeMap<KeySource, Result<Arc<GtaViKeys>, String>>;

/// Per-session cache of unmasked GTA VI keys, resolver warm-up flag, and unopened-table toasts.
#[derive(Clone, Default)]
pub(in crate::state::rpf) struct Rpf9TableCache {
    keys: Arc<Mutex<HeldKeys>>,
    warming: Arc<AtomicBool>,
    offers: Arc<Mutex<BTreeMap<PathBuf, String>>>,
}

/// GTA VI's keys as the app loads them, held with the failure when none are found: unmasking a
/// snapshot reads and hashes a large executable. They are loaded again once their source changes.
pub(crate) fn keys(rpf9: &Rpf9Session) -> Result<Arc<GtaViKeys>, String> {
    keys_from(rpf9, gta6_keys_flow::executable())
}

/// The keys of the build of `platform`, which an archive states in its header, where that build's install folder is set; else [`keys`].
pub(crate) fn keys_of(
    rpf9: &Rpf9Session,
    platform: Option<or_io::Platform>,
) -> Result<Arc<GtaViKeys>, String> {
    let exe = platform.and_then(gta6_keys_flow::executable_of);
    keys_from(rpf9, exe.or_else(gta6_keys_flow::executable))
}

/// The keys the executable `exe` unmasks, held for each source they were loaded from, so two builds' keys are held side by side.
fn keys_from(rpf9: &Rpf9Session, exe: Option<PathBuf>) -> Result<Arc<GtaViKeys>, String> {
    let source: KeySource = (
        exe,
        std::env::var_os(or_io::container::rpf::GTA6_SNAPSHOT_ENV),
    );
    let mut held = rpf9
        .table
        .keys
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(keys) = held.get(&source) {
        return keys.clone();
    }
    let keys = gta6_keys_flow::load_gta6_keys_with(source.0.as_deref()).map(Arc::new);
    held.insert(source, keys.clone());
    if keys.is_ok() {
        warm_names(rpf9);
    }
    keys
}

/// The names of the [`or_io::container::rpf::default_names_dir`] folder, of the config dir's harvest and local resolved names, of the
/// default hash index and of the bundled words, built once a run.
///
/// ⚠ The first call reads millions of names and every other caller waits on it, so it runs only on
/// a worker; [`warm_names`] starts it there as soon as a GTA VI folder or key is met.
pub(crate) fn resolver() -> Arc<NameResolver> {
    let load = || {
        let dir = or_io::container::rpf::default_names_dir();
        let config = crate::state::prefs::config_root();
        Arc::new(names_from(dir.as_deref(), config.as_deref()))
    };
    Arc::clone(RESOLVER.get_or_init(load))
}

static RESOLVER: OnceLock<Arc<NameResolver>> = OnceLock::new();

/// The names [`resolver`] built, if a worker has built them; never waits, so the UI thread may ask.
pub(crate) fn resolver_if_built() -> Option<Arc<NameResolver>> {
    RESOLVER.get().cloned()
}

/// The names of `dir` and `config`'s harvest, then each name the default hash index holds with no game data, under its GTA VI path hash, then the bundled words.
fn names_from(dir: Option<&Path>, config: Option<&Path>) -> NameResolver {
    // Installs the schema snapshot, which the default index reads once and keeps.
    crate::state::meta_schema();
    let mut names = NameResolver::load_cached(dir, config);
    // `insert` keeps the first name a hash is given, so the user's own names win.
    for name in or_io::meta::binary::hash_index::default_hash_index().names() {
        names.insert(or_io::gta6::hash::name_hash64(name.as_bytes()), name);
    }
    names.merge_vocabulary(&or_io::gta6::names::Vocabulary::bundled());
    names
}

/// Builds [`resolver`] on a worker once a run where keys are held, before an archive asks for it.
pub(crate) fn warm_names(rpf9: &Rpf9Session) {
    if RESOLVER.get().is_some() {
        return;
    }
    if rpf9.table.warming.swap(true, Ordering::AcqRel) {
        return;
    }
    let rpf9 = rpf9.clone();
    std::thread::spawn(move || {
        // Names are read only for a run that holds keys: an archive opens with none otherwise.
        if keys(&rpf9).is_ok() {
            resolver();
        }
        rpf9.table.warming.store(false, Ordering::Release);
    });
}

fn offers(rpf9: &Rpf9Session) -> MutexGuard<'_, BTreeMap<PathBuf, String>> {
    rpf9.table
        .offers
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// On the load's worker, keep why the scan lists the RPF9 archive at `path` where its table does not open.
pub(in crate::state) fn offer(rpf9: &Rpf9Session, path: &Path) {
    let mut head = [0u8; 4];
    let rpf9_file = File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && u32::from_le_bytes(head) == RPF9_MAGIC;
    if !rpf9_file {
        return;
    }
    let keys = keys(rpf9);
    if let Err(why) = table_opens(path, keys.as_deref().map_err(Clone::clone)) {
        // What `offer_unopened` kept of the tree's own open says more, and stays.
        offers(rpf9).entry(path.to_path_buf()).or_insert(why);
    }
}

/// On the load's worker, keep `why` the RPF9 archive at `path` did not open as a tree with the keys held, for the toast its scan's tab says.
pub(in crate::state) fn offer_unopened(rpf9: &Rpf9Session, path: &Path, why: String) {
    offers(rpf9).insert(path.to_path_buf(), scanned(path, why));
}

impl crate::state::AppState {
    /// Say in a toast why the scan lists each archive whose tab is open, once that tab is open.
    pub(in crate::state) fn poll_table_opens(&mut self) {
        let opened: Vec<PathBuf> = {
            let offers = offers(&self.gta6.rpf9);
            if offers.is_empty() {
                return;
            }
            (offers.keys())
                .filter(|path| {
                    self.documents.iter().any(|d| {
                        d.path.as_deref() == Some(path.as_path())
                            && matches!(&d.payload, DocPayload::Rpf9(scan) if scan.start == 0)
                    })
                })
                .cloned()
                .collect()
        };
        for path in opened {
            let why = offers(&self.gta6.rpf9).remove(&path);
            if let Some(why) = why {
                self.show_info_toast(why);
            }
        }
    }
}

pub(crate) mod gta6_keys_held;

pub(crate) mod gta6_keys_flow;

mod names_cache;

pub(crate) mod gta6_archive_save;
