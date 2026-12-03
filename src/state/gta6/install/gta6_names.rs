//! The names GTA VI archives' bodies spell, as the app keeps and serves them: the vocabulary of
//! every archive harvested, which names a hash a map or a texture pack states, and the name each
//! drawable and fragment states of itself, by its offset, which a scan's list shows beside it. A
//! harvest of a folder's archives runs as a job, and what it finds is served as soon as it ends.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use or_io::container::rpf::RPF9_MAGIC;
use or_io::gta6::names::{
    self, load_labels, Labels, TextureUse, TextureUses, Vocabulary, HARVEST_PREFIX,
};
use or_io::gta6::texture_names::{name_keys_by, parameter_name};
use or_job::{Cancel, Progress};

use super::InstallSession;
use crate::state::gta6_texture_naming::{NamingEnded, TextureNaming};
use crate::state::jobs::file_name;
use crate::state::AppState;

/// The vocabulary served, and whether the kept one was asked for this session.
#[derive(Default)]
struct Served {
    vocabulary: Arc<Vocabulary>,
    asked: bool,
}

#[derive(Clone, Default)]
pub(crate) struct NamesState {
    held: Arc<Mutex<BTreeMap<PathBuf, Arc<Labels>>>>,
    served: Arc<Mutex<Option<Served>>>,
    /// Whether a harvest runs, which the folder's bar says and one harvest at a time needs.
    harvesting: Arc<AtomicBool>,
    /// The textures the harvested archives' models name by key, once asked for.
    uses: Arc<Mutex<Option<Arc<TextureUses>>>>,
}

fn held(install: &InstallSession) -> MutexGuard<'_, BTreeMap<PathBuf, Arc<Labels>>> {
    install.names.held.lock().unwrap_or_else(|p| p.into_inner())
}

fn served(install: &InstallSession) -> MutexGuard<'_, Option<Served>> {
    install
        .names
        .served
        .lock()
        .unwrap_or_else(|p| p.into_inner())
}

/// The names kept of the bodies of `archive`, by offset; none where none were kept.
// Read once an archive until a harvest ends, which forgets them all.
pub(crate) fn labels(install: &InstallSession, archive: &Path) -> Arc<Labels> {
    let mut held = held(install);
    if let Some(labels) = held.get(archive) {
        return labels.clone();
    }
    let labels = crate::state::prefs::config_root()
        .map_or_else(Labels::new, |root| load_labels(&root, archive));
    let labels = Arc::new(labels);
    held.insert(archive.to_path_buf(), labels.clone());
    labels
}

/// Add `more` to the names kept of the bodies of `archive`, by offset, for this session alone.
pub(crate) fn add_labels(install: &InstallSession, archive: &Path, more: Labels) {
    let mut all = (*labels(install, archive)).clone();
    all.extend(more);
    held(install).insert(archive.to_path_buf(), Arc::new(all));
}

/// The vocabulary of every archive harvested: empty until the kept one is read, on a worker the
/// first ask starts, since it holds every name.
pub(crate) fn vocabulary(install: &InstallSession) -> Arc<Vocabulary> {
    let mut slot = served(install);
    let served = slot.get_or_insert_with(Served::default);
    if !std::mem::replace(&mut served.asked, true) {
        let root = crate::state::prefs::config_root();
        let worker_install = install.clone();
        std::thread::spawn(move || {
            let kept = root.map_or_else(Vocabulary::default, |root| {
                Vocabulary::load(&names::vocabulary_file(&root))
            });
            // A harvest that ended meanwhile serves more than the file read before it.
            let corpus = !corpus().is_empty();
            if (!kept.is_empty() || corpus) && vocabulary(&worker_install).is_empty() {
                serve(&worker_install, kept);
            }
        });
    }
    Arc::clone(&served.vocabulary)
}

/// Shared candidates and external names, read once independently of a harvest.
fn corpus() -> &'static Vocabulary {
    static READ: std::sync::OnceLock<Vocabulary> = std::sync::OnceLock::new();
    READ.get_or_init(|| {
        let local = crate::state::prefs::config_root().map(|root| root.join("gta6_names"));
        or_io::container::rpf::NameResolver::load_with_sources(None, local.as_deref())
            .vocabulary()
            .clone()
    })
}

/// Serve `vocabulary` and the corpus from now on.
fn serve(install: &InstallSession, mut vocabulary: Vocabulary) {
    vocabulary.merge(corpus());
    let now = Served {
        vocabulary: Arc::new(vocabulary),
        asked: true,
    };
    *served(install) = Some(now);
    // The textures the archives' models name are read again when next asked.
    *uses_slot(install) = None;
}

fn uses_slot(install: &InstallSession) -> MutexGuard<'_, Option<Arc<TextureUses>>> {
    install.names.uses.lock().unwrap_or_else(|p| p.into_inner())
}

