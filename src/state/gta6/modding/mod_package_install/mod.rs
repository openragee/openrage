//! The mod packages a GTA VI install is brought to, in order: folders the user adds, listed per
//! install under the configuration, their conflicts shown before anything is applied, and applied
//! as a listed job only once one question naming the archives it replaces is answered yes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use or_project::gta6_mod::{self, conflicts, ModPackage};

use super::mod_package::{Ended, Gta6Mods, Running};
use crate::platform::file_dialogs;
use crate::state::AppState;

/// The file under the configuration that lists each install's package folders, in order.
const LISTED: &str = "gta6_mod_packages.json";

/// What the question before the game folder is touched names: the install, the package folders
/// in order (none takes every package out), the archives replaced, and those put back.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Apply {
    pub(crate) install: PathBuf,
    pub(crate) folders: Vec<PathBuf>,
    pub(crate) names: Vec<String>,
    pub(crate) replaced: Vec<String>,
    pub(crate) restored: Vec<String>,
    pub(crate) conflicts: usize,
}

impl Apply {
    /// The question's short title.
    pub(crate) fn title(&self) -> &'static str {
        match self.folders.is_empty() {
            true => tr!("Take every mod package out of the game folder?"),
            false => tr!("Install the mod packages into the game folder?"),
        }
    }

    /// The question in full: what is replaced, where the originals are kept, and that no run of
    /// the game was made.
    pub(crate) fn said(&self) -> Vec<String> {
        let install = self.install.display();
        let mut said = vec![match self.folders.is_empty() {
            true => tr!(
                "Every mod package installed in the game folder at {install} is taken out.",
                install = install
            ),
            false => tr!(
                "The game folder at {install} is brought to these packages, in this order: {packages}.",
                install = install,
                packages = self.names.join(", ")
            ),
        }];
        if !self.replaced.is_empty() {
            said.push(tr!(
                "These archives of the game folder are replaced: {archives}.",
                archives = self.replaced.join(", ")
            ));
        }
        if !self.restored.is_empty() {
            said.push(tr!(
                "These archives of the game folder go back to their originals: {archives}.",
                archives = self.restored.join(", ")
            ));
        }
        if self.conflicts > 0 {
            said.push(tr_n!(
                "{count} row is changed by more than one package, and the later package in the order wins it.",
                "{count} rows are changed by more than one package, and the later package in the order wins each.",
                self.conflicts
            ));
        }
        if self.folders.is_empty() {
            said.push(tr!("Each original kept under .openrage/originals goes back in place, and the mod state is removed; nothing is patched.").to_string());
            return said;
        }
        said.push(tr!("The original of each archive replaced is kept under .openrage/originals in the game folder, and taking its package out puts it back.").to_string());
        said.push(tr!("Each archive replaced is put in place as a patched copy whose table is byte-identical to the original's, and no check read in the game's code rejects one. A body that does not fit its row refuses the whole install and nothing is moved, since only a rebuilt archive could hold it and the game refuses one because only its maker can sign the table.").to_string());
        said.push(tr!("OpenRage has made no run of the game with these archives, so whether the game loads them is not known.").to_string());
        said
    }
}

/// Where the lists of package folders are kept.
fn listed_path() -> Option<PathBuf> {
    crate::state::prefs::config_root().map(|root| root.join(LISTED))
}

