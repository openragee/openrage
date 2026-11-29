//! The offer to install the GTA VI mod loader that came with this OpenRage, made over a folder that holds the Xbox Series build.
//!
//! ⚠ The loader is `or_loader.dll` beside the running executable, and it is installed by a copy
//! into the mods folder of each emulator found. The files are read on a worker, once a folder.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use or_title::Game;

use crate::state::{AppState, DocumentId};

/// The loader's file name, beside OpenRage and in the mods folder.
const LOADER: &str = "or_loader.dll";

/// The emulators that run the Xbox Series build, each by the name of its folder under `%LOCALAPPDATA%`, which holds its `mods`.
const EMULATORS: [&str; 2] = ["victory", "Kelvaroq"];

/// What the banner over a GTA VI Xbox Series build offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoaderOffer {
    /// No loader is installed.
    Missing,
    /// The installed loader is not the one that came with this OpenRage.
    Differs,
}

/// An offer and the emulators it is made for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    pub what: LoaderOffer,
    /// The emulators found whose loader is missing or differs, by name.
    pub emulators: Vec<&'static str>,
}

/// One offer over what each emulator found is offered: a missing loader is said before one that differs.
pub fn offered(
    each: impl IntoIterator<Item = (&'static str, Option<LoaderOffer>)>,
) -> Option<Offered> {
    let (emulators, offers): (Vec<_>, Vec<_>) = each
        .into_iter()
        .filter_map(|(emulator, offer)| Some((emulator, offer?)))
        .unzip();
    let what = if offers.contains(&LoaderOffer::Missing) {
        LoaderOffer::Missing
    } else {
        *offers.first()?
    };
    Some(Offered { what, emulators })
}

/// What to offer over a folder, from whether it holds the Xbox Series build and the bytes of the loader beside OpenRage and of the installed one.
pub fn loader_offer(
    xbox_build: bool,
    bundled: Option<&[u8]>,
    installed: Option<&[u8]>,
) -> Option<LoaderOffer> {
    let bundled = bundled.filter(|_| xbox_build)?;
    match installed {
        None => Some(LoaderOffer::Missing),
        Some(installed) if installed != bundled => Some(LoaderOffer::Differs),
        Some(_) => None,
    }
}

/// Copy the loader at `bundled` into the folder `mods`, which is made when it is missing, over any loader there.
pub fn install_loader(bundled: &Path, mods: &Path) -> io::Result<PathBuf> {
    std::fs::create_dir_all(mods)?;
    let installed = mods.join(LOADER);
    std::fs::copy(bundled, &installed)?;
    Ok(installed)
}

/// The loader a Windows package ships beside the executable.
fn bundled_loader() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join(LOADER))
}

/// Where `emulator` looks for mods.
fn mods_folder(emulator: &str) -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(local).join(emulator).join("mods"))
}

/// What to offer over `folder`, read from the disk: an emulator is found when its folder is there.
fn read_offer(folder: &Path) -> Option<Offered> {
    // The loader and the emulators it is loaded by are Windows programs.
    if !cfg!(windows) || Game::detect_from_root(folder) != Some(Game::GtaVI) {
        return None;
    }
    let bundled = std::fs::read(bundled_loader()?).ok();
    offered(EMULATORS.into_iter().filter_map(|emulator| {
        let mods = mods_folder(emulator)?;
        if !mods.parent()?.is_dir() {
            return None;
        }
        let installed = std::fs::read(mods.join(LOADER)).ok();
        let offer = loader_offer(true, bundled.as_deref(), installed.as_deref());
        Some((emulator, offer))
    }))
}

/// Why an install failed, as the toast says it.
fn failure(error: &io::Error) -> String {
    // ERROR_SHARING_VIOLATION and ERROR_USER_MAPPED_FILE: the game has the loader loaded.
    if cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 1224)) {
        return tr!("The mod loader is in use: close the game, then install it again").into();
    }
    tr!("The mod loader was not installed: {why}", why = error)
}

/// What is offered over each folder asked about, read off the UI thread.
#[derive(Default)]
pub struct LoaderOffers {
    known: HashMap<PathBuf, Option<Offered>>,
    reading: Option<(PathBuf, Receiver<Option<Offered>>)>,
    /// Not now was answered in this session.
    declined: bool,
}

impl LoaderOffers {
    /// What is offered over `folder` once it has been read; a read starts the first time it is asked.
    pub fn of(&mut self, folder: &Path) -> Option<Offered> {
        if let Some((asked, receiver)) = &self.reading {
            match receiver.try_recv() {
                Err(TryRecvError::Empty) => {}
                answer => {
                    self.known.insert(asked.clone(), answer.ok().flatten());
                    self.reading = None;
                }
            }
        }
        if self.declined {
            return None;
        }
        if let Some(known) = self.known.get(folder) {
            return known.clone();
        }
        if self.reading.is_none() {
            let (tx, rx) = channel();
            let wanted = folder.to_path_buf();
            self.reading = Some((wanted.clone(), rx));
            std::thread::spawn(move || {
                let _ = tx.send(read_offer(&wanted));
            });
        }
        None
    }

