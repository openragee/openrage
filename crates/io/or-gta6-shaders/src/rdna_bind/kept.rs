//! What a session keeps for the next one: translations under a folder, and the effect containers
//! of an archive as they were read, so that opening a model again reads and translates nothing.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use or_io::gta5::shaders::sgd5::Sgd5File;

use super::Native;
use crate::rdna::{Lowered, Options, Program};
use crate::rdna_cache::{Cache, Cached, Key};

/// The stored form of the containers: a change to what a container reads as takes a new number.
const CONTAINERS: u32 = 1;

struct ActiveCache {
    dir: Option<PathBuf>,
    cache: Arc<Cache>,
    /// Entries cached in memory before a disk folder was configured, so configuring one later
    /// preserves and persists them without re-translating.
    pre_disk: Vec<(Key, Arc<Cached>)>,
}

struct TranslationStore {
    inner: Mutex<Option<ActiveCache>>,
}

impl TranslationStore {
    const fn new() -> Self {
        Self {
            inner: Mutex::new(None),
        }
    }

    fn keep_in(&self, dir: PathBuf) {
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        match guard.as_mut() {
            Some(active) if active.dir.as_ref() == Some(&dir) => {}
            Some(active) => {
                let next = Arc::new(Cache::on_disk(dir.clone()));
                for (key, cached) in active.pre_disk.drain(..) {
                    next.put(key, (*cached).clone());
                }
                active.dir = Some(dir);
                active.cache = next;
            }
            None => {
                *guard = Some(ActiveCache {
                    dir: Some(dir.clone()),
                    cache: Arc::new(Cache::on_disk(dir)),
                    pre_disk: Vec::new(),
                });
            }
        }
    }

    fn active(&self) -> (Arc<Cache>, bool) {
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let active = guard.get_or_insert_with(|| ActiveCache {
            dir: None,
            cache: Arc::new(Cache::in_memory()),
            pre_disk: Vec::new(),
        });
        (Arc::clone(&active.cache), active.dir.is_some())
    }

    fn record_pre_disk(&self, cache: &Arc<Cache>, key: Key, cached: &Arc<Cached>) {
        let seed = {
            let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(active) = guard.as_mut() else {
                return;
            };
            if active.dir.is_none() {
                if !active.pre_disk.iter().any(|(kept, _)| *kept == key) {
                    active.pre_disk.push((key, Arc::clone(cached)));
                }
                None
            } else if !Arc::ptr_eq(&active.cache, cache) {
                // `keep_in` raced while this entry was translating in memory.
                Some(Arc::clone(&active.cache))
            } else {
                None
            }
        };
        if let Some(disk) = seed {
            disk.put(key, (**cached).clone());
        }
    }

    fn get_or_translate(&self, program: &Program, options: &Options) -> (Arc<Cached>, bool) {
        let (cache, has_dir) = self.active();
        let (cached, hit) = cache.get_or_translate(program, options);
        if !has_dir {
            self.record_pre_disk(&cache, Key::of(program, options), &cached);
        }
        (cached, hit)
    }

    fn lower(
        &self,
        native: &Native,
        half_slots: &std::collections::BTreeSet<u8>,
    ) -> Result<Lowered, String> {
        super::lower_by(half_slots, |options| {
            match &*self.get_or_translate(&native.program, options).0 {
                Cached::Translated(lowered) => Ok((**lowered).clone()),
                Cached::Refused { message, .. } => Err(message.clone()),
            }
        })
    }

    fn lower_unless(
        &self,
        native: &Native,
        half_slots: &std::collections::BTreeSet<u8>,
        refused: &dyn Fn(&Lowered) -> Option<String>,
    ) -> Result<Lowered, String> {
        // ⚠ The second lowering `lower_by` makes states floats for the textures it loads, the kind
        // the first declares them as where none is stated: both bind the same resources, so a
        // refusal by its bindings of the first is the second's, and neither is optimised.
        super::lower_by(half_slots, |options| {
            let (cache, has_dir) = self.active();
            match cache.get_or_translate_unless(&native.program, options, refused) {
                Ok((cached, _)) => {
                    if !has_dir {
                        self.record_pre_disk(&cache, Key::of(&native.program, options), &cached);
                    }
                    match &*cached {
                        Cached::Translated(lowered) => Ok((**lowered).clone()),
                        Cached::Refused { message, .. } => Err(message.clone()),
                    }
                }
                Err(why) => {
                    if !has_dir && !options.unoptimised {
                        let unoptimised = Options {
                            unoptimised: true,
                            ..options.clone()
                        };
                        let key = Key::of(&native.program, &unoptimised);
                        if let Some(cached) = cache.get(&key) {
                            self.record_pre_disk(&cache, key, &cached);
                        }
                    }
                    Err(why)
                }
            }
        })
    }
}

static TRANSLATIONS: TranslationStore = TranslationStore::new();