/// Every install's package folders, in order, as last kept.
fn read_listed() -> BTreeMap<String, Vec<PathBuf>> {
    (listed_path().and_then(|path| std::fs::read(path).ok()))
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Keep `folders` as the package folders of the install at `install`.
fn keep_listed(install: &Path, folders: Vec<PathBuf>) -> Result<(), String> {
    let path = listed_path()
        .ok_or_else(|| tr!("there is no configuration folder to keep the list in").to_string())?;
    let mut all = read_listed();
    let key = install.display().to_string();
    match folders.is_empty() {
        true => all.remove(&key),
        false => all.insert(key, folders),
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let bytes = serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?;
    std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Read each package of `folders` and bring the install at `install` to them in that order, telling
/// `job` the bytes done; none takes every package out. How it ended.
fn apply(
    rpf9: &crate::state::rpf::Rpf9Session,
    install: &Path,
    asked: &Apply,
    job: &Running,
) -> Result<Ended, String> {
    let folders = &asked.folders;
    if folders.is_empty() {
        gta6_mod::uninstall_all(install).map_err(|e| e.to_string())?;
        return Ok(Ended::Applied {
            install: install.to_path_buf(),
            count: 0,
            patched: 0,
            restored: asked.restored.len(),
        });
    }
    let keys = crate::state::rpf9_scan::rpf9_table::keys(rpf9)?;
    let mut packages = Vec::with_capacity(folders.len());
    for folder in folders {
        let package = ModPackage::read(folder).map_err(|e| e.to_string())?;
        packages.push((folder.clone(), package));
    }
    let report = gta6_mod::install(install, &keys, &packages, &mut |done, total| {
        job.tick(done, total)
    })
    .map_err(|e| e.to_string())?;
    Ok(Ended::Applied {
        install: install.to_path_buf(),
        count: packages.len(),
        patched: report.patched.len(),
        restored: report.restored.len(),
    })
}

impl AppState {
    /// Whether the package list was read for another install than the active GTA VI one.
    pub(crate) fn gta6_packages_stale(&self) -> bool {
        let install = self.gta6_mods_install();
        (self.panels.get::<Gta6Mods>()).is_none_or(|mods| mods.read_for != install)
    }

    /// Read the package folders listed for the active GTA VI install again, with what it holds installed.
    pub(crate) fn refresh_gta6_packages(&mut self) {
        let install = self.gta6_mods_install();
        let folders = (install.as_ref())
            .and_then(|i| read_listed().remove(&i.display().to_string()))
            .unwrap_or_default();
        let installed =
            (install.as_deref()).map(|i| gta6_mod::installed(i).map_err(|e| e.to_string()));
        let mods = self.panels.get_or_default_mut::<Gta6Mods>();
        mods.read_for = install;
        mods.installed = installed;
        mods.changes = None;
        mods.folders.clear();
        mods.packages.clear();
        mods.unread.clear();
        for folder in folders {
            match ModPackage::read(&folder) {
                Ok(package) => {
                    mods.folders.push(folder);
                    mods.packages.push(package);
                }
                Err(why) => mods.unread.push((folder, why.to_string())),
            }
        }
        mods.conflicts = conflicts(&mods.packages);
    }

    /// Keep the list as it is now, and its conflicts with it.
    fn gta6_packages_changed(&mut self) {
        let mods = self.panels.get_or_default_mut::<Gta6Mods>();
        mods.conflicts = conflicts(&mods.packages);
        let Some(install) = mods.read_for.clone() else {
            return;
        };
        let folders: Vec<PathBuf> = (mods.folders.iter())
            .chain(mods.unread.iter().map(|(folder, _)| folder))
            .cloned()
            .collect();
        if let Err(why) = keep_listed(&install, folders) {
            self.show_error_toast(tr!(
                "The list of mod packages is not kept: {reason}",
                reason = why
            ));
        }
    }

    /// Add the package a folder the user picks holds to the end of the list.
    pub(crate) fn pick_gta6_package(&mut self) {
        if let Some(folder) = file_dialogs::pick_folder(tr!("Folder of a mod package")) {
            self.add_gta6_package(folder);
        }
    }

    /// Add the package `folder` holds to the end of the list, which applies nothing; false where refused.
    pub(crate) fn add_gta6_package(&mut self, folder: PathBuf) -> bool {
        if self.gta6_packages_stale() {
            self.refresh_gta6_packages();
        }
        let mods = self.panels.get_or_default_mut::<Gta6Mods>();
        let refused = if mods.read_for.is_none() {
            Err(tr!("Choose a GTA VI install first: a package is installed into one").to_string())
        } else if mods.folders.contains(&folder) {
            Err(tr!(
                "{folder} is in the list already",
                folder = folder.display()
            ))
        } else {
            ModPackage::read(&folder).map_err(|e| e.to_string())
        };
        match refused {
            Ok(package) => {
                mods.unread.retain(|(unread, _)| *unread != folder);
                mods.folders.push(folder);
                mods.packages.push(package);
                self.gta6_packages_changed();
                true
            }
            Err(why) => {
                self.show_error_toast(why);
                false
            }
        }
    }

    /// Take the package at `at` out of the list, which applies nothing.
    pub(crate) fn drop_gta6_package(&mut self, at: usize) {
        let mods = self.panels.get_or_default_mut::<Gta6Mods>();
        if at >= mods.folders.len() {
            return;
        }
        mods.folders.remove(at);
        mods.packages.remove(at);
        self.gta6_packages_changed();
    }

    /// Take the folder listed at `at` that did not read out of the list.
    pub(crate) fn drop_unread_gta6_package(&mut self, at: usize) {
        let mods = self.panels.get_or_default_mut::<Gta6Mods>();
        if at < mods.unread.len() {
            mods.unread.remove(at);
            self.gta6_packages_changed();
        }
    }

    /// Move the package at `at` one place earlier (`up`) or later, which applies nothing.
    pub(crate) fn move_gta6_package(&mut self, at: usize, up: bool) {
        let mods = self.panels.get_or_default_mut::<Gta6Mods>();
        let to = match up {
            true => at.checked_sub(1),
            false => Some(at + 1).filter(|&to| to < mods.folders.len()),
        };
        let Some(to) = to.filter(|_| at < mods.folders.len()) else {
            return;
        };
        mods.folders.swap(at, to);
        mods.packages.swap(at, to);
        self.gta6_packages_changed();
    }

    /// Ask the one question before the game folder is brought to the list: every package listed,
    /// or with `all_out`, none.
    pub(crate) fn ask_apply_gta6_packages(&mut self, all_out: bool) {
        if self.gta6_package_job_runs() {
            return;
        }
        if self.gta6_packages_stale() {
            self.refresh_gta6_packages();
        }
        let mods = self.panels.get_or_default_mut::<Gta6Mods>();
        let Some(install) = mods.read_for.clone() else {
            self.show_error_toast(tr!(
                "Choose a GTA VI install first: a package is installed into one"
            ));
            return;
        };
        if !all_out && !mods.unread.is_empty() {
            self.show_error_toast(tr!(
                "A listed package folder does not read: take it out of the list or fix it first"
            ));
            return;
        }
        let (folders, names, replaced) = match all_out {
            true => (Vec::new(), Vec::new(), BTreeSet::new()),
            false => (
                mods.folders.clone(),
                (mods.packages.iter()).map(|p| p.name.clone()).collect(),
                (mods.packages.iter())
                    .flat_map(|p| p.files.iter().map(|f| f.archive.clone()))
                    .collect::<BTreeSet<String>>(),
            ),
        };
        let restored = match &mods.installed {
            Some(Ok(installed)) => (installed.archives.iter())
                .filter(|a| !replaced.contains(*a))
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        let conflicts = if all_out { 0 } else { mods.conflicts.len() };
        mods.question = Some(Apply {
            install,
            folders,
            names,
            replaced: replaced.into_iter().collect(),
            restored,
            conflicts,
        });
    }

    /// The question waiting before the game folder is touched.
    pub(crate) fn gta6_apply_question(&self) -> Option<&Apply> {
        self.panels.get::<Gta6Mods>()?.question.as_ref()
    }

    /// Answer the question: yes alone brings the game folder to what it named, as a listed job.
    pub(crate) fn answer_gta6_apply(&mut self, go: bool) {
        // A yes while another package job runs leaves the question open, to be answered once it ends.
        if go && self.gta6_package_job_runs() {
            return;
        }
        let Some(asked) = self.panels.get_or_default_mut::<Gta6Mods>().question.take() else {
            return;
        };
        if !go {
            return;
        }
        let job = Running::new(match asked.folders.is_empty() {
            true => tr!(
                "Taking every mod package out of {install}",
                install = asked.install.display()
            ),
            false => tr!(
                "Installing mod packages into {install}",
                install = asked.install.display()
            ),
        });
        self.panels.get_or_default_mut::<Gta6Mods>().running = Some(Arc::clone(&job));
        let rpf9 = self.gta6.rpf9.clone();
        std::thread::spawn(move || {
            // A stop that came after the moves began does not stop them, so what ended wins.
            let ended = match apply(&rpf9, &asked.install, &asked, &job) {
                Ok(ended) => ended,
                Err(_) if job.cancel.is_set() => Ended::Stopped,
                Err(why) => Ended::Failed(why),
            };
            job.end(ended);
        });
    }
}

#[cfg(test)]
mod tests;