/// The textures the models of every archive harvested name by key: none until the kept ones are
/// read, on a worker the first ask starts, since a whole install's are some hundred thousand.
// ponytail: a read that began before a harvest ended serves what it read after it; the harvest
// after that, or a restart, serves the files as they are.
pub(crate) fn texture_uses(install: &InstallSession) -> Arc<TextureUses> {
    let mut slot = uses_slot(install);
    if let Some(uses) = &*slot {
        return Arc::clone(uses);
    }
    let none = Arc::new(TextureUses::new());
    *slot = Some(Arc::clone(&none));
    if let Some(root) = crate::state::prefs::config_root() {
        let worker_install = install.clone();
        std::thread::spawn(move || {
            let kept = names::load_texture_uses(&root);
            *uses_slot(&worker_install) = Some(Arc::new(kept));
        });
    }
    none
}

/// What the texture `key` keys is used by, as [`said_use`] says it; `None` where no model of an
/// archive harvested names the key.
pub(crate) fn texture_use_label(install: &InstallSession, key: u64) -> Option<String> {
    texture_uses(install).get(&key).map(said_use)
}

/// What a texture is used by, for one no name is known for: the first model a harvest found to
/// name its key, the parameter that binds it there, and how many models more name it.
pub(crate) fn said_use(used: &TextureUse) -> String {
    let parameter = parameter_name(used.parameter)
        .map_or_else(|| format!("hash_{:08X}", used.parameter), str::to_string);
    match used.models.saturating_sub(1) {
        0 => tr!(
            "used by {model} as {parameter}",
            model = used.model,
            parameter = parameter
        ),
        more => tr_n!(
            "used by {model} as {parameter}, and by {count} model more",
            "used by {model} as {parameter}, and by {count} models more",
            more,
            model = used.model,
            parameter = parameter
        ),
    }
}

/// Which of `keys`, by their place, key a texture whose first model's name holds `needle`.
pub(crate) fn used_by_model(
    keys: impl Iterator<Item = u64>,
    uses: &TextureUses,
    needle: &str,
) -> Vec<usize> {
    let used = |key: &u64| (uses.get(key)).is_some_and(|used| used.model.contains(needle));
    let places = keys.enumerate().filter(|(_, key)| used(key));
    places.map(|(place, _)| place).collect()
}

/// The name the 32-bit `hash` names alone in the vocabulary.
pub(crate) fn name32(install: &InstallSession, hash: u32) -> Option<String> {
    vocabulary(install).name32(hash).map(str::to_string)
}

/// What a 32-bit name hash of a GTA VI body is shown as: the name `vocabulary` holds for it alone,
/// else the one GTA VI's name snapshot gives, else `hash_` and its digits.
fn said32_in(vocabulary: &Vocabulary, hash: u32) -> String {
    vocabulary.name32(hash).map_or_else(
        || {
            let _names = or_io::meta::binary::hash_index::title_names();
            or_io::meta::binary::hash_index::default_hash_index().name_or_literal(hash)
        },
        str::to_string,
    )
}

/// [`said32_in`] the vocabulary of every archive harvested.
pub(crate) fn said32(install: &InstallSession, hash: u32) -> String {
    said32_in(&vocabulary(install), hash)
}

/// The name the 64-bit `word` names in the vocabulary, else `hash_` and its digits.
pub(crate) fn said64(install: &InstallSession, word: u64) -> String {
    (vocabulary(install).name64(word)).map_or_else(|| format!("hash_{word:016X}"), str::to_string)
}

/// Whether a harvest runs now.
pub(crate) fn harvesting(install: &InstallSession) -> bool {
    install.names.harvesting.load(Ordering::Relaxed)
}

/// Says no harvest runs once its worker ends, however it ends.
struct Harvesting(Arc<AtomicBool>);

impl Drop for Harvesting {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

/// Whether the file at `path` starts as a GTA VI archive does.
fn is_rpf9(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 4];
    let read = std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut head));
    read.is_ok() && u32::from_le_bytes(head) == RPF9_MAGIC
}

