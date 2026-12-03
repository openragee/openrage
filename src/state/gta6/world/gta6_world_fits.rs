//! Whether the GTA VI map document the World screen last changed still fits its place in its archive, said when the change is
//! made and not first at Save: a patched copy, whose table the game still accepts, or a rebuilt archive, which it refuses.
//!
//! ⚠ **The save's own plan answers.** A worker plans the document's save into a copy of its archive as that save plans it
//! (`AppState::archive_copy_plan`) and writes nothing. The answer is of one revision of the document: a change, an Undo or an edit
//! made on the Map screen asks again, and the plan of the revision left is stopped.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use or_io::container::rpf::GtaViKeys;
use or_job::Cancel;

use crate::state::rpf_archive_open::tree_verbs::Writes;
use crate::state::{AppState, DocPayload};

/// Where a plan finds the keys the archive's tables open with.
pub(crate) type Keys = Arc<dyn Fn() -> Result<Arc<GtaViKeys>, String> + Send + Sync>;

/// What a save of a changed map into a copy of its archive would write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fit {
    /// Being planned.
    Asked,
    /// Nothing of the document is to be saved.
    Unedited,
    /// A patched copy: the changed body fits its place.
    Patched,
    /// A rebuilt archive, which the game refuses, and why each row keeps the copy from being patched in place.
    Rebuilt(Vec<String>),
    /// Not known, and why.
    Unknown(String),
}

impl Fit {
    /// What the panel says of it, and whether as a warning; nothing for a document with nothing to save.
    pub fn said(&self) -> Option<(String, bool)> {
        Some(match self {
            Self::Unedited => return None,
            Self::Asked => (
                tr!("Checking whether the changed map still fits its place in its archive…").to_string(),
                false,
            ),
            Self::Patched => (
                tr!("The changed map fits its place: saved into a copy of its archive, it goes in as a patched copy, whose table is unchanged").to_string(),
                false,
            ),
            Self::Rebuilt(kept) => (
                tr!(
                    "The changed map does not fit its place: saved into a copy of its archive, it needs a rebuilt archive, which the game refuses ({why})",
                    why = kept.join("; ")
                ),
                true,
            ),
            Self::Unknown(why) => (
                tr!(
                    "Whether the changed map fits its place in its archive is not known: {why}",
                    why = why
                ),
                true,
            ),
        })
    }
}

/// The document asked of, by its path and its revision then, and what is known of it.
type Held = (PathBuf, u64, Fit);

/// What is known of the map document the World screen last changed, and the plan under way.
#[derive(Default)]
pub struct WorldFits {
    held: Option<Held>,
    /// Stops the plan under way: it is of a revision the document left.
    stop: Option<Cancel>,
    answer: Arc<Mutex<Option<Held>>>,
    /// Where a plan finds its keys, where it is not the app's own.
    keys: Option<Keys>,
}

impl AppState {
    /// Ask whether the map document at `path` still fits its place, as it stands now: a worker plans its save and [`Self::world_fit`] says the answer.
    pub(in crate::state) fn world_fit_is_asked(&mut self, path: &Path) {
        let keys = (self.workbench.maps.gta6.world_fits.keys.clone()).unwrap_or_else(|| {
            let rpf9 = self.gta6.rpf9.clone();
            Arc::new(move || crate::state::rpf9_scan::rpf9_table::keys(&rpf9))
        });
        self.world_fit_ask(path, keys);
    }

    /// [`Self::world_fit_is_asked`], the plan and every later one finding its keys through `keys`.
    #[cfg(test)]
    pub(crate) fn world_fit_is_asked_with(
        &mut self,
        path: &Path,
        keys: impl Fn() -> Result<Arc<GtaViKeys>, String> + Send + Sync + 'static,
    ) {
        let keys: Keys = Arc::new(keys);
        self.workbench.maps.gta6.world_fits.keys = Some(Arc::clone(&keys));
        self.world_fit_ask(path, keys);
    }

    fn world_fit_ask(&mut self, path: &Path, keys: Keys) {
        let Some(doc) = self.meta_document_at(path) else {
            return;
        };
        let revision = match self.document(doc).map(|d| &d.payload) {
            Some(DocPayload::Meta(meta)) => meta.revision(),
            _ => return,
        };
        // ⚠ A document that stands as it was saved or read holds nothing to plan: the plan would call its body changed.
        let clean = self.document(doc).is_some_and(|d| !d.dirty);
        let plan = match clean {
            true => Err(String::new()),
            false => self.archive_copy_plan(doc),
        };
        let fits = &mut self.workbench.maps.gta6.world_fits;
        if let Some(stop) = fits.stop.take() {
            stop.set();
        }
        let plan = match plan {
            Ok(plan) => plan,
            // Nothing to save, as after an Undo back to what the build holds.
            Err(_) => {
                fits.held = Some((path.to_path_buf(), revision, Fit::Unedited));
                return;
            }
        };
        fits.held = Some((path.to_path_buf(), revision, Fit::Asked));
        let (stop, answer) = (Cancel::new(), Arc::clone(&fits.answer));
        fits.stop = Some(stop.clone());
        let path = path.to_path_buf();
        std::thread::spawn(move || {
            let planned = || {
                let keys = keys()?;
                plan(&keys, &mut |_, _, _| !stop.is_set())
            };
            let failed = Err(String::new());
            let fit = match or_world::pool::or_on_panic("a plan of a map's save", planned, failed) {
                Ok((Writes::Rebuilt, kept)) => Fit::Rebuilt(kept),
                Ok((Writes::Patched, _)) => Fit::Patched,
                // The document holds what its archive holds.
                Ok((Writes::AsRead, _)) => Fit::Unedited,
                Err(why) => Fit::Unknown(why),
            };
            // ⚠ A plan that was stopped says nothing: its answer would be of a revision the document left.
            if !stop.is_set() {
                *answer.lock().unwrap_or_else(|p| p.into_inner()) = Some((path, revision, fit));
            }
        });
    }

    /// What is known of whether the map document the World screen last changed fits its place, as that document stands now; asked again where it changed since. `None` where the screen changed no document that is still open.
    pub fn world_fit(&mut self) -> Option<Fit> {
        let path = self.workbench.maps.gta6.world_document.clone()?;
        let doc = self.meta_document_at(&path)?;
        let revision = match self.document(doc).map(|d| &d.payload) {
            Some(DocPayload::Meta(meta)) => meta.revision(),
            _ => return None,
        };
        let fits = &mut self.workbench.maps.gta6.world_fits;
        let answer = (fits.answer.lock().unwrap_or_else(|p| p.into_inner())).take();
        let of = |held: &Held| held.0 == path && held.1 == revision;
        if let Some(answer) = answer.filter(|answer| {
            fits.held
                .as_ref()
                .is_some_and(|held| (&held.0, held.1) == (&answer.0, answer.1))
        }) {
            fits.held = Some(answer);
        }
        if !fits.held.as_ref().is_some_and(of) {
            self.world_fit_is_asked(&path);
        }
        let held = self.workbench.maps.gta6.world_fits.held.as_ref();
        held.filter(|held| of(held)).map(|held| held.2.clone())
    }
}