    /// Whether a read is under way, so the panel asks to be drawn again.
    pub fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// State what is offered over `folder`, in place of a read.
    pub fn set(&mut self, folder: &Path, offer: Option<Offered>) {
        self.known.insert(folder.to_path_buf(), offer);
    }

    /// Stop offering the loader in this session.
    pub fn decline(&mut self) {
        self.declined = true;
    }
}

impl AppState {
    /// What the banner over the folder `doc` shows offers about the mod loader.
    pub fn loader_offer(&mut self, doc: DocumentId) -> Option<Offered> {
        let folder = self.document(doc)?.path.clone()?;
        self.front_door.loader.of(&folder)
    }

    /// Install the loader beside OpenRage into the mods folder of each of `emulators`, and say where it went or why it did not.
    pub fn install_bundled_loader(&mut self, emulators: &[&str]) {
        let installed = || {
            let bundled = bundled_loader().ok_or(io::ErrorKind::NotFound)?;
            let mut folders = Vec::new();
            for emulator in emulators {
                let mods = mods_folder(emulator).ok_or(io::ErrorKind::NotFound)?;
                install_loader(&bundled, &mods)?;
                folders.push(mods.display().to_string());
            }
            Ok::<_, io::Error>(folders.join(", "))
        };
        let installed = installed();
        // Read again on the next frame: an emulator that failed is still offered.
        self.front_door.loader.known.clear();
        match installed {
            Ok(folders) => self.show_info_toast(tr!(
                "The mod loader is installed in {folder}",
                folder = folders
            )),
            Err(error) => self.show_error_toast(failure(&error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loader_is_offered_over_an_xbox_build_while_the_installed_one_is_missing_or_differs() {
        let (ours, theirs) = (&b"ours"[..], &b"theirs"[..]);
        let missing = Some(LoaderOffer::Missing);
        let differs = Some(LoaderOffer::Differs);
        assert_eq!(loader_offer(true, Some(ours), None), missing);
        assert_eq!(loader_offer(true, Some(ours), Some(theirs)), differs);
        assert_eq!(loader_offer(true, Some(ours), Some(ours)), None);
        assert_eq!(loader_offer(true, None, None), None);
        assert_eq!(loader_offer(true, None, Some(theirs)), None);
        assert_eq!(loader_offer(false, Some(ours), None), None);
        assert_eq!(loader_offer(false, Some(ours), Some(theirs)), None);
        assert_eq!(loader_offer(false, Some(ours), Some(ours)), None);
        assert_eq!(loader_offer(false, None, None), None);
    }

    #[test]
    fn one_offer_names_the_emulators_whose_loader_is_missing_or_differs() {
        let (missing, differs) = (Some(LoaderOffer::Missing), Some(LoaderOffer::Differs));
        assert_eq!(offered([]), None);
        assert_eq!(offered([("victory", None), ("Kelvaroq", None)]), None);
        let both = offered([("victory", differs), ("Kelvaroq", missing)]).expect("an offer");
        assert_eq!(both.what, LoaderOffer::Missing);
        assert_eq!(both.emulators, ["victory", "Kelvaroq"]);
        let one = offered([("victory", None), ("Kelvaroq", differs)]).expect("an offer");
        assert_eq!(one.what, LoaderOffer::Differs);
        assert_eq!(one.emulators, ["Kelvaroq"]);
    }

    #[test]
    fn an_install_makes_the_mods_folder_and_replaces_the_loader_there() {
        let scratch = tempfile::tempdir().expect("a scratch folder");
        let bundled = scratch.path().join("package").join(LOADER);
        std::fs::create_dir_all(bundled.parent().expect("a parent")).expect("the package");
        std::fs::write(&bundled, b"ours").expect("the bundled loader");
        let mods = scratch.path().join("victory").join("mods");

        let installed = install_loader(&bundled, &mods).expect("the first install");
        assert_eq!(installed, mods.join(LOADER));
        assert_eq!(std::fs::read(&installed).expect("the copy"), b"ours");

        std::fs::write(&installed, b"an older loader").expect("another loader");
        install_loader(&bundled, &mods).expect("the second install");
        let (ours, theirs) = (std::fs::read(&bundled), std::fs::read(&installed));
        let (ours, theirs) = (ours.expect("ours"), theirs.expect("theirs"));
        assert_eq!(loader_offer(true, Some(&ours), Some(&theirs)), None);

        let none = scratch.path().join("no-such").join(LOADER);
        assert!(install_loader(&none, &mods).is_err());
    }

    #[test]
    fn an_answer_stated_for_a_folder_is_given_without_a_read_until_not_now() {
        let mut offers = LoaderOffers::default();
        let folder = Path::new("a-build");
        let differs = offered([("victory", Some(LoaderOffer::Differs))]);
        offers.set(folder, differs.clone());
        assert_eq!(offers.of(folder), differs);
        assert!(!offers.is_reading());
        offers.decline();
        assert_eq!(offers.of(folder), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_loader_the_game_holds_open_says_to_close_the_game() {
        let held = failure(&io::Error::from_raw_os_error(32));
        assert!(held.contains("close the game"), "{held}");
        let other = failure(&io::Error::from_raw_os_error(5));
        assert!(!other.contains("close the game"), "{other}");
    }
}