/// What a harvest of `archives` gave: the names new to `vocabulary`, the bodies that state their
/// own name, and whether `cancel` stopped it; the labels of each archive read whole are kept
/// under `config`.
fn harvest_into(
    vocabulary: &mut Vocabulary,
    archives: &[PathBuf],
    config: &Path,
    threads: usize,
    cancel: &Cancel,
    progress: &Progress,
) -> (usize, usize, bool) {
    let sizes: Vec<u64> = (archives.iter())
        .map(|path| std::fs::metadata(path).map_or(0, |m| m.len()))
        .collect();
    let total = sizes.iter().sum::<u64>().max(1);
    let (before, mut done, mut labelled) = (vocabulary.len(), 0u64, 0);
    let mut map_words = HashSet::new();
    for (path, &size) in archives.iter().zip(&sizes) {
        if cancel.is_set() {
            break;
        }
        progress.now_on(file_name(path));
        if is_rpf9(path) {
            let stop = || cancel.is_set();
            let reached = |at: u64, _: u64| progress.reached(done + at.min(size), total);
            match names::harvest_archive(path, HARVEST_PREFIX, threads, &stop, &reached) {
                Ok(gave) => {
                    vocabulary.merge(&gave.vocabulary);
                    map_words.extend(gave.map_words.iter().copied());
                    if !gave.stopped {
                        labelled += gave.labels.len();
                        if let Err(error) = names::save_labels(config, path, &gave.labels) {
                            tracing::warn!(%error, archive = %path.display(), "the names its bodies state were not kept");
                        }
                        if let Err(error) = names::save_texture_uses(config, path, &gave.textures) {
                            tracing::warn!(%error, archive = %path.display(), "the textures its models name were not kept");
                        }
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, archive = %path.display(), "the archive was not harvested for names");
                }
            }
        }
        done += size;
        progress.reached(done, total);
    }
    // A map body spells no name: the rules give the maps read the names that follow from those held.
    or_io::gta6::map_names::hold_map_names(vocabulary, &map_words);
    (vocabulary.len() - before, labelled, cancel.is_set())
}

/// Learn, for each key of `keys`, the name `vocabulary` holds for it, then the names the naming
/// rules give from each name it holds with an ending, then those the map kind and level-of-detail
/// rules give from each name it holds with none; how many keys were named, and whether `cancel`
/// stopped it.
fn name_textures(
    ttpf: &crate::state::ttpf_document::TtpfSession,
    vocabulary: &Vocabulary,
    keys: &HashSet<u64>,
    cancel: &Cancel,
    progress: &Progress,
) -> (usize, bool) {
    let spelled =
        (keys.iter()).filter_map(|key| Some((*key, vocabulary.name64(*key)?.to_string())));
    let mut named = crate::state::ttpf_document::learn_named(ttpf, spelled);
    let (total, done) = (vocabulary.len() as u64, AtomicU64::new(0));
    let go_on = |more: usize| {
        let more = more as u64;
        progress.reached(done.fetch_add(more, Ordering::Relaxed) + more, total);
        !cancel.is_set()
    };
    // One pass over the names with an ending, then one over the others, each on every core.
    for plain in [false, true] {
        let found = match plain {
            false => name_keys_by(vocabulary.resource_names(), keys, plain, &go_on),
            true => name_keys_by(vocabulary.plain_names(), keys, plain, &go_on),
        };
        let found = found.into_iter().map(|(key, (name, _))| (key, name));
        named += crate::state::ttpf_document::learn_named(ttpf, found);
        if cancel.is_set() {
            return (named, true);
        }
    }
    (named, false)
}

impl AppState {
    /// Harvest, as a job, the names the bodies of every GTA VI archive under `root` spell into
    /// the kept vocabulary, serve it, and name the keys of the folder's texture packs from it.
    pub fn harvest_gta6_names(&mut self, root: &Path) {
        let Some(config) = crate::state::prefs::config_root() else {
            self.show_info_toast(tr!(
                "The names cannot be kept: this run has no configuration folder"
            ));
            return;
        };
        let install = self.gta6.install.clone();
        let ttpf = self.gta6.ttpf.clone();
        if install.names.harvesting.swap(true, Ordering::Relaxed) {
            return;
        }
        let packs = crate::state::gta6_texture_index::pack_keys(root);
        let doing = tr!(
            "Harvesting the names the GTA VI archives under {folder} spell",
            folder = root.display()
        );
        let root = root.to_path_buf();
        let run = TextureNaming::run(doing, move |cancel, progress| {
            let _running = Harvesting(Arc::clone(&install.names.harvesting));
            let archives = or_title::install::gta6_files::list(&root).archive_paths();
            let file = names::vocabulary_file(&config);
            let mut vocabulary = Vocabulary::load(&file);
            let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
            let (new, labelled, stopped) = harvest_into(
                &mut vocabulary,
                &archives,
                &config,
                threads,
                cancel,
                progress,
            );
            // What the archives read before a stop spell is kept too.
            if let Err(error) = vocabulary.save(&file) {
                tracing::warn!(%error, "the harvested names were not kept");
            }
            let held = vocabulary.len();
            let keys = match stopped {
                true => None,
                false => packs(cancel, progress),
            };
            let named = keys.map(|keys| name_textures(&ttpf, &vocabulary, &keys, cancel, progress));
            serve(&install, vocabulary);
            // The harvest wrote each archive's labels anew: they are read again when next asked.
            // ⚠ Not where the kept vocabulary is first read: that forgets the names a session
            // added, and a weapon opened after it finds no part.
            self::held(&install).clear();
            match named {
                Some((keys, false)) => NamingEnded::Names {
                    names: held,
                    new,
                    labelled,
                    keys,
                },
                _ => NamingEnded::Stopped,
            }
        });
        self.gta6_finders.texture_naming.push(run);
    }