/// Keep translations in files under `dir` as well as in memory. Calling this after a program was
/// already lowered upgrades the cache to `dir` while preserving entries already cached in memory.
pub fn keep_translations_in(dir: impl Into<PathBuf>) {
    TRANSLATIONS.keep_in(dir.into());
}

/// Handle to the translations a session keeps, reading the current backing cache on each lookup.
pub(super) struct Translations;

impl Translations {
    pub(super) fn get_or_translate(
        &self,
        program: &Program,
        options: &Options,
    ) -> (Arc<Cached>, bool) {
        TRANSLATIONS.get_or_translate(program, options)
    }
}

/// The translations a session keeps, of whatever options a program is lowered under.
pub(super) fn translations() -> Translations {
    Translations
}

pub use super::walk_file::{shadow_walk, LoweredWalk, WALKS};

/// `native` lowered as [`super::lower`] lowers it, once: a program lowered before, in this
/// session or one that kept its translations, is read back. `Err` is the refusal as it is said.
pub fn lower(
    native: &Native,
    half_slots: &std::collections::BTreeSet<u8>,
) -> Result<Lowered, String> {
    TRANSLATIONS.lower(native, half_slots)
}

/// [`lower`], where `refused` says why the caller refuses the lowering it feeds a stage from
/// whatever the optimiser makes of it: that lowering is not optimised, and `Err` is the refusal.
pub fn lower_unless(
    native: &Native,
    half_slots: &std::collections::BTreeSet<u8>,
    refused: &dyn Fn(&Lowered) -> Option<String>,
) -> Result<Lowered, String> {
    TRANSLATIONS.lower_unless(native, half_slots, refused)
}

/// The effect containers of an archive, each with its offset there, as the bytes a file holds.
pub fn encode_containers(containers: &[(u64, &Sgd5File)]) -> Vec<u8> {
    let mut out = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
    // Neither the serialisation of plain data nor a write to memory fails.
    let _ = bincode::serialize(&(CONTAINERS, containers)).map(|bytes| out.write_all(&bytes));
    out.finish().unwrap_or_default()
}

/// What [`encode_containers`] wrote; `None` for bytes of another form or cut short.
pub fn decode_containers(bytes: &[u8]) -> Option<Vec<(u64, Sgd5File)>> {
    let mut plain = Vec::new();
    (flate2::read::DeflateDecoder::new(bytes).read_to_end(&mut plain)).ok()?;
    let (form, containers): (u32, Vec<(u64, Sgd5File)>) = bincode::deserialize(&plain).ok()?;
    (form == CONTAINERS).then_some(containers)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::*;
    use crate::dxil::ShaderKind;

    const S_ENDPGM: u32 = 0xBF81_0000;

    fn native_program(words: Vec<u32>) -> Native {
        Native {
            program: Program {
                kind: ShaderKind::Pixel,
                slot: 0,
                words,
                wave32: false,
                inputs: Vec::new(),
                vertex_inputs: Vec::new(),
                position_read: 0,
                front_face: false,
                launch: None,
            },
            records: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
        }
    }

    fn cache_file(dir: &Path, key: &Key) -> PathBuf {
        let hex = key.hex();
        dir.join(&hex[..2]).join(&hex[2..])
    }

    #[test]
    fn lowering_before_keep_translations_in_still_persists_and_reads_from_dir() {
        let dir = tempfile::tempdir().unwrap();
        let first = native_program(vec![S_ENDPGM]);
        let second = native_program(vec![S_ENDPGM, S_ENDPGM]);
        let options = Options::default();
        let first_key = Key::of(&first.program, &options);
        let second_key = Key::of(&second.program, &options);

        // Lower before configuring a disk directory: cached in memory first.
        let store = TranslationStore::new();
        let _ = store.lower(&first, &BTreeSet::new());
        let (_, hit_in_memory) = store.get_or_translate(&first.program, &options);
        assert!(hit_in_memory);
        assert!(!cache_file(dir.path(), &first_key).exists());

        // Late configuration upgrades to disk, preserving and persisting the pre-disk entry.
        store.keep_in(dir.path().to_path_buf());
        assert!(cache_file(dir.path(), &first_key).is_file());
        let (_, preserved) = store.get_or_translate(&first.program, &options);
        assert!(preserved);

        // Calling keep_in with the same folder is a no-op and keeps in-memory entries.
        store.keep_in(dir.path().to_path_buf());
        let (_, still_cached) = store.get_or_translate(&first.program, &options);
        assert!(still_cached);

        // Subsequent lowerings persist to the configured folder too.
        let _ = store.lower(&second, &BTreeSet::new());
        assert!(cache_file(dir.path(), &second_key).is_file());

        // A fresh store that also lowers before keep_in reads existing entries from dir afterwards.
        let third = native_program(vec![S_ENDPGM, S_ENDPGM, S_ENDPGM]);
        let fresh = TranslationStore::new();
        let _ = fresh.lower(&third, &BTreeSet::new());
        fresh.keep_in(dir.path().to_path_buf());
        let (_, hit_from_disk) = fresh.get_or_translate(&second.program, &options);
        assert!(hit_from_disk);
    }
}