    /// Harvest the names of the GTA VI folder open in a tab, the tab in front first; a toast
    /// where no tab holds one.
    pub fn harvest_names_of_the_open_gta6_folder(&mut self) {
        let is_gta_vi = |folder: &PathBuf| {
            let game = or_title::Game::detect_from_root(folder);
            folder.is_dir() && game.is_some_and(crate::state::gta_vi::read_by_scan)
        };
        let tabs = (self.active_document().into_iter()).chain(self.documents.iter());
        let root = tabs.filter_map(|doc| doc.path.clone()).find(is_gta_vi);
        match root {
            Some(root) => self.harvest_gta6_names(&root),
            None => self.show_info_toast(tr!(
                "Open a GTA VI folder first: its archives are what the names are harvested from"
            )),
        }
    }
}

#[cfg(test)]
mod tests {

    use or_io::container::rpf::{write_rpf9_resource, Rpf9Form, Rpf9Sections};
    use or_io::gta6::hash::{name_hash32, name_hash64};

    use super::*;

    /// A made-up drawable that states `name`, as a loose resource file: a root whose 0x08 points
    /// at its block map, 0x10 and 0x50 at a record, and 0xA8 at the name.
    fn drawable_file(name: &str) -> Vec<u8> {
        let mut v = vec![0u8; 0x100];
        for (at, target) in [(0x08, 0xE0u64), (0x10, 0xC0), (0x50, 0xC0), (0xA8, 0xD0)] {
            v[at..at + 8].copy_from_slice(&(0x5000_0000 + target).to_le_bytes());
        }
        assert!(name.len() < 0x10, "the name lies before the block map");
        v[0xD0..0xD0 + name.len()].copy_from_slice(name.as_bytes());
        let sections = Rpf9Sections {
            form: Rpf9Form::BlockMapped,
            virtual_section: v,
            physical: Vec::new(),
        };
        write_rpf9_resource(&sections).expect("a resource")
    }

    /// A made-up archive: an RPF9 magic, then each of `bodies` at a page of its own.
    fn archive_file(path: &Path, bodies: &[Vec<u8>]) -> Vec<u64> {
        let mut bytes = RPF9_MAGIC.to_le_bytes().to_vec();
        let mut offsets = Vec::new();
        for body in bodies {
            bytes.resize(bytes.len().next_multiple_of(0x1000), 0);
            offsets.push(bytes.len() as u64);
            bytes.extend_from_slice(body);
        }
        bytes.resize(bytes.len().next_multiple_of(0x1000), 0);
        std::fs::write(path, bytes).expect("a made-up archive");
        offsets
    }

    #[test]
    fn a_harvest_keeps_the_names_and_labels_of_each_archive_and_a_stop_ends_it() {
        let config = tempfile::tempdir().expect("a configuration folder");
        let folder = tempfile::tempdir().expect("a scratch folder");
        let archive = folder.path().join("zq_models.rpf");
        let other = folder.path().join("zq_other.rpf");
        let offsets = archive_file(
            &archive,
            &[drawable_file("zq_hut_03.#dr"), drawable_file("zq_mast.#dr")],
        );
        // Another archive generation: no scan reads it.
        std::fs::write(&other, b"RPF7 zq_never_read.#dr\0").expect("a made-up file");

        let (cancel, progress) = (Cancel::new(), Progress::new());
        let mut vocabulary = Vocabulary::default();
        let archives = [archive.clone(), other];
        let (new, labelled, stopped) = harvest_into(
            &mut vocabulary,
            &archives,
            config.path(),
            2,
            &cancel,
            &progress,
        );
        assert!(!stopped);
        assert_eq!(labelled, 2);
        assert_eq!(new, vocabulary.len());
        assert_eq!(
            vocabulary.confirmed(name_hash32(b"zq_hut_03"), name_hash64(b"zq_hut_03")),
            Some("zq_hut_03")
        );
        assert_eq!(vocabulary.name64(name_hash64(b"zq_never_read")), None);
        let wanted = Labels::from([
            (offsets[0], "zq_hut_03.#dr".to_string()),
            (offsets[1], "zq_mast.#dr".to_string()),
        ]);
        assert_eq!(load_labels(config.path(), &archive), wanted);
        let now = progress.snapshot();
        assert_eq!(now.attempted, now.total);

        cancel.set();
        let mut none = Vocabulary::default();
        let read = harvest_into(&mut none, &archives, config.path(), 2, &cancel, &progress);
        assert_eq!(read, (0, 0, true));
        assert!(none.is_empty());
    }
}
